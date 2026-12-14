// Shared quantized Marian output projection. Iterate contiguous rows to avoid
// expanding the full vocabulary to a transposed floating point matrix.
use std::arch::x86_64::*;
pub struct Head {
    ids: Vec<usize>,
    scale: f32,
    bias: Vec<f32>,
    weights: Vec<u8>,
    stats: Vec<(f32, f32)>,
}
impl Head {
    pub fn load(path: std::path::PathBuf, pieces: &[String]) -> anyhow::Result<Self> {
        let mut bytes = std::fs::read(path)?;
        anyhow::ensure!(bytes.len() == 4 + 60716 * (4 + 512));
        let mut vals = bytes[..4 + 60716 * 4]
            .chunks_exact(4)
            .map(|x| f32::from_le_bytes(x.try_into().unwrap()));
        let scale = vals.next().unwrap();
        let bias: Vec<f32> = vals.collect();
        bytes.drain(..4 + 60716 * 4);
        let ids: Vec<_> = (0..60715)
            .filter(|&i| {
                i <= 1
                    || !pieces[i]
                        .chars()
                        .any(|c| matches!(c as u32,0x3040..=0x30ff|0x3400..=0x9fff))
            })
            .collect();
        for (idx, &id) in ids.iter().enumerate() {
            bytes.copy_within(id * 512..id * 512 + 512, idx * 512);
        }
        bytes.truncate(ids.len() * 512);
        let stats = bytes
            .chunks_exact(512)
            .map(|row| {
                let mut sum = 0i32;
                let mut sq = 0i32;
                for &x in row {
                    let w = x as i32 - 128;
                    sum += w;
                    sq += w * w;
                }
                (sum as f32, (sq as f32).sqrt())
            })
            .collect();
        let bias = ids.iter().map(|&i| bias[i]).collect();
        Ok(Self {
            ids,
            scale,
            bias,
            weights: bytes,
            stats,
        })
    }
    pub fn best(&self, h: &[f32]) -> i64 {
        assert_eq!(h.len(), 512);
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            let index = if is_x86_feature_detected!("avx512vnni") {
                unsafe { self.vnni(h) }
            } else {
                unsafe { self.avx2(h) }
            };
            return self.ids[index as usize] as i64;
        }
        self.ids[self
            .weights
            .chunks_exact(512)
            .take(60715)
            .enumerate()
            .map(|(i, w)| {
                (
                    i,
                    w.iter()
                        .zip(h)
                        .map(|(&x, y)| (x as f32 - 128.) * y)
                        .sum::<f32>()
                        * self.scale
                        + self.bias[i],
                )
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0] as i64
    }
    #[target_feature(enable = "avx512vnni,avx2,fma")]
    unsafe fn vnni(&self, h: &[f32]) -> i64 {
        self.vector::<true>(h)
    }
    #[target_feature(enable = "avx2,fma")]
    unsafe fn avx2(&self, h: &[f32]) -> i64 {
        self.vector::<false>(h)
    }
    #[inline(always)]
    unsafe fn vector<const VNNI: bool>(&self, h: &[f32]) -> i64 {
        // Unsigned 7-bit inputs keep each pair in maddubs inside i16 range.
        // Re-evaluate every candidate whose Cauchy-Schwarz bound can beat
        // the best exact score, so rounding does not choose the translation.
        let lo = h.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = h.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let levels = if VNNI { 255. } else { 127. };
        let step = ((hi - lo) / levels).max(1e-12);
        let mut q = [0u8; 512];
        let mut err = 0.;
        for (dst, x) in q.iter_mut().zip(h) {
            *dst = ((x - lo) / step).round().clamp(0., levels) as u8;
            err += (x - (lo + step * (*dst as f32))).powi(2)
        }
        let err = err.sqrt() + 0.0001;
        let mut best = f32::NEG_INFINITY;
        let mut token = 0;
        let offset = _mm256_set1_epi8(-128);
        let ones = _mm256_set1_epi16(1);
        for (i, w) in self.weights.chunks_exact(512).enumerate() {
            let dot = if VNNI {
                let mut sums = [_mm512_setzero_si512(); 4];
                for k in 0..8 {
                    let a = _mm512_loadu_si512(q.as_ptr().add(k * 64).cast());
                    let b = _mm512_loadu_si512(w.as_ptr().add(k * 64).cast());
                    let signed = _mm512_xor_si512(b, _mm512_set1_epi32(0x80808080u32 as i32));
                    sums[k % 4] = _mm512_dpbusd_epi32(sums[k % 4], a, signed);
                }
                _mm512_reduce_add_epi32(_mm512_add_epi32(
                    _mm512_add_epi32(sums[0], sums[1]),
                    _mm512_add_epi32(sums[2], sums[3]),
                ))
            } else {
                let mut sum = _mm256_setzero_si256();
                for k in (0..512).step_by(32) {
                    let a = _mm256_loadu_si256(q.as_ptr().add(k).cast());
                    let b = _mm256_xor_si256(offset, _mm256_loadu_si256(w.as_ptr().add(k).cast()));
                    sum =
                        _mm256_add_epi32(sum, _mm256_madd_epi16(_mm256_maddubs_epi16(a, b), ones));
                }
                let v = _mm_add_epi32(
                    _mm256_castsi256_si128(sum),
                    _mm256_extracti128_si256(sum, 1),
                );
                let v = _mm_hadd_epi32(v, v);
                _mm_cvtsi128_si32(_mm_hadd_epi32(v, v))
            };
            let approx = dot as f32 * step + lo * self.stats[i].0;
            if (approx + err * self.stats[i].1) * self.scale + self.bias[i] + 0.001 < best {
                continue;
            }
            let mut acc = [_mm256_setzero_ps(); 4];
            for block in (0..512).step_by(32) {
                for j in 0..4 {
                    let k = block + j * 8;
                    let a = _mm_loadl_epi64(w.as_ptr().add(k).cast());
                    let x = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_xor_si128(
                        a,
                        _mm_set1_epi8(-128),
                    )));
                    acc[j] = _mm256_fmadd_ps(x, _mm256_loadu_ps(h.as_ptr().add(k)), acc[j]);
                }
            }
            let sum = _mm256_add_ps(_mm256_add_ps(acc[0], acc[1]), _mm256_add_ps(acc[2], acc[3]));
            let v = _mm_add_ps(_mm256_castps256_ps128(sum), _mm256_extractf128_ps(sum, 1));
            let v = _mm_hadd_ps(v, v);
            let score = _mm_cvtss_f32(_mm_hadd_ps(v, v)) * self.scale + self.bias[i];
            if score > best {
                best = score;
                token = i
            }
        }
        token as i64
    }
}

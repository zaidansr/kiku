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
        let bytes = std::fs::read(path)?;
        let header = 4 + 60716 * 4;
        anyhow::ensure!(bytes.len() == header + 60716 * 512);
        let mut vals = bytes[..header]
            .chunks_exact(4)
            .map(|x| f32::from_le_bytes(x.try_into().unwrap()));
        let scale = vals.next().unwrap();
        let all_bias: Vec<f32> = vals.collect();
        let mut ids: Vec<_> = (0..60715)
            .filter(|&i| {
                i <= 1
                    || !pieces[i]
                        .chars()
                        .any(|c| matches!(c as u32,0x3040..=0x30ff|0x3400..=0x9fff))
            })
            .collect();
        // Order rows by descending bias so high-probability tokens establish a
        // strong `best` score immediately and Cauchy-Schwarz pruning skips 99%+ of
        // exact FP32 fallback dot products.
        ids.sort_by(|&a, &b| all_bias[b].total_cmp(&all_bias[a]));
        let mut weights = vec![0u8; ids.len() * 512];
        let mut stats = Vec::with_capacity(ids.len());
        for (idx, &id) in ids.iter().enumerate() {
            let src = header + id * 512;
            let dst = idx * 512;
            let mut sum = 0i32;
            let mut sq = 0i32;
            for k in 0..512 {
                let signed = bytes[src + k] ^ 0x80;
                weights[dst + k] = signed;
                let w = signed as i8 as i32;
                sum += w;
                sq += w * w;
            }
            stats.push((sum as f32, (sq as f32).sqrt()));
        }
        let bias = ids.iter().map(|&i| all_bias[i]).collect();
        Ok(Self {
            ids,
            scale,
            bias,
            weights,
            stats,
        })
    }
    pub fn best(&self, h: &[f32]) -> i64 {
        assert_eq!(h.len(), 512);
        let index = if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            if is_x86_feature_detected!("avx512vnni") {
                unsafe { self.vnni(h) }
            } else {
                unsafe { self.avx2(h) }
            }
        } else if is_x86_feature_detected!("ssse3") {
            unsafe { self.ssse3(h) }
        } else {
            self.scalar(h)
        };
        self.ids[index as usize] as i64
    }
    fn scalar(&self, h: &[f32]) -> i64 {
        self.weights
            .chunks_exact(512)
            .enumerate()
            .map(|(i, w)| {
                (
                    i,
                    w.iter()
                        .zip(h)
                        .map(|(&x, y)| (x as i8 as f32) * y)
                        .sum::<f32>()
                        * self.scale
                        + self.bias[i],
                )
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0 as i64
    }
    fn quantize(h: &[f32], levels: f32) -> ([u8; 512], f32, f32, f32) {
        let lo = h.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = h.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let step = ((hi - lo) / levels).max(1e-12);
        let mut q = [0u8; 512];
        let mut err = 0.;
        for (dst, x) in q.iter_mut().zip(h) {
            *dst = ((x - lo) / step).round().clamp(0., levels) as u8;
            err += (x - (lo + step * (*dst as f32))).powi(2);
        }
        (q, lo, step, err.sqrt() + 0.0001)
    }
    #[target_feature(enable = "ssse3")]
    unsafe fn ssse3(&self, h: &[f32]) -> i64 {
        let (q, lo, step, err) = Self::quantize(h, 127.);
        let mut best = f32::NEG_INFINITY;
        let mut token = 0;
        let ones = _mm_set1_epi16(1);
        for (i, w) in self.weights.chunks_exact(512).enumerate() {
            let mut sum0 = _mm_setzero_si128();
            let mut sum1 = _mm_setzero_si128();
            for k in (0..512).step_by(32) {
                let a0 = _mm_loadu_si128(q.as_ptr().add(k).cast());
                let b0 = _mm_loadu_si128(w.as_ptr().add(k).cast());
                sum0 = _mm_add_epi32(sum0, _mm_madd_epi16(_mm_maddubs_epi16(a0, b0), ones));
                let a1 = _mm_loadu_si128(q.as_ptr().add(k + 16).cast());
                let b1 = _mm_loadu_si128(w.as_ptr().add(k + 16).cast());
                sum1 = _mm_add_epi32(sum1, _mm_madd_epi16(_mm_maddubs_epi16(a1, b1), ones));
            }
            let sum = _mm_add_epi32(sum0, sum1);
            let v = _mm_hadd_epi32(sum, sum);
            let dot = _mm_cvtsi128_si32(_mm_hadd_epi32(v, v));
            let approx = dot as f32 * step + lo * self.stats[i].0;
            if (approx + err * self.stats[i].1) * self.scale + self.bias[i] + 0.001 < best {
                continue;
            }
            let score = w
                .iter()
                .zip(h)
                .map(|(&x, y)| (x as i8 as f32) * y)
                .sum::<f32>()
                * self.scale
                + self.bias[i];
            if score > best {
                best = score;
                token = i;
            }
        }
        token as i64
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
        let (q, lo, step, err) = Self::quantize(h, if VNNI { 255. } else { 127. });
        let mut best = f32::NEG_INFINITY;
        let mut token = 0;
        let ones = _mm256_set1_epi16(1);
        for (i, w) in self.weights.chunks_exact(512).enumerate() {
            let dot = if VNNI {
                let mut sums = [_mm512_setzero_si512(); 4];
                for k in 0..8 {
                    let a = _mm512_loadu_si512(q.as_ptr().add(k * 64).cast());
                    let b = _mm512_loadu_si512(w.as_ptr().add(k * 64).cast());
                    sums[k % 4] = _mm512_dpbusd_epi32(sums[k % 4], a, b);
                }
                _mm512_reduce_add_epi32(_mm512_add_epi32(
                    _mm512_add_epi32(sums[0], sums[1]),
                    _mm512_add_epi32(sums[2], sums[3]),
                ))
            } else {
                let mut sum0 = _mm256_setzero_si256();
                let mut sum1 = _mm256_setzero_si256();
                for k in (0..512).step_by(64) {
                    let a0 = _mm256_loadu_si256(q.as_ptr().add(k).cast());
                    let b0 = _mm256_loadu_si256(w.as_ptr().add(k).cast());
                    sum0 = _mm256_add_epi32(
                        sum0,
                        _mm256_madd_epi16(_mm256_maddubs_epi16(a0, b0), ones),
                    );
                    let a1 = _mm256_loadu_si256(q.as_ptr().add(k + 32).cast());
                    let b1 = _mm256_loadu_si256(w.as_ptr().add(k + 32).cast());
                    sum1 = _mm256_add_epi32(
                        sum1,
                        _mm256_madd_epi16(_mm256_maddubs_epi16(a1, b1), ones),
                    );
                }
                let sum = _mm256_add_epi32(sum0, sum1);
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
                    let x = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(a));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simd_paths_match_scalar() {
        let rows = 256usize;
        let mut weights = vec![0u8; rows * 512];
        let mut stats = Vec::with_capacity(rows);
        let mut bias = Vec::with_capacity(rows);
        let mut state = 0x1234_5678u32;
        let mut next = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            state
        };
        for r in 0..rows {
            let mut sum = 0i32;
            let mut sq = 0i32;
            for k in 0..512 {
                let signed = (next() >> 24) as u8;
                weights[r * 512 + k] = signed;
                let w = signed as i8 as i32;
                sum += w;
                sq += w * w;
            }
            stats.push((sum as f32, (sq as f32).sqrt()));
            bias.push(((next() % 2000) as f32 - 1000.) * 0.001);
        }
        let head = Head {
            ids: (0..rows).collect(),
            scale: 0.015,
            bias,
            weights,
            stats,
        };
        for trial in 0..16 {
            let mut h = [0f32; 512];
            for v in &mut h {
                *v = ((next() % 4000) as f32 - 2000.) * 0.002 + trial as f32 * 0.01;
            }
            let expected = head.scalar(&h);
            if is_x86_feature_detected!("ssse3") {
                assert_eq!(unsafe { head.ssse3(&h) }, expected);
            }
            if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
                assert_eq!(unsafe { head.avx2(&h) }, expected);
                if is_x86_feature_detected!("avx512vnni") {
                    assert_eq!(unsafe { head.vnni(&h) }, expected);
                }
            }
            assert_eq!(head.best(&h), expected);
        }
    }
}

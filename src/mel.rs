//! Audio features for NVIDIA NeMo speech models: 80 log-mel bands every 10 ms,
//! each band normalised over the clip. Plain Rust, so every platform can use it.
use std::f32::consts::PI;

pub(crate) const BANDS: usize = 80;
const FFT: usize = 512;
const WINDOW: usize = 400;
const HOP: usize = 160;

pub(crate) struct Mel {
    window: Vec<f32>,
    twiddle: Vec<(f32, f32)>,
    /// First bin and weights of each band.
    bands: Vec<(usize, Vec<f32>)>,
}

// Slaney's mel scale: linear to 1 kHz, logarithmic above.
fn to_mel(hz: f32) -> f32 {
    if hz < 1000. {
        hz * 3. / 200.
    } else {
        15. + (hz / 1000.).ln() * 27. / 6.4f32.ln()
    }
}
fn to_hz(mel: f32) -> f32 {
    if mel < 15. {
        mel * 200. / 3.
    } else {
        1000. * ((mel - 15.) * 6.4f32.ln() / 27.).exp()
    }
}

impl Mel {
    pub(crate) fn new() -> Self {
        let top = to_mel(8000.);
        let edge: Vec<f32> = (0..BANDS + 2)
            .map(|i| to_hz(top * i as f32 / (BANDS + 1) as f32))
            .collect();
        let bands = (0..BANDS)
            .map(|b| {
                let (lo, mid, hi) = (edge[b], edge[b + 1], edge[b + 2]);
                let weight = |bin: usize| {
                    let hz = bin as f32 * 16000. / FFT as f32;
                    ((hz - lo) / (mid - lo)).min((hi - hz) / (hi - mid)).max(0.) * 2. / (hi - lo)
                };
                let first = (0..=FFT / 2).find(|&i| weight(i) > 0.).unwrap_or(0);
                let weights = (first..=FFT / 2).map(weight).take_while(|&w| w > 0.).collect();
                (first, weights)
            })
            .collect();
        Self {
            window: (0..WINDOW)
                .map(|i| 0.5 - 0.5 * (2. * PI * i as f32 / (WINDOW - 1) as f32).cos())
                .collect(),
            twiddle: (0..FFT / 2)
                .map(|i| {
                    let a = -2. * PI * i as f32 / FFT as f32;
                    (a.cos(), a.sin())
                })
                .collect(),
            bands,
        }
    }

    fn fft(&self, x: &mut [(f32, f32); FFT]) {
        let mut j = 0;
        for i in 1..FFT {
            let mut bit = FFT >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                x.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= FFT {
            let step = FFT / len;
            for part in x.chunks_exact_mut(len) {
                let (a, b) = part.split_at_mut(len / 2);
                for (k, (a, b)) in a.iter_mut().zip(b).enumerate() {
                    let (c, s) = self.twiddle[k * step];
                    let t = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            len *= 2;
        }
    }

    /// Bands first, then time: `out[band * frames + frame]`.
    pub(crate) fn features(&self, samples: &[f32]) -> (Vec<f32>, usize) {
        let frames = (samples.len() / HOP).max(2);
        let mut out = vec![0.; BANDS * frames];
        let at = |i: isize| -> f32 {
            let get = |i: isize| usize::try_from(i).ok().and_then(|i| samples.get(i)).copied();
            match (get(i), i) {
                (Some(x), 0) => x,
                (Some(x), _) => x - 0.97 * get(i - 1).unwrap_or(0.),
                _ => 0.,
            }
        };
        let mut buf = [(0., 0.); FFT];
        for t in 0..frames {
            buf.fill((0., 0.));
            // Frames are centred on their time step.
            let start = (t * HOP) as isize - (WINDOW / 2) as isize;
            for (i, w) in self.window.iter().enumerate() {
                buf[i].0 = at(start + i as isize) * w;
            }
            self.fft(&mut buf);
            for (b, (first, weights)) in self.bands.iter().enumerate() {
                let sum: f32 = weights
                    .iter()
                    .zip(&buf[*first..])
                    .map(|(w, (re, im))| w * (re * re + im * im))
                    .sum();
                out[b * frames + t] = (sum + 2f32.powi(-24)).ln();
            }
        }
        for band in out.chunks_exact_mut(frames) {
            let mean = band.iter().sum::<f32>() / frames as f32;
            let var = band.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / (frames - 1) as f32;
            let scale = 1. / (var.sqrt() + 1e-5);
            band.iter_mut().for_each(|v| *v = (*v - mean) * scale);
        }
        (out, frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lands_in_its_band_and_bands_are_normalised() {
        let mel = Mel::new();
        assert!(mel.bands.iter().all(|b| !b.1.is_empty()));
        // Half a second of near silence, then a 1 kHz tone.
        let x: Vec<f32> = (0..16000)
            .map(|i| if i < 8000 { 0. } else { (2. * PI * i as f32 / 16.).sin() * 0.3 })
            .collect();
        let (f, n) = mel.features(&x);
        assert_eq!((n, f.len()), (100, 8000));
        for band in f.chunks_exact(n) {
            assert!((band.iter().sum::<f32>() / n as f32).abs() < 1e-3);
        }
        let mut buf = [(0., 0.); FFT];
        (0..FFT).for_each(|i| buf[i].0 = x[8000 + i]);
        mel.fft(&mut buf);
        let loudest = (0..=FFT / 2).max_by(|&a, &b| {
            let p = |i: usize| buf[i].0.hypot(buf[i].1);
            p(a).total_cmp(&p(b))
        });
        assert_eq!(loudest, Some(32));
    }
}

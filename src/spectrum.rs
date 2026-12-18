//! Streaming, allocation-free radix-2 FFT with a Hann window and log-spaced bands.
use std::f32::consts::TAU;

pub struct Spectrum {
    samples: Vec<f32>,
    window: Vec<f32>,
    twiddles: Vec<(f32, f32)>,
    fft: Vec<(f32, f32)>,
    index: usize,
    bands: [(usize, usize, f32); 40],
    envelope: [f32; 8],
}
impl Spectrum {
    pub fn new(rate: u32) -> Self {
        let rate = rate.clamp(8000, 384000) as f32;
        let n = ((rate * 0.04) as usize).next_power_of_two().max(1024);
        let edge = |i: usize| 45. * ((rate * 0.45).min(14000.) / 45.).powf(i as f32 / 40.);
        let bin = |hz: f32| ((hz * n as f32 / rate).round() as usize).clamp(1, n / 2 - 1);
        let bands = std::array::from_fn(|i| {
            let (from, to) = (edge(i), edge(i + 1));
            (
                bin(from),
                bin(to).max(bin(from) + 1),
                2. * ((from * to).sqrt() / 1000.).log2(),
            )
        });
        Self {
            samples: vec![0.; n],
            fft: vec![(0., 0.); n],
            index: 0,
            window: (0..n)
                .map(|i| 0.5 - 0.5 * (TAU * i as f32 / (n - 1) as f32).cos())
                .collect(),
            twiddles: (0..n / 2)
                .map(|i| (-TAU * i as f32 / n as f32).sin_cos())
                .collect(),
            bands,
            envelope: [0.; 8],
        }
    }
    pub fn feed(&mut self, v: f32) {
        self.samples[self.index] = if v.is_finite() { v.clamp(-1., 1.) } else { 0. };
        self.index = (self.index + 1) & (self.samples.len() - 1);
    }
    pub fn levels(&mut self) -> [f32; 8] {
        let n = self.fft.len();
        let shift = usize::BITS - n.trailing_zeros();
        for i in 0..n {
            self.fft[i.reverse_bits() >> shift] = (
                self.samples[(self.index + i) & (n - 1)] * self.window[i],
                0.,
            );
        }
        let mut size = 2;
        while size <= n {
            let half = size / 2;
            for block in self.fft.chunks_exact_mut(size) {
                for j in 0..half {
                    let (s, c) = self.twiddles[j * n / size];
                    let (x, y) = block[j + half];
                    let (p, q) = (c * x - s * y, s * x + c * y);
                    let (a, b) = block[j];
                    block[j] = (a + p, b + q);
                    block[j + half] = (a - p, b - q);
                }
            }
            size *= 2;
        }
        let mut levels = [0f32; 8];
        for (i, &(lo, hi, tilt)) in self.bands.iter().enumerate() {
            let power = self.fft[lo..hi]
                .iter()
                .map(|(x, y)| x * x + y * y)
                .fold(0f32, f32::max);
            let db = 10. * (power * 16. / (n * n) as f32).max(1e-10).log10() + tilt;
            levels[i / 5] = levels[i / 5].max(((db + 65.) / 56.).clamp(0., 1.));
        }
        for (env, level) in self.envelope.iter_mut().zip(levels) {
            *env += (level - *env) * if level > *env { 0.72 } else { 0.23 };
        }
        self.envelope
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_a_tone_to_the_correct_end_of_the_spectrum() {
        for hz in [85., 7000.] {
            let mut s = Spectrum::new(48000);
            assert_eq!(s.levels(), [0.; 8]);
            for i in 0..2400 {
                s.feed((i as f32 * hz * TAU / 48000.).sin() * 0.3);
            }
            let levels = s.levels();
            if hz < 100. {
                assert!(levels[0] > levels[7] + 0.3);
            } else {
                assert!(levels[7] > levels[0] + 0.3);
            }
            for _ in 0..4096 {
                s.feed(f32::NAN);
            }
            for _ in 0..40 {
                s.levels();
            }
            assert!(s.levels().into_iter().all(|v| v < 0.001));
        }
    }
}

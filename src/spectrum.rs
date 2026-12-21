//! Streaming, allocation-free radix-2 FFT with a Hann window and log-spaced bands.
use std::f32::consts::TAU;

pub const BANDS: usize = 40;
pub type Bands = [f32; BANDS];

#[derive(Clone, Debug)]
pub enum Signal {
    Bands(Bands),
    Peak(f32),
}
impl Default for Signal {
    fn default() -> Self {
        Self::Peak(0.)
    }
}

pub struct Spectrum {
    samples: Vec<f32>,
    window: Vec<f32>,
    twiddles: Vec<(f32, f32)>,
    fft: Vec<(f32, f32)>,
    index: usize,
    bands: [(f32, f32, f32); BANDS],
}
impl Spectrum {
    pub fn new(rate: u32) -> Self {
        let rate = rate.clamp(8000, 384000) as f32;
        let n = ((rate * 0.04).ceil() as usize)
            .next_power_of_two()
            .max(1024);
        let edge = |i: usize| 45. * ((rate * 0.45).min(14000.) / 45.).powf(i as f32 / BANDS as f32);
        let bin = |hz: f32| hz * n as f32 / rate;
        let norm = 16. / (n * n) as f32;
        let bands = std::array::from_fn(|i| {
            let (from, to) = (edge(i), edge(i + 1));
            (
                bin(from),
                bin(to),
                norm * 10f32.powf(0.2 * ((from * to).sqrt() / 1000.).log2()),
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
        }
    }
    pub fn feed(&mut self, v: f32) {
        self.samples[self.index] = if v.is_finite() { v.clamp(-1., 1.) } else { 0. };
        self.index = (self.index + 1) & (self.samples.len() - 1);
    }
    pub fn analyze(&mut self) -> Bands {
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
        // Fractional FFT bins belong to both adjacent bands. Rounding to whole
        // bins duplicates low frequencies and suppresses narrow transients.
        self.bands.map(|(lo, hi, gain)| {
            let mut power = 0.;
            let first = lo.round() as usize;
            for (offset, &(x, y)) in self.fft[first..=hi.round() as usize].iter().enumerate() {
                let bin = (first + offset) as f32;
                let overlap = hi.min(bin + 0.5) - lo.max(bin - 0.5);
                power += overlap.max(0.) * (x * x + y * y);
            }
            power * gain
        })
    }
}

struct Meter<const N: usize> {
    baseline: [f32; N],
}
impl<const N: usize> Default for Meter<N> {
    fn default() -> Self {
        Self {
            baseline: [-70.; N],
        }
    }
}
impl<const N: usize> Meter<N> {
    fn measure(&mut self, bands: &Bands, dt: f32) -> [f32; N] {
        let mut top = -70_f32;
        let rise = 1. - (-dt / 0.8).exp();
        let fall = 1. - (-dt / 2.5).exp();
        let db: [f32; N] = std::array::from_fn(|i| {
            let bins = &bands[i * BANDS / N..(i + 1) * BANDS / N];
            let db = 10. * (bins.iter().sum::<f32>() / bins.len() as f32 + 1e-14).log10();
            let base = &mut self.baseline[i];
            if db > -70. {
                *base += (db - *base) * if db > *base { rise } else { fall };
                *base = base.max(db - 5.);
            }
            top = top.max(*base);
            db
        });
        std::array::from_fn(|i| {
            (0.5 + (db[i] - self.baseline[i].max(top - 12.)) / 10.).clamp(0., 1.)
        })
    }
}

// Levels stay in frequency order. Only the rendered bars put bass in the middle.
pub(crate) const BAR_ORDER: [usize; 8] = [6, 4, 2, 0, 1, 3, 5, 7];
#[derive(Default)]
pub(crate) struct Equalizer {
    closed: Meter<5>,
    opened: Meter<8>,
    background: Meter<16>,
    pub levels: [f32; 8],
    pub background_levels: [f32; 16],
}
impl Equalizer {
    pub fn tick(
        &mut self,
        signal: &Signal,
        playing: bool,
        open: f32,
        background: bool,
        now: f64,
        dt: Option<f32>,
    ) -> bool {
        let seconds = dt.unwrap_or(1. / 60.);
        let (rise, fall) = dt.map_or((1., 1.), |d| {
            (1. - (-d / 0.03).exp(), 1. - (-d / 0.17).exp())
        });
        let mut moving = false;
        let mut follow = |value: &mut f32, target: f32| {
            let delta = (target - *value) * if target > *value { rise } else { fall };
            moving |= delta.abs() > 0.002;
            *value += delta;
        };
        let mut targets = [0.; 8];
        if playing {
            match signal {
                Signal::Bands(bands) => {
                    let compact = self.closed.measure(bands, seconds);
                    targets = self.opened.measure(bands, seconds);
                    for (v, small) in targets.iter_mut().zip(compact) {
                        *v = small + (*v - small) * open;
                    }
                }
                Signal::Peak(peak) if *peak > 0. => {
                    let level = (peak * 1.8).min(1.).powf(0.6);
                    let fast = [7.1, 9.3, 6.2, 10.4, 8., 5.6, 9.9, 7.7];
                    let slow = [2.3, 3.1, 1.7, 2.9, 3.7, 2.1, 1.3, 3.3];
                    for (i, band) in BAR_ORDER.into_iter().enumerate() {
                        let noise = 0.5
                            + 0.5
                                * (now * fast[i] + i as f64 * 1.9).sin()
                                * (now * slow[i] + i as f64 * 0.7).cos();
                        let envelope = 1. - 0.3 * (i as f32 - 3.5).abs() / 3.5;
                        targets[band] = level * envelope * (0.3 + 0.7 * noise as f32);
                    }
                }
                Signal::Peak(_) => (),
            }
        }
        for (v, target) in self.levels.iter_mut().zip(targets) {
            follow(v, target);
        }
        if background {
            let targets = match signal {
                _ if !playing => [0.; 16],
                Signal::Bands(bands) => self.background.measure(bands, seconds),
                Signal::Peak(_) => std::array::from_fn(|i| {
                    let pos = i as f32 * 7. / 15.;
                    let lo = (pos as usize).min(6);
                    self.levels[lo] + (self.levels[lo + 1] - self.levels[lo]) * (pos - lo as f32)
                }),
            };
            for (v, t) in self.background_levels.iter_mut().zip(targets) {
                follow(v, t);
            }
        }
        moving && dt.is_some()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn low_and_high_bands_stay_independent_and_peak_fallback_moves() {
        for (bin, on, off) in [(0, 0, 4), (BANDS - 1, 4, 0)] {
            let mut eq = Equalizer::default();
            let mut bands = [0.; BANDS];
            bands[bin] = 1.;
            eq.tick(&Signal::Bands(bands), true, 0., false, 0., Some(0.05));
            assert!(eq.levels[on] > 0.8 && eq.levels[off] == 0.);
        }
        let mut eq = Equalizer::default();
        eq.tick(&Signal::Peak(0.6), true, 0., false, 0., None);
        let first = eq.levels;
        eq.tick(&Signal::Peak(0.6), true, 0., false, 0.2, None);
        assert_ne!(first, eq.levels);
        eq.tick(&Signal::Peak(0.), true, 0., true, 1., None);
        assert_eq!(eq.levels, [0.; 8]);
    }
    #[test]
    fn maps_a_tone_to_the_correct_end_of_the_spectrum() {
        for hz in [85., 7000.] {
            let mut s = Spectrum::new(48000);
            assert_eq!(s.analyze(), [0.; BANDS]);
            for i in 0..2400 {
                s.feed((i as f32 * hz * TAU / 48000.).sin() * 0.3);
            }
            let mut eq = Equalizer::default();
            let bands = Signal::Bands(s.analyze());
            for (open, high) in [(0., 4), (1., 7)] {
                eq.tick(&bands, true, open, true, 1., None);
                let levels = eq.levels;
                if hz < 100. {
                    assert!(levels[0] > levels[high] + 0.3);
                } else {
                    assert!(levels[high] > levels[0] + 0.3);
                }
            }
            for _ in 0..4096 {
                s.feed(f32::NAN);
            }
            assert_eq!(s.analyze(), [0.; BANDS]);
            for _ in 0..80 {
                eq.tick(&bands, false, 1., true, 2., Some(0.02));
            }
            assert!(
                eq.levels
                    .into_iter()
                    .chain(eq.background_levels)
                    .all(|v| v < 0.001)
            );
        }
    }
}

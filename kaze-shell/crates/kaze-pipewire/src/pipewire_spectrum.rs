use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::time::Duration;

const FFT_SIZE: usize = 4096;
const BINS: usize = FFT_SIZE / 2;
const MAX_LEVEL: f32 = 0.9;

#[derive(Clone, Copy, Default)]
struct Complex {
    real: f32,
    imaginary: f32,
}

fn fft(data: &mut [Complex; FFT_SIZE]) {
    for i in 1..FFT_SIZE {
        let reversed = i.reverse_bits() >> (usize::BITS - FFT_SIZE.trailing_zeros());
        if i < reversed {
            data.swap(i, reversed);
        }
    }
    let mut width = 2;
    while width <= FFT_SIZE {
        let half = width / 2;
        let angle = -TAU / width as f32;
        let (sine, cosine) = angle.sin_cos();
        for group in data.chunks_exact_mut(width) {
            let (left, right) = group.split_at_mut(half);
            let (mut sin, mut cos) = (0., 1.);
            for (a, b) in left.iter_mut().zip(right) {
                let real = b.real * cos - b.imaginary * sin;
                let imaginary = b.real * sin + b.imaginary * cos;
                *b = Complex {
                    real: a.real - real,
                    imaginary: a.imaginary - imaginary,
                };
                *a = Complex {
                    real: a.real + real,
                    imaginary: a.imaginary + imaginary,
                };
                (sin, cos) = (sin * cosine + cos * sine, cos * cosine - sin * sine);
            }
        }
        width *= 2;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectrumConfig {
    pub lower_cutoff: u32,
    pub upper_cutoff: u32,
    pub noise_reduction: f32,
    pub smoothing: bool,
    pub frame_rate: u32,
}

impl Default for SpectrumConfig {
    fn default() -> Self {
        Self {
            lower_cutoff: 20,
            upper_cutoff: 20_000,
            noise_reduction: 0.77,
            smoothing: true,
            frame_rate: 60,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Band {
    previous: f32,
    peak: f32,
    fall: f32,
    memory: f32,
}

struct Listener {
    bands: Vec<Band>,
    values: Vec<f32>,
    work: Vec<f32>,
}

impl Listener {
    fn new(bands: usize) -> Self {
        Self {
            bands: vec![Band::default(); bands],
            values: vec![0.; bands],
            work: vec![0.; bands],
        }
    }

    fn update(&mut self, analysis: &[f32], noise: f32, gravity: f32, smoothing: bool) -> bool {
        let count = self.bands.len();
        for (i, (state, work)) in self.bands.iter_mut().zip(&mut self.work).enumerate() {
            let low = i * analysis.len() / count;
            let high = ((i + 1) * analysis.len()).div_ceil(count);
            let mut value = analysis[low..high].iter().copied().fold(0., f32::max);
            if value < state.previous && noise > 0.1 {
                let decayed = state.peak * (1. - state.fall * state.fall * gravity);
                value = if decayed.is_finite() {
                    decayed.max(0.)
                } else {
                    0.
                };
                state.fall = (state.fall + 0.04).min(1000.);
            } else {
                state.fall = 0.;
                state.peak = value;
            }
            state.previous = value;
            state.memory = (state.memory * noise + value * (1. - noise)).clamp(0., MAX_LEVEL);
            *work = state.memory;
        }
        if smoothing {
            for i in 0..count {
                let mut spread = self.work[i] / 1.5;
                for other in self.work[..i].iter_mut().rev() {
                    if spread <= 0.01 {
                        break;
                    }
                    *other = other.max(spread);
                    spread /= 1.5;
                }
                spread = self.work[i] / 1.5;
                for other in &mut self.work[i + 1..] {
                    if spread <= 0.01 {
                        break;
                    }
                    *other = other.max(spread);
                    spread /= 1.5;
                }
            }
        }
        if self.work == self.values {
            false
        } else {
            self.values.copy_from_slice(&self.work);
            true
        }
    }
}

pub struct PipeWireSpectrum {
    config: SpectrumConfig,
    listeners: BTreeMap<u64, Listener>,
    rate: u32,
    ring: Box<[f32; FFT_SIZE]>,
    fft: Box<[Complex; FFT_SIZE]>,
    window: Box<[f32; FFT_SIZE]>,
    index: usize,
    full: bool,
    samples: bool,
    idle: bool,
    silent_frames: u32,
    bins: Vec<f32>,
    analysis: Vec<f32>,
    sensitivity: f32,
    sensitivity_initial: bool,
}

impl Default for PipeWireSpectrum {
    fn default() -> Self {
        Self {
            config: SpectrumConfig::default(),
            listeners: BTreeMap::new(),
            rate: 48_000,
            ring: Box::new([0.; FFT_SIZE]),
            fft: Box::new([Complex::default(); FFT_SIZE]),
            window: Box::new(std::array::from_fn(|i| {
                0.5 * (1. - (TAU * i as f32 / (FFT_SIZE - 1) as f32).cos())
            })),
            index: 0,
            full: false,
            samples: false,
            idle: true,
            silent_frames: 0,
            bins: vec![],
            analysis: vec![],
            sensitivity: 1.,
            sensitivity_initial: true,
        }
    }
}

impl PipeWireSpectrum {
    pub fn configure(&mut self, config: SpectrumConfig) {
        let lower_cutoff = config.lower_cutoff.clamp(1, 23_999);
        self.config = SpectrumConfig {
            lower_cutoff,
            upper_cutoff: config.upper_cutoff.clamp(lower_cutoff + 1, 24_000),
            noise_reduction: if config.noise_reduction.is_finite() {
                config.noise_reduction.clamp(0., 1.)
            } else {
                0.77
            },
            smoothing: config.smoothing,
            frame_rate: config.frame_rate.clamp(1, 1000),
        };
        self.update_bins();
    }

    pub fn listen(&mut self, id: u64, bands: usize) {
        self.listeners
            .insert(id, Listener::new(bands.clamp(1, BINS)));
        self.update_bins();
    }

    pub fn unlisten(&mut self, id: u64) {
        self.listeners.remove(&id);
        self.update_bins();
    }

    pub fn has_listeners(&self) -> bool {
        !self.listeners.is_empty()
    }

    pub fn values(&self, id: u64) -> Option<&[f32]> {
        self.listeners
            .get(&id)
            .map(|listener| listener.values.as_slice())
    }

    pub fn frame_interval(&self) -> Duration {
        Duration::from_secs(1) / self.config.frame_rate
    }

    pub fn wants_frame(&self) -> bool {
        self.has_listeners() && self.full && (!self.idle || self.samples)
    }

    pub fn reset(&mut self) -> Vec<u64> {
        self.index = 0;
        self.full = false;
        self.samples = false;
        self.idle = true;
        self.silent_frames = 0;
        self.sensitivity = 1.;
        self.sensitivity_initial = true;
        self.clear_levels()
    }

    fn clear_levels(&mut self) -> Vec<u64> {
        let mut changed = vec![];
        for (&id, listener) in &mut self.listeners {
            if listener.values.iter().any(|&value| value != 0.) {
                changed.push(id);
            }
            listener.values.fill(0.);
            listener.bands.fill(Band::default());
        }
        changed
    }

    fn update_bins(&mut self) {
        let count = self
            .listeners
            .values()
            .map(|listener| listener.values.len())
            .max()
            .unwrap_or(0);
        self.bins.resize(count, 0.);
        self.analysis.resize(count, 0.);
        let high = self.config.upper_cutoff.min(self.rate / 2).max(1) as f32;
        let low = (self.config.lower_cutoff as f32).min(high);
        let divisor = count.saturating_sub(1).max(1) as f32;
        for (i, bin) in self.bins.iter_mut().enumerate() {
            let freq = low * (high / low).powf(i as f32 / divisor);
            *bin = (freq * FFT_SIZE as f32 / self.rate as f32).clamp(1., BINS as f32);
        }
    }

    pub fn feed_interleaved(&mut self, samples: &[f32], channels: usize, rate: u32) {
        if channels == 0 || rate == 0 || !self.has_listeners() {
            return;
        }
        if rate != self.rate {
            self.rate = rate;
            self.update_bins();
            self.index = 0;
            self.full = false;
            self.samples = false;
        }
        for frame in samples.chunks_exact(channels) {
            let total: f32 = frame
                .iter()
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(-1., 1.))
                .sum();
            let mono = total / channels as f32;
            self.samples |= mono != 0.;
            self.ring[self.index] = mono;
            self.index = (self.index + 1) % FFT_SIZE;
            self.full |= self.index == 0;
        }
    }

    pub fn frame(&mut self) -> Vec<u64> {
        if !self.wants_frame() {
            return vec![];
        }
        if !self.samples {
            self.ring.iter_mut().for_each(|sample| *sample *= 0.85);
        }
        self.samples = false;
        for (i, item) in self.fft.iter_mut().enumerate() {
            *item = Complex {
                real: self.ring[(self.index + i) % FFT_SIZE] * self.window[i],
                imaginary: 0.,
            };
        }
        fft(&mut self.fft);
        let magnitude = |i: usize| {
            let value = self.fft[i];
            value.real.hypot(value.imaginary)
        };
        let noise = self.config.noise_reduction;
        let gate = noise * FFT_SIZE as f32 * 0.00005;
        let mut overshoot = false;
        let mut silence = true;
        for (&bin, value) in self.bins.iter().zip(&mut self.analysis) {
            let lo = bin as usize;
            let low = magnitude(lo);
            let high = magnitude((lo + 1).min(BINS));
            let raw = low + (high - low) * bin.fract();
            let level = ((raw - gate).max(0.) * 0.15).ln_1p() / 0.15 * self.sensitivity;
            *value = level.clamp(0., MAX_LEVEL);
            overshoot |= level > MAX_LEVEL;
            silence &= level <= 0.01;
        }
        if overshoot {
            self.sensitivity *= 0.98;
            self.sensitivity_initial = false;
        } else if !silence {
            self.sensitivity *= if self.sensitivity_initial {
                1.001 * 1.1
            } else {
                1.001
            };
        }
        self.sensitivity = self.sensitivity.clamp(0.001, 30.);
        if silence {
            self.silent_frames = self.silent_frames.saturating_add(1);
            if self.silent_frames >= self.config.frame_rate {
                self.idle = true;
                return self.clear_levels();
            }
        } else {
            self.idle = false;
            self.silent_frames = 0;
        }
        let gravity =
            ((60. / self.config.frame_rate as f32).powf(2.5) * 1.54 / noise.max(0.01)).max(1.);
        self.listeners
            .iter_mut()
            .filter_map(|(&id, listener)| {
                listener
                    .update(&self.analysis, noise, gravity, self.config.smoothing)
                    .then_some(id)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_tone_with_independent_listener_sizes_and_goes_idle() {
        let mut spectrum = PipeWireSpectrum::default();
        spectrum.configure(SpectrumConfig {
            noise_reduction: 0.0,
            smoothing: false,
            ..SpectrumConfig::default()
        });
        spectrum.listen(1, 32);
        spectrum.listen(2, 7);
        let tone: Vec<_> = (0..FFT_SIZE)
            .map(|i| 0.5 * (TAU * 1000. * i as f32 / 48_000.).sin())
            .collect();
        spectrum.feed_interleaved(&tone, 1, 48_000);
        assert_eq!(spectrum.frame(), [1, 2]);
        let values = spectrum.values(1).expect("listener");
        let (peak, _) = values
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .expect("bands");
        assert!((16..=19).contains(&peak));
        assert_eq!(spectrum.values(2).map(<[f32]>::len), Some(7));
        for _ in 0..300 {
            spectrum.frame();
        }
        assert!(!spectrum.wants_frame());
    }

    #[test]
    fn long_band_silence_never_produces_nan() {
        let mut spectrum = PipeWireSpectrum::default();
        spectrum.configure(SpectrumConfig {
            noise_reduction: 0.77,
            smoothing: false,
            frame_rate: 1,
            ..SpectrumConfig::default()
        });
        spectrum.listen(1, 8);
        let mut tone = vec![0.0_f32; FFT_SIZE];
        for (i, slot) in tone.iter_mut().enumerate() {
            *slot = 0.5 * (TAU * 100. * i as f32 / 48_000.).sin();
        }
        spectrum.feed_interleaved(&tone, 1, 48_000);
        spectrum.frame();
        if let Some(listener) = spectrum.listeners.get_mut(&1) {
            listener.bands[7].previous = 0.5;
            listener.bands[7].peak = 0.0;
            listener.bands[7].fall = 1.0e20;
        }
        spectrum.feed_interleaved(&tone, 1, 48_000);
        spectrum.frame();
        let values = spectrum.values(1).expect("listener");
        assert!(values.iter().all(|v| v.is_finite() && *v >= 0.0));
    }
}

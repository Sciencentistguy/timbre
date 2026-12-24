//! Carries levels and recent samples from the audio thread to the interface, without locks.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

use realfft::{RealFftPlanner, RealToComplex};

const HISTORY: usize = 16_384;
const WINDOW: usize = 8_192;

pub struct Meter {
    input_peaks: [AtomicU32; 2],
    output_peaks: [AtomicU32; 2],
    history: Box<[AtomicU32]>,
    written: AtomicU64,
    analysis: OnceLock<Analysis>,
}

/// Slow to prepare, so kept between spectra.
struct Analysis {
    transform: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
}

impl Analysis {
    fn new() -> Self {
        let hann = |i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos();
        Self { transform: RealFftPlanner::new().plan_fft_forward(WINDOW), window: (0..WINDOW).map(hann).collect() }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels {
    pub input: [f32; 2],
    pub output: [f32; 2],
}

impl Meter {
    pub fn new() -> Self {
        Self {
            input_peaks: Default::default(),
            output_peaks: Default::default(),
            history: (0..HISTORY).map(|_| AtomicU32::new(0)).collect(),
            written: AtomicU64::new(0),
            analysis: OnceLock::new(),
        }
    }

    pub fn record_peaks(&self, side: usize, input: f32, output: f32) {
        // For positive floats, the order of the bits is the order of the values.
        self.input_peaks[side].fetch_max(input.to_bits(), Relaxed);
        self.output_peaks[side].fetch_max(output.to_bits(), Relaxed);
    }

    pub fn record_samples(&self, samples: &[f32], channels: usize) {
        let mut written = self.written.load(Relaxed);
        for frame in samples.chunks_exact(channels) {
            let mono = if channels > 1 { (frame[0] + frame[1]) / 2.0 } else { frame[0] };
            self.history[written as usize % HISTORY].store(mono.to_bits(), Relaxed);
            written += 1;
        }
        self.written.store(written, Relaxed);
    }

    /// The highest levels since the last call.
    pub fn take_levels(&self) -> Levels {
        let take = |peaks: &[AtomicU32; 2]| peaks.each_ref().map(|peak| f32::from_bits(peak.swap(0, Relaxed)));
        Levels { input: take(&self.input_peaks), output: take(&self.output_peaks) }
    }

    /// The level in decibels around each of the ascending `frequencies`. A full-scale sine wave is at 0 dB.
    pub fn spectrum(&self, sample_rate: f64, frequencies: &[f32], levels: &mut [f32]) {
        let end = self.written.load(Relaxed);
        let Analysis { transform, window } = self.analysis.get_or_init(Analysis::new);
        let start = end + (HISTORY - WINDOW) as u64;
        let mut samples: Vec<f32> = window
            .iter()
            .zip(start..)
            .map(|(weight, position)| f32::from_bits(self.history[position as usize % HISTORY].load(Relaxed)) * weight)
            .collect();
        let mut bins = transform.make_output_vec();
        transform.process(&mut samples, &mut bins).expect("the buffers have the planned sizes");

        let bin_width = sample_rate as f32 / WINDOW as f32;
        for (index, level) in levels.iter_mut().enumerate().take(frequencies.len()) {
            let edge = |other: Option<&f32>| other.map_or(frequencies[index], |f| (f * frequencies[index]).sqrt());
            let low = edge(index.checked_sub(1).and_then(|i| frequencies.get(i))) / bin_width;
            let high = edge(frequencies.get(index + 1)) / bin_width;
            let first = (low.round() as usize).min(bins.len() - 1);
            let last = (high.round() as usize).clamp(first, bins.len() - 1);
            let peak = if high - low < 2.0 {
                // Low frequencies are closer together than the bins.
                let position = (frequencies[index] / bin_width).min((bins.len() - 1) as f32);
                let (below, above) = (bins[position.floor() as usize].norm(), bins[position.ceil() as usize].norm());
                below + (above - below) * position.fract()
            } else {
                bins[first..=last].iter().fold(0f32, |peak, bin| peak.max(bin.norm()))
            };
            // The Hann window halves the amplitude, and half of the remainder is in the negative frequencies.
            *level = 20.0 * (peak * 4.0 / WINDOW as f32).max(1e-7).log10();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_reset_once_taken() {
        let meter = Meter::new();
        meter.record_peaks(0, 0.5, 0.25);
        meter.record_peaks(0, 0.4, 0.75);
        assert_eq!(meter.take_levels(), Levels { input: [0.5, 0.0], output: [0.75, 0.0] });
        assert_eq!(meter.take_levels(), Levels::default());
    }

    #[test]
    fn spectrum_shows_a_sine_wave_at_its_level() {
        let meter = Meter::new();
        let samples: Vec<f32> = (0..20_000)
            .flat_map(|i| [0.1 * (std::f32::consts::TAU * 1_500.0 * (i as f32 / 48_000.0)).sin(); 2])
            .collect();
        meter.record_samples(&samples, 2);
        let mut levels = [0.0; 3];
        meter.spectrum(48_000.0, &[150.0, 1_500.0, 15_000.0], &mut levels);
        assert!((levels[1] + 20.0).abs() < 0.5, "{levels:?}");
        // The neighbours' ranges stop halfway.
        assert!(levels[0] < -70.0 && levels[2] < -70.0, "{levels:?}");
    }
}

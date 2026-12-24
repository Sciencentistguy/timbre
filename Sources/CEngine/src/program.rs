//! The filter coefficients for a set of settings, ready for the audio thread.

use std::f64::consts::TAU;

use crate::filter::{Biquad, SECTIONS_PER_BAND, decibels_to_gain, design};
use crate::settings::{GAIN_LIMIT_DB, MAX_BANDS, Settings};

pub const MAX_SECTIONS: usize = MAX_BANDS * SECTIONS_PER_BAND;

#[derive(Clone, Debug, PartialEq)]
pub struct ChannelProgram {
    /// Each band keeps its own slots, so that changing one band does not disturb the state of the others.
    pub sections: [Biquad; MAX_SECTIONS],
    pub gain: f64,
}

impl ChannelProgram {
    const UNITY: Self = Self { sections: [Biquad::IDENTITY; MAX_SECTIONS], gain: 1.0 };

    fn power(&self, omega: f64) -> f64 {
        let sections = self.sections.iter().filter(|section| **section != Biquad::IDENTITY);
        self.gain * self.gain * sections.map(|section| section.power(omega)).product::<f64>()
    }
}

/// Even channels use the left program, and odd channels the right.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub channels: [ChannelProgram; 2],
    /// How much of the gain was given up to prevent clipping.
    pub headroom: f64,
}

impl Program {
    pub const UNITY: Self = Self { channels: [ChannelProgram::UNITY; 2], headroom: 0.0 };

    pub fn new(settings: &Settings, sample_rate: f64, channels: usize) -> Self {
        if settings.bypass {
            return Self::UNITY;
        }
        let mut program = Self::UNITY;
        let limit = |gain: f64| gain.clamp(-GAIN_LIMIT_DB, GAIN_LIMIT_DB);
        let gain = decibels_to_gain(limit(settings.input_gain) + limit(settings.output_gain));
        // There is nothing to balance on a mono device, such as a headset during a call.
        let balance = if channels > 1 { settings.balance.clamp(-100.0, 100.0) / 100.0 } else { 0.0 };
        for (index, channel) in program.channels.iter_mut().enumerate() {
            channel.gain = gain * if index == 0 { 1.0 - balance } else { 1.0 + balance };
            for (position, band) in settings.active_bands(index) {
                let start = position * SECTIONS_PER_BAND;
                channel.sections[start..start + SECTIONS_PER_BAND].copy_from_slice(&design(band, sample_rate));
            }
        }
        if settings.prevents_clipping {
            program.headroom = program.peak_decibels(settings, sample_rate).max(0.0);
            let reduction = decibels_to_gain(-program.headroom);
            for channel in &mut program.channels {
                channel.gain *= reduction;
            }
        }
        program
    }

    pub fn response_decibels(&self, channel: usize, frequency: f64, sample_rate: f64) -> f64 {
        10.0 * self.channels[channel % 2].power(TAU * frequency / sample_rate).max(1e-30).log10()
    }

    fn peak_decibels(&self, settings: &Settings, sample_rate: f64) -> f64 {
        const LOWEST: f64 = 5.0;
        const POINTS: u32 = 400;
        let nyquist = sample_rate / 2.0;
        let mut peak = f64::NEG_INFINITY;
        for channel in 0..2 {
            let grid = (0..=POINTS).map(|i| LOWEST * (nyquist / LOWEST).powf(f64::from(i) / f64::from(POINTS)));
            // A narrow band can peak between the grid's points.
            let centres = settings.active_bands(channel).map(|(_, band)| band.frequency);
            for frequency in grid.chain(centres).filter(|frequency| *frequency <= nyquist) {
                peak = peak.max(self.response_decibels(channel, frequency, sample_rate));
            }
        }
        peak
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Band, FilterKind, FilterMode};

    pub fn bell(frequency: f64, gain: f64) -> Band {
        let mode = FilterMode::Apo;
        Band { kind: FilterKind::Bell, mode, slope: 1, frequency, q: 8.0, gain, mute: false, solo: false }
    }

    #[test]
    fn headroom_covers_only_the_excess_gain() {
        let mut settings = Settings { prevents_clipping: true, left: vec![bell(1_234.0, 9.0)], ..Settings::default() };
        let program = Program::new(&settings, 48_000.0, 2);
        assert!((program.headroom - 9.0).abs() < 0.01);
        assert!(program.response_decibels(0, 1_234.0, 48_000.0).abs() < 0.01);
        settings.input_gain = -9.5;
        assert_eq!(Program::new(&settings, 48_000.0, 2).headroom, 0.0);
    }

    #[test]
    fn mute_solo_and_split_choose_the_bands() {
        let mut settings = Settings { left: vec![bell(100.0, 6.0), bell(5_000.0, 6.0)], ..Settings::default() };
        let at = |settings: &Settings, channel, frequency| {
            Program::new(settings, 48_000.0, 2).response_decibels(channel, frequency, 48_000.0).round()
        };
        settings.left[0].mute = true;
        assert_eq!((at(&settings, 0, 100.0), at(&settings, 1, 5_000.0)), (0.0, 6.0));
        settings.left[0].mute = false;
        settings.left[0].solo = true;
        assert_eq!((at(&settings, 0, 100.0), at(&settings, 1, 5_000.0)), (6.0, 0.0));
        settings.split_channels = true;
        assert_eq!((at(&settings, 0, 100.0), at(&settings, 1, 100.0)), (6.0, 0.0));
    }

    #[test]
    fn balance_matches_easy_effects() {
        let settings = Settings { balance: 50.0, ..Settings::default() };
        let program = Program::new(&settings, 48_000.0, 2);
        assert_eq!([program.channels[0].gain, program.channels[1].gain], [0.5, 1.5]);
        assert_eq!(Program::new(&settings, 48_000.0, 1).channels[0].gain, 1.0);
    }
}

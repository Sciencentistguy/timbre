//! The filter coefficients for a set of settings, ready for the audio thread.

use std::f64::consts::TAU;

use crate::filter::{Biquad, SECTIONS_PER_BAND, decibels_to_gain, design};
use crate::settings::{GAIN_LIMIT_DB, Settings};

#[derive(Clone, Debug, PartialEq)]
pub struct ChannelProgram {
    /// Each band keeps its own slots, so that changing one band does not disturb the state of the others.
    pub sections: Vec<Biquad>,
    pub gain: f64,
}

impl ChannelProgram {
    const UNITY: Self = Self { sections: Vec::new(), gain: 1.0 };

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
            let mut program = Self::UNITY;
            if settings.bypass_matches_loudness {
                let equalised = Self::new(&Settings { bypass: false, ..settings.clone() }, sample_rate, channels);
                let gain = equalised.loudness_gain(sample_rate, channels);
                program.channels.iter_mut().for_each(|channel| channel.gain = gain);
            }
            return program;
        }
        let mut program = Self::UNITY;
        let limit = |gain: f64| gain.clamp(-GAIN_LIMIT_DB, GAIN_LIMIT_DB);
        let gain = decibels_to_gain(limit(settings.input_gain) + limit(settings.output_gain));
        // There is nothing to balance on a mono device, such as a headset during a call.
        let balance = if channels > 1 { settings.balance.clamp(-100.0, 100.0) / 100.0 } else { 0.0 };
        for (index, channel) in program.channels.iter_mut().enumerate() {
            channel.gain = gain * if index == 0 { 1.0 - balance } else { 1.0 + balance };
            channel.sections = vec![Biquad::IDENTITY; settings.bands(index).len() * SECTIONS_PER_BAND];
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

    /// How many sections the longer channel has.
    pub fn sections(&self) -> usize {
        self.channels.iter().map(|channel| channel.sections.len()).max().unwrap_or(0)
    }

    pub fn response_decibels(&self, channel: usize, frequency: f64, sample_rate: f64) -> f64 {
        10.0 * self.channels[channel % 2].power(TAU * frequency / sample_rate).max(1e-30).log10()
    }

    /// The single gain that changes the loudness of typical music by as much as this program does.
    fn loudness_gain(&self, sample_rate: f64, channels: usize) -> f64 {
        const POINTS: u32 = 400;
        let highest = (sample_rate / 2.0).min(20_000.0);
        let (mut before, mut after) = (0.0, 0.0);
        for index in 0..=POINTS {
            let frequency = 20.0 * (highest / 20.0_f64).powf(f64::from(index) / f64::from(POINTS));
            let weight = music_power(frequency) * loudness_weight(frequency);
            for channel in &self.channels[..channels.clamp(1, 2)] {
                before += weight;
                after += weight * channel.power(TAU * frequency / sample_rate);
            }
        }
        (after / before).sqrt()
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

/// The approximate power of music in each octave, which falls by about 2 dB an octave above the bass.
fn music_power(frequency: f64) -> f64 {
    decibels_to_gain(-2.0 * (frequency / 100.0).log2().max(0.0)).powi(2)
}

/// The K-weighting of ITU-R BS.1770, which defines its filters at 48 kHz.
fn loudness_weight(frequency: f64) -> f64 {
    const HEAD: Biquad = Biquad {
        b0: 1.535_124_859_586_97,
        b1: -2.691_696_189_406_38,
        b2: 1.198_392_810_852_85,
        a1: -1.690_659_293_182_41,
        a2: 0.732_480_774_215_85,
    };
    const LOW_CUT: Biquad = Biquad { b0: 1.0, b1: -2.0, b2: 1.0, a1: -1.990_047_454_833_98, a2: 0.990_072_250_366_21 };
    let omega = TAU * frequency / 48_000.0;
    HEAD.power(omega) * LOW_CUT.power(omega)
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
    fn bypass_can_match_loudness() {
        let gain = |settings: &Settings| {
            let program = Program::new(settings, 48_000.0, 2);
            assert!(program.channels.iter().all(|channel| channel.sections == ChannelProgram::UNITY.sections));
            assert_eq!(program.channels[0].gain, program.channels[1].gain);
            20.0 * program.channels[0].gain.log10()
        };
        let mut settings = Settings { bypass: true, input_gain: -5.0, ..Settings::default() };
        assert_eq!(gain(&settings), 0.0);
        settings.bypass_matches_loudness = true;
        assert!((gain(&settings) + 5.0).abs() < 1e-9);

        // A narrow boost hardly makes music louder, but takes away as much headroom as a wide one.
        settings = Settings { prevents_clipping: true, input_gain: 0.0, left: vec![bell(10_000.0, 9.0)], ..settings };
        assert!((-9.0..-8.5).contains(&gain(&settings)), "{}", gain(&settings));
        settings.left[0].q = 0.1;
        settings.left[0].frequency = 1_000.0;
        assert!((-3.0..0.0).contains(&gain(&settings)), "{}", gain(&settings));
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

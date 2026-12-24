use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

pub const MAX_BANDS: usize = 32;
pub const MAX_SLOPE: u8 = 4;
pub const GAIN_LIMIT_DB: f64 = 36.0;
pub const FREQUENCIES: RangeInclusive<f64> = 10.0..=22_000.0;
pub const QUALITIES: RangeInclusive<f64> = 0.0..=100.0;

/// The shape of a band. Names match Easy Effects' preset files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterKind {
    Off,
    Bell,
    #[serde(rename = "Hi-pass")]
    HighPass,
    #[serde(rename = "Hi-shelf")]
    HighShelf,
    #[serde(rename = "Lo-pass")]
    LowPass,
    #[serde(rename = "Lo-shelf")]
    LowShelf,
    Notch,
    Resonance,
    Allpass,
    Bandpass,
}

impl FilterKind {
    pub fn has_gain(self) -> bool {
        matches!(self, Self::Bell | Self::HighShelf | Self::LowShelf | Self::Resonance)
    }
}

/// How a band's parameters become filter coefficients. Names match Easy Effects' preset files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterMode {
    /// The Audio EQ Cookbook filters, which Equalizer APO and AutoEq also use.
    #[default]
    #[serde(rename = "APO (DR)")]
    Apo,
    /// Easy Effects' default, from LSP Plugins.
    #[serde(rename = "RLC (BT)")]
    Rlc,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub kind: FilterKind,
    #[serde(default)]
    pub mode: FilterMode,
    /// How many times an RLC filter is cascaded. Cookbook filters ignore it.
    #[serde(default = "one")]
    pub slope: u8,
    pub frequency: f64,
    pub q: f64,
    #[serde(default)]
    pub gain: f64,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
}

fn one() -> u8 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub bypass: bool,
    /// Whether bypassed audio is as loud as it would be with the equaliser, instead of being left alone.
    pub bypass_matches_loudness: bool,
    pub input_gain: f64,
    pub output_gain: f64,
    /// From -100, left only, to 100, right only.
    pub balance: f64,
    /// Lowers the level by however much the settings could boost a full-scale sine wave.
    pub prevents_clipping: bool,
    /// Whether `right` applies to the right channel. Otherwise `left` applies to both.
    pub split_channels: bool,
    pub left: Vec<Band>,
    pub right: Vec<Band>,
}

impl Settings {
    pub fn bands(&self, channel: usize) -> &[Band] {
        let bands = if self.split_channels && channel % 2 == 1 { &self.right } else { &self.left };
        &bands[..bands.len().min(MAX_BANDS)]
    }

    /// The bands that can be heard, with their positions.
    pub fn active_bands(&self, channel: usize) -> impl Iterator<Item = (usize, &Band)> {
        let bands = self.bands(channel);
        let any_solo = bands.iter().any(|band| band.solo);
        bands
            .iter()
            .enumerate()
            .filter(move |(_, band)| band.kind != FilterKind::Off && !band.mute && (band.solo || !any_solo))
    }
}

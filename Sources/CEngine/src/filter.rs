//! Turns bands into biquad sections, using the same formulas as Easy Effects' equaliser so that presets sound the same.

use std::f64::consts::{PI, TAU};

use crate::settings::{Band, FilterKind, FilterMode, GAIN_LIMIT_DB, MAX_SLOPE};

pub const SECTIONS_PER_BAND: usize = MAX_SLOPE as usize;

const MIN_APO_Q: f64 = 0.1;
/// Relative to the sample rate. The bilinear transform breaks down at half.
const MAX_FREQUENCY: f64 = 0.49;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biquad {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Biquad {
    pub const IDENTITY: Self = Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b0: b[0] / a[0], b1: b[1] / a[0], b2: b[2] / a[0], a1: a[1] / a[0], a2: a[2] / a[0] }
    }

    /// Discretises `(t0 + t1 s + t2 s²) / (b0 + b1 s + b2 s²)`, where s is relative to the frequency behind `warp`.
    fn bilinear(top: [f64; 3], bottom: [f64; 3], warp: f64) -> Self {
        let expand = |[c0, c1, c2]: [f64; 3]| {
            let (c1, c2) = (c1 * warp, c2 * warp * warp);
            [c0 + c1 + c2, 2.0 * (c0 - c2), c0 - c1 + c2]
        };
        Self::new(expand(top), expand(bottom))
    }

    /// Where the poles resonate, in radians per sample, if they do.
    pub fn resonance(&self) -> Option<f64> {
        let cos = -self.a1 / (2.0 * self.a2.sqrt());
        (cos.abs() < 1.0).then(|| cos.acos())
    }

    pub fn interpolate(from: &Self, to: &Self, progress: f64) -> Self {
        let mix = |from: f64, to: f64| from + (to - from) * progress;
        Self {
            b0: mix(from.b0, to.b0),
            b1: mix(from.b1, to.b1),
            b2: mix(from.b2, to.b2),
            a1: mix(from.a1, to.a1),
            a2: mix(from.a2, to.a2),
        }
    }

    /// The squared magnitude of the response at `omega` radians per sample.
    pub fn power(&self, omega: f64) -> f64 {
        let (sin1, cos1) = omega.sin_cos();
        let (sin2, cos2) = (2.0 * omega).sin_cos();
        let squared = |c0: f64, c1: f64, c2: f64| {
            let real = c0 + c1 * cos1 + c2 * cos2;
            let imaginary = c1 * sin1 + c2 * sin2;
            real * real + imaginary * imaginary
        };
        squared(self.b0, self.b1, self.b2) / squared(1.0, self.a1, self.a2)
    }
}

pub fn decibels_to_gain(decibels: f64) -> f64 {
    10f64.powf(decibels / 20.0)
}

/// Unused sections are left as the identity.
pub fn design(band: &Band, sample_rate: f64) -> [Biquad; SECTIONS_PER_BAND] {
    let mut sections = [Biquad::IDENTITY; SECTIONS_PER_BAND];
    // Flat bands must leave audio exactly as it was, without even rounding errors.
    if band.kind.has_gain() && band.gain == 0.0 {
        return sections;
    }
    if band.frequency > sample_rate * MAX_FREQUENCY && !reaches_below(band.kind) {
        return sections;
    }
    let frequency = band.frequency.clamp(1.0, sample_rate * MAX_FREQUENCY);
    let gain = decibels_to_gain(band.gain.clamp(-GAIN_LIMIT_DB, GAIN_LIMIT_DB));
    match (band.kind, band.mode) {
        (FilterKind::Off, _) => {}
        (_, FilterMode::Apo) | (FilterKind::Bandpass, _) => {
            sections[0] = cookbook(band.kind, frequency / sample_rate, band.q, gain);
        }
        (_, FilterMode::Rlc) => {
            let slope = if band.kind == FilterKind::Notch { 1 } else { band.slope.clamp(1, MAX_SLOPE) };
            let warp = 1.0 / (PI * frequency / sample_rate).tan();
            let (top, bottom, level) = rlc(band.kind, band.q.max(0.0), gain, f64::from(slope));
            sections[..usize::from(slope)].fill(Biquad::bilinear(top, bottom, warp));
            sections[0].b0 *= level;
            sections[0].b1 *= level;
            sections[0].b2 *= level;
        }
    }
    sections
}

/// Whether a band above the highest frequency that the device can play still changes what is below. The rest would
/// otherwise act on the wrong frequencies, such as when a call lowers a headset's sample rate.
fn reaches_below(kind: FilterKind) -> bool {
    matches!(kind, FilterKind::HighPass | FilterKind::LowShelf | FilterKind::Bandpass)
}

/// One of `slope` identical analogue sections, and a gain for the whole cascade.
fn rlc(kind: FilterKind, q: f64, gain: f64, slope: f64) -> ([f64; 3], [f64; 3], f64) {
    let damping = 2.0 / (1.0 + q);
    let pole = [1.0, damping, 1.0];
    match kind {
        FilterKind::LowPass => ([1.0, 0.0, 0.0], pole, 1.0),
        FilterKind::HighPass => ([0.0, 0.0, 1.0], pole, 1.0),
        FilterKind::Notch => ([1.0, 0.0, 1.0], pole, 1.0),
        FilterKind::Allpass => ([1.0, -damping, 1.0], pole, 1.0),
        FilterKind::LowShelf | FilterKind::HighShelf => {
            let tilt = gain.powf(0.25 / slope);
            let (rising, falling) = ([tilt, damping, 1.0 / tilt], [1.0 / tilt, damping, tilt]);
            let level = gain.sqrt();
            if kind == FilterKind::LowShelf { (rising, falling, level) } else { (falling, rising, level) }
        }
        FilterKind::Bell => {
            let section_gain = gain.powf(1.0 / slope);
            let damping = 2.0 * (1.0 / section_gain + section_gain) / (1.0 + 2.0 * q / slope);
            resonator(section_gain, damping)
        }
        FilterKind::Resonance => resonator(gain.powf(1.0 / slope), damping),
        FilterKind::Off | FilterKind::Bandpass => unreachable!("handled by the caller"),
    }
}

fn resonator(gain: f64, damping: f64) -> ([f64; 3], [f64; 3], f64) {
    let (sin, cos) = gain.atan().sin_cos();
    ([1.0, damping * sin, 1.0], [1.0, damping * cos, 1.0], 1.0)
}

/// Robert Bristow-Johnson's Audio EQ Cookbook. `frequency` is relative to the sample rate.
fn cookbook(kind: FilterKind, frequency: f64, q: f64, gain: f64) -> Biquad {
    let (sin, cos) = (TAU * frequency).sin_cos();
    let alpha = sin / (2.0 * q.max(MIN_APO_Q));
    let pole = [1.0 + alpha, -2.0 * cos, 1.0 - alpha];
    let amplitude = gain.sqrt();
    match kind {
        FilterKind::Off => Biquad::IDENTITY,
        FilterKind::LowPass => Biquad::new([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], pole),
        FilterKind::HighPass => Biquad::new([(1.0 + cos) / 2.0, -1.0 - cos, (1.0 + cos) / 2.0], pole),
        FilterKind::Bandpass => Biquad::new([alpha, 0.0, -alpha], pole),
        FilterKind::Notch => Biquad::new([1.0, -2.0 * cos, 1.0], pole),
        FilterKind::Allpass => Biquad::new([1.0 - alpha, -2.0 * cos, 1.0 + alpha], pole),
        FilterKind::Bell | FilterKind::Resonance => Biquad::new(
            [1.0 + alpha * amplitude, -2.0 * cos, 1.0 - alpha * amplitude],
            [1.0 + alpha / amplitude, -2.0 * cos, 1.0 - alpha / amplitude],
        ),
        FilterKind::LowShelf => shelf(amplitude, cos, alpha),
        FilterKind::HighShelf => {
            // A high shelf is a low shelf mirrored about a quarter of the sample rate.
            let mirrored = shelf(amplitude, -cos, alpha);
            Biquad { b1: -mirrored.b1, a1: -mirrored.a1, ..mirrored }
        }
    }
}

fn shelf(amplitude: f64, cos: f64, alpha: f64) -> Biquad {
    let (sum, difference) = (amplitude + 1.0, amplitude - 1.0);
    let beta = 2.0 * alpha * amplitude.sqrt();
    Biquad::new(
        [
            amplitude * (sum - difference * cos + beta),
            2.0 * amplitude * (difference - sum * cos),
            amplitude * (sum - difference * cos - beta),
        ],
        [sum + difference * cos + beta, -2.0 * (difference + sum * cos), sum + difference * cos - beta],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn band(kind: FilterKind, mode: FilterMode, slope: u8, gain: f64) -> Band {
        Band { kind, mode, slope, frequency: 1_000.0, q: 1.5, gain, mute: false, solo: false }
    }

    fn response(band: &Band, frequency: f64) -> f64 {
        let power: f64 = design(band, RATE).iter().map(|s| s.power(TAU * frequency / RATE)).product();
        10.0 * power.log10()
    }

    #[track_caller]
    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 0.02, "{actual} is not {expected}");
    }

    #[test]
    fn gains_are_exact_at_the_centre_and_the_shelf_ends() {
        for mode in [FilterMode::Apo, FilterMode::Rlc] {
            for slope in 1..=4 {
                for gain in [-12.0, 6.0] {
                    let bell = band(FilterKind::Bell, mode, slope, gain);
                    assert_close(response(&bell, 1_000.0), gain);
                    assert_close(response(&bell, 1.0), 0.0);
                    let low = band(FilterKind::LowShelf, mode, slope, gain);
                    assert_close(response(&low, 1.0), gain);
                    assert_close(response(&low, 1_000.0), gain / 2.0);
                    assert_close(response(&low, 23_990.0), 0.0);
                    let high = band(FilterKind::HighShelf, mode, slope, gain);
                    assert_close(response(&high, 1.0), 0.0);
                    assert_close(response(&high, 23_990.0), gain);
                }
            }
        }
    }

    #[test]
    fn passes_fall_by_12_decibels_an_octave_for_each_slope() {
        for (mode, slope) in [(FilterMode::Apo, 1), (FilterMode::Rlc, 1), (FilterMode::Rlc, 3)] {
            let high = band(FilterKind::HighPass, mode, slope, 9.0);
            let fall = response(&high, 40.0) - response(&high, 20.0);
            assert!((fall - 12.04 * f64::from(slope)).abs() < 0.1, "{fall}");
            assert_close(response(&high, 23_990.0), 0.0);
            assert_close(response(&band(FilterKind::LowPass, mode, slope, 9.0), 1.0), 0.0);
        }
    }

    #[test]
    fn allpass_is_flat_and_notch_is_deep() {
        for mode in [FilterMode::Apo, FilterMode::Rlc] {
            for frequency in [50.0, 1_000.0, 9_000.0] {
                assert_close(response(&band(FilterKind::Allpass, mode, 2, 0.0), frequency), 0.0);
            }
            assert!(response(&band(FilterKind::Notch, mode, 1, 0.0), 1_000.0) < -100.0);
        }
    }

    #[test]
    fn bands_above_nyquist_do_not_move_into_the_audible_range() {
        use FilterKind::*;
        for mode in [FilterMode::Apo, FilterMode::Rlc] {
            for kind in [Bell, HighShelf, LowPass, Notch, Resonance, Allpass] {
                let band = Band { frequency: 16_000.0, ..band(kind, mode, 1, 9.0) };
                assert_eq!(design(&band, 16_000.0), [Biquad::IDENTITY; SECTIONS_PER_BAND]);
            }
            let shelf = Band { frequency: 16_000.0, ..band(LowShelf, mode, 1, 9.0) };
            let power: f64 = design(&shelf, 16_000.0).iter().map(|section| section.power(0.01)).product();
            assert_close(10.0 * power.log10(), 9.0);
        }
    }

    #[test]
    fn every_filter_is_stable_up_to_and_beyond_nyquist() {
        use FilterKind::*;
        for kind in [Bell, HighPass, HighShelf, LowPass, LowShelf, Notch, Resonance, Allpass, Bandpass] {
            for mode in [FilterMode::Apo, FilterMode::Rlc] {
                for frequency in [0.0, 10.0, 20_000.0, 30_000.0] {
                    for (q, gain) in [(0.0, 36.0), (100.0, -36.0), (0.7, 0.0)] {
                        let band = Band { frequency, q, ..band(kind, mode, 4, gain) };
                        for section in design(&band, 44_100.0) {
                            let stable = section.a2.abs() < 1.0 && section.a1.abs() < 1.0 + section.a2;
                            assert!(stable, "{band:?} gives {section:?}");
                        }
                    }
                }
            }
        }
    }
}

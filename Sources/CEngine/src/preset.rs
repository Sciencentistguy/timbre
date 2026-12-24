//! Reads and writes Easy Effects' JSON presets and Equalizer APO's text files, which AutoEq also produces.

use std::ops::RangeInclusive;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::settings::{
    Band, FREQUENCIES, FilterKind, FilterMode, GAIN_LIMIT_DB, MAX_BANDS, MAX_SLOPE, QUALITIES, Settings,
};

const BUTTERWORTH_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

#[derive(Debug, Serialize)]
pub struct Import {
    pub settings: Settings,
    /// What could not be reproduced.
    pub warnings: Vec<String>,
}

pub fn import(text: &str) -> Result<Import, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut import = if text.trim_start().starts_with('{') { import_easy_effects(text) } else { import_apo(text) }?;
    if import.settings.split_channels {
        match_sides(&mut import.settings);
    }
    if limit(&mut import.settings) {
        import.warnings.push("Some values were outside Timbre's range, and were brought back into it.".into());
    }
    Ok(import)
}

/// Adds bands that do nothing to the side with fewer of them.
fn match_sides(settings: &mut Settings) {
    let Settings { left, right, .. } = settings;
    let (shorter, longer) = if left.len() < right.len() { (left, right) } else { (right, left) };
    let missing = longer[shorter.len()..].iter();
    shorter.extend(missing.map(|band| Band {
        kind: FilterKind::Bell,
        gain: 0.0,
        mute: false,
        solo: false,
        ..band.clone()
    }));
}

/// Returns whether anything had to change.
fn limit(settings: &mut Settings) -> bool {
    let gains = -GAIN_LIMIT_DB..=GAIN_LIMIT_DB;
    let mut has_changed = false;
    let mut clamp = |value: &mut f64, range: &RangeInclusive<f64>| {
        let clamped = value.clamp(*range.start(), *range.end());
        has_changed |= clamped != *value;
        *value = clamped;
    };
    clamp(&mut settings.input_gain, &gains);
    clamp(&mut settings.output_gain, &gains);
    clamp(&mut settings.balance, &(-100.0..=100.0));
    for band in settings.left.iter_mut().chain(&mut settings.right) {
        clamp(&mut band.frequency, &FREQUENCIES);
        clamp(&mut band.q, &QUALITIES);
        clamp(&mut band.gain, &gains);
    }
    has_changed
}

fn import_easy_effects(text: &str) -> Result<Import, String> {
    let preset: Value = serde_json::from_str(text).map_err(|error| format!("This is not valid JSON: {error}."))?;
    let output = preset.get("output").and_then(Value::as_object).ok_or("This is not an Easy Effects output preset.")?;
    let (name, equaliser) = output
        .iter()
        .find(|(name, _)| *name == "equalizer" || name.starts_with("equalizer#"))
        .ok_or("This preset has no equaliser.")?;

    let mut warnings = Vec::new();
    let others: Vec<_> = output
        .iter()
        .filter(|(other, value)| *other != name && value.is_object())
        .map(|(other, _)| other.split('#').next().unwrap_or(other).replace('_', " "))
        .collect();
    if !others.is_empty() {
        warnings.push(format!("Only the equaliser was imported, not: {}.", others.join(", ")));
    }
    if equaliser.get("mode").and_then(Value::as_str).is_some_and(|mode| mode != "IIR") {
        warnings.push("The equaliser's mode was changed to IIR, which has the same tone but a different phase.".into());
    }
    if flag(equaliser, "bypass") {
        warnings.push("The equaliser was bypassed in this preset, but is active here.".into());
    }
    if ["pitch-left", "pitch-right"].iter().any(|key| number(equaliser, key).is_some_and(|pitch| pitch != 0.0)) {
        warnings.push("Pitch shift is not supported.".into());
    }

    let count = number(equaliser, "num-bands").map_or(MAX_BANDS, |count| count.max(0.0) as usize).min(MAX_BANDS);
    let mut channel = |key| {
        let bands = equaliser.get(key).and_then(Value::as_object);
        bands.map_or_else(Vec::new, |bands| read_bands(bands, count, &mut warnings))
    };
    let left = channel("left");
    let right = channel("right");
    if left.is_empty() {
        return Err("This preset's equaliser has no bands.".into());
    }
    warnings.dedup();
    let settings = Settings {
        bypass: false,
        bypass_matches_loudness: false,
        input_gain: number(equaliser, "input-gain").unwrap_or(0.0),
        output_gain: number(equaliser, "output-gain").unwrap_or(0.0),
        balance: number(equaliser, "balance").unwrap_or(0.0),
        prevents_clipping: false,
        split_channels: flag(equaliser, "split-channels") && !right.is_empty(),
        right: if right.is_empty() { left.clone() } else { right },
        left,
    };
    Ok(Import { settings, warnings })
}

fn read_bands(bands: &Map<String, Value>, count: usize, warnings: &mut Vec<String>) -> Vec<Band> {
    let bands = (0..count).map_while(|index| bands.get(&format!("band{index}")));
    bands
        .enumerate()
        .map(|(index, band)| {
            let position = index + 1;
            let kind = named(band, "type", FilterKind::Bell).unwrap_or_else(|name| {
                warnings.push(format!("Band {position} is off, as “{name}” filters are not supported."));
                FilterKind::Off
            });
            let mode = named(band, "mode", FilterMode::Rlc).unwrap_or_else(|name| {
                warnings.push(format!("Band {position} uses RLC (BT) instead of {name}, and may sound different."));
                FilterMode::Rlc
            });
            if kind == FilterKind::Bandpass && mode == FilterMode::Rlc {
                warnings.push(format!("Band {position} is a band-pass filter, and may sound different."));
            }
            let name = band.get("slope").and_then(Value::as_str).unwrap_or("x1");
            let steepness = name.strip_prefix('x').and_then(|slope| slope.parse::<u8>().ok());
            let slope = steepness.unwrap_or(1).clamp(1, MAX_SLOPE);
            if steepness != Some(slope) {
                warnings.push(format!("Band {position} has a slope of x{slope} instead of {name}."));
            }
            Band {
                kind,
                mode,
                slope,
                frequency: number(band, "frequency").unwrap_or(1_000.0),
                q: number(band, "q").unwrap_or(BUTTERWORTH_Q),
                gain: number(band, "gain").unwrap_or(0.0),
                mute: flag(band, "mute"),
                solo: flag(band, "solo"),
            }
        })
        .collect()
}

/// Presets from PulseEffects store numbers and flags as strings.
fn number(value: &Value, key: &str) -> Option<f64> {
    let value = value.get(key)?;
    value.as_f64().or_else(|| value.as_str()?.parse().ok()).filter(|number| number.is_finite())
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).is_some_and(|value| value.as_bool() == Some(true) || value.as_str() == Some("true"))
}

/// Fails with the name when it is not one of `T`'s.
fn named<T: DeserializeOwned>(value: &Value, key: &str, default: T) -> Result<T, String> {
    let Some(name) = value.get(key).and_then(Value::as_str) else { return Ok(default) };
    serde_json::from_value(Value::from(name)).map_err(|_| name.to_owned())
}

pub fn export_easy_effects(settings: &Settings) -> String {
    let mut settings = settings.clone();
    if !settings.split_channels {
        settings.right = settings.left.clone();
    }
    // Easy Effects has the same number of bands on both sides.
    match_sides(&mut settings);
    let channel = |bands: &[Band]| {
        let bands = bands.iter().enumerate().map(|(index, band)| {
            let value = json!({
                "type": band.kind,
                "mode": band.mode,
                "slope": format!("x{}", band.slope),
                "frequency": band.frequency,
                "q": band.q,
                "gain": band.gain,
                "mute": band.mute,
                "solo": band.solo,
                "width": 4.0,
            });
            (format!("band{index}"), value)
        });
        Value::Object(bands.collect())
    };
    let preset = json!({
        "output": {
            "blocklist": [],
            "equalizer#0": {
                "balance": settings.balance,
                "bypass": false,
                "decramp": "Off",
                "input-gain": settings.input_gain,
                "left": channel(&settings.left),
                "mode": "IIR",
                "num-bands": settings.left.len(),
                "output-gain": settings.output_gain,
                "pitch-left": 0.0,
                "pitch-right": 0.0,
                "right": channel(&settings.right),
                "split-channels": settings.split_channels,
            },
            "plugins_order": ["equalizer#0"],
        }
    });
    format!("{preset:#}\n")
}

/// Mostly follows Easy Effects' reading of the format, so that a file gives the same result in both. Unlike it, this
/// understands decimal commas, bandwidths, and channels.
fn import_apo(text: &str) -> Result<Import, String> {
    let mut settings = Settings::default();
    let mut warnings = Vec::new();
    // Whether the current lines apply to the left and right channels.
    let mut sides = [true; 2];
    for line in text.lines().map(str::trim).filter(|line| !line.starts_with('#')) {
        let Some((command, arguments)) = line.split_once(':') else { continue };
        let words: Vec<_> = arguments.split_whitespace().collect();
        match command.split_whitespace().next().unwrap_or("").to_ascii_lowercase().as_str() {
            "preamp" => match words.first().and_then(|word| decimal(word)) {
                Some(gain) if sides == [true; 2] => settings.input_gain += gain,
                Some(_) => warnings.push(format!("A preamp for only one channel is not supported: “{line}”.")),
                None => warnings.push(format!("This preamp could not be read: “{line}”.")),
            },
            "channel" => {
                let has = |names: [&str; 3]| {
                    words.iter().any(|word| names.iter().any(|name| word.eq_ignore_ascii_case(name)))
                };
                sides = [has(["L", "1", "all"]), has(["R", "2", "all"])];
                if sides == [false; 2] {
                    warnings
                        .push(format!("Only the left and right channels are supported, not “{}”.", words.join(" ")));
                }
            }
            "filter" if words.first().is_some_and(|word| word.eq_ignore_ascii_case("on")) => {
                let Some(band) = apo_band(&words[1..]) else {
                    warnings.push(format!("This filter is not supported: “{line}”."));
                    continue;
                };
                let channels = [&mut settings.left, &mut settings.right].into_iter().zip(sides);
                for (bands, _) in channels.filter(|(_, is_included)| *is_included) {
                    if bands.len() < MAX_BANDS {
                        bands.push(band.clone());
                    } else {
                        warnings.push(format!("Only the first {MAX_BANDS} filters were imported."));
                    }
                }
            }
            "filter" => {}
            _ => warnings.push(format!("This line was ignored: “{line}”.")),
        }
    }
    warnings.dedup();
    if settings.left.is_empty() && settings.right.is_empty() {
        return Err("This file has no Equalizer APO filters that Timbre can use.".into());
    }
    settings.split_channels = settings.left != settings.right;
    Ok(Import { settings, warnings })
}

/// Reads a number in which a comma can only be a decimal point, unless there is also a full stop.
fn decimal(word: &str) -> Option<f64> {
    let separator = if word.contains('.') { "" } else { "." };
    word.replace(',', separator).parse().ok().filter(|number: &f64| number.is_finite())
}

/// Frequencies can also use a comma to separate thousands.
fn frequency(word: &str) -> Option<f64> {
    let is_thousands = word.rsplit_once(',').is_some_and(|(_, digits)| digits.len() == 3);
    if is_thousands { decimal(&word.replace(',', "")) } else { decimal(word) }
}

fn apo_band(words: &[&str]) -> Option<Band> {
    let after = |name: &str| {
        let position = words.iter().position(|word| word.eq_ignore_ascii_case(name))?;
        words.get(position + 1).copied()
    };
    // A value that cannot be read rejects the filter, whereas a missing one has a default.
    let parameter = |name: &str| match after(name) {
        Some(word) => decimal(word).map(Some),
        None => Some(None),
    };
    let q = if after("BW").is_some() {
        let octaves = parameter("Oct")??;
        Some(1.0 / (2.0 * (std::f64::consts::LN_2 / 2.0 * octaves).sinh())).filter(|q| q.is_finite() && *q > 0.0)
    } else {
        parameter("Q")?
    };
    let steepness = words.get(1).map(|word| word.to_ascii_uppercase()).filter(|word| word.ends_with("DB"));
    let frequency = frequency(after("Fc")?)?;
    let gentle = std::f64::consts::SQRT_2 / 3.0;
    let (kind, frequency, q) = match (words.first()?.to_ascii_uppercase().as_str(), steepness.as_deref()) {
        ("PK" | "PEQ" | "MODAL", _) => (FilterKind::Bell, frequency, q.unwrap_or(BUTTERWORTH_Q)),
        ("LP" | "LPQ", _) => (FilterKind::LowPass, frequency, q.unwrap_or(BUTTERWORTH_Q)),
        ("HP" | "HPQ", _) => (FilterKind::HighPass, frequency, q.unwrap_or(BUTTERWORTH_Q)),
        ("BP", _) => (FilterKind::Bandpass, frequency, q.unwrap_or(BUTTERWORTH_Q)),
        ("NO", _) => (FilterKind::Notch, frequency, q.unwrap_or(100.0 / 3.0)),
        ("AP", _) => (FilterKind::Allpass, frequency, q?),
        ("LS", Some("6DB")) => (FilterKind::LowShelf, frequency * 2.0 / 3.0, gentle),
        ("LS", Some("12DB")) => (FilterKind::LowShelf, frequency * 1.5, BUTTERWORTH_Q),
        ("HS", Some("6DB")) => (FilterKind::HighShelf, frequency / BUTTERWORTH_Q, gentle),
        ("HS", Some("12DB")) => (FilterKind::HighShelf, frequency * BUTTERWORTH_Q, BUTTERWORTH_Q),
        ("LS" | "LSC", _) => (FilterKind::LowShelf, frequency, q.unwrap_or(2.0 / 3.0)),
        ("HS" | "HSC", _) => (FilterKind::HighShelf, frequency, q.unwrap_or(2.0 / 3.0)),
        _ => return None,
    };
    let gain = parameter("Gain")?.unwrap_or(0.0);
    Some(Band { kind, mode: FilterMode::Apo, slope: 1, frequency, q, gain, mute: false, solo: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO_EQ: &str = "Preamp: -6.2 dB\r\n\
        Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.70\r\n\
        Filter 2: ON PK Fc 3,218.5 Hz Gain -2.3 dB Q 1.41\r\n\
        Filter 3: OFF PK Fc 1000 Hz Gain 3 dB Q 1\r\n\
        Filter 4: ON HSC Fc 10000 Hz Gain -1.2 dB Q 0.70\r\n";

    #[test]
    fn reads_auto_eq() {
        let import = import(AUTO_EQ).unwrap();
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        assert_eq!(import.settings.input_gain, -6.2);
        let bands: Vec<_> = import.settings.left.iter().map(|b| (b.kind, b.frequency, b.gain, b.q)).collect();
        assert_eq!(
            bands,
            [
                (FilterKind::LowShelf, 105.0, 5.5, 0.7),
                (FilterKind::Bell, 3_218.5, -2.3, 1.41),
                (FilterKind::HighShelf, 10_000.0, -1.2, 0.7),
            ]
        );
    }

    #[test]
    fn easy_effects_presets_survive_a_round_trip() {
        let mut settings = import(AUTO_EQ).unwrap().settings;
        settings.left[0].mode = FilterMode::Rlc;
        settings.left[0].slope = 3;
        settings.left[1].mute = true;
        settings.split_channels = true;
        settings.balance = -12.5;
        let import = import(&export_easy_effects(&settings)).unwrap();
        assert_eq!(import.settings, settings);
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
    }

    #[test]
    fn explains_what_easy_effects_presets_lose() {
        let band = json!({"type": "Ladder-pass", "mode": "LRX (MT)", "frequency": 80.0, "slope": "x2"});
        let bands = json!({"band0": band});
        let equaliser = json!({"num-bands": 1, "mode": "FIR", "left": bands, "right": bands});
        let preset = json!({"output": {"bass_enhancer#0": {}, "equalizer#1": equaliser, "plugins_order": []}});
        let import = import(&preset.to_string()).unwrap();
        assert_eq!(import.settings.left[0].kind, FilterKind::Off);
        let warnings = import.warnings.join("\n");
        for expected in ["bass enhancer", "IIR", "Ladder-pass", "LRX (MT)"] {
            assert!(warnings.contains(expected), "{warnings}");
        }
    }

    #[test]
    fn reads_strings_from_older_presets() {
        let bands = json!({"band0": {"type": "Bell", "mode": "RLC (BT)", "slope": "x1", "gain": "4.5", "mute": "false",
            "frequency": "100", "q": "2", "solo": "true"}});
        let equaliser = json!({"num-bands": "1", "input-gain": "-3", "split-channels": "false", "left": bands});
        let settings = import(&json!({"output": {"equalizer": equaliser}}).to_string()).unwrap().settings;
        assert_eq!((settings.input_gain, settings.left[0].gain, settings.left[0].solo), (-3.0, 4.5, true));
    }

    #[test]
    fn reads_decimal_commas_and_bandwidths() {
        let text = "Preamp: -6,2 dB\nFilter 1: ON PK Fc 1000,5 Hz Gain 5,5 dB Q 1,41\n\
            Filter 2: ON PK Fc 3,218 Hz Gain -6 dB BW Oct 0.1667";
        let import = import(text).unwrap();
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        assert_eq!(import.settings.input_gain, -6.2);
        let [first, second] = &import.settings.left[..] else { panic!("there are two filters") };
        assert_eq!((first.frequency, first.gain, first.q), (1_000.5, 5.5, 1.41));
        assert_eq!(second.frequency, 3_218.0);
        assert!((second.q - 8.65).abs() < 0.01, "{}", second.q);
    }

    #[test]
    fn reads_channels() {
        let text = "Preamp: -3 dB\nChannel: L\nFilter: ON PK Fc 100 Hz Gain 6 dB Q 1\nChannel: R\n\
            Filter: ON PK Fc 200 Hz Gain 2 dB Q 1\nChannel: all\nFilter: ON PK Fc 300 Hz Gain 1 dB Q 1";
        let import = import(text).unwrap();
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        let frequencies = |bands: &[Band]| bands.iter().map(|band| band.frequency).collect::<Vec<_>>();
        assert!(import.settings.split_channels);
        assert_eq!(frequencies(&import.settings.left), [100.0, 300.0]);
        assert_eq!(frequencies(&import.settings.right), [200.0, 300.0]);

        let one_side = super::import("Channel: R\nFilter: ON PK Fc 100 Hz Gain 6 dB Q 1").unwrap().settings;
        assert_eq!((one_side.left[0].gain, one_side.right[0].gain), (0.0, 6.0));
    }

    #[test]
    fn counts_only_active_filters_towards_the_limit() {
        let on = "Filter: ON PK Fc 1000 Hz Gain 3 dB Q 1\n";
        let off = "Filter: OFF PK Fc 1000 Hz Gain 3 dB Q 1\n";
        assert!(import(&(on.repeat(32) + off)).unwrap().warnings.is_empty());
        assert_eq!(import(&on.repeat(33)).unwrap().warnings.len(), 1);
    }

    #[test]
    fn warns_about_values_it_cannot_use() {
        let unreadable = import("Preamp: loud\nFilter: ON PK Fc 1000 Hz Gain x dB Q 1\nFilter: ON PK Fc 50 Hz Q 1");
        assert_eq!(unreadable.unwrap().warnings.len(), 2);
        let bands = json!({"band0": {"type": "Hi-pass", "slope": "x8", "frequency": -100.0, "q": 1.0}});
        let equaliser = json!({"num-bands": 1, "bypass": true, "left": bands, "right": bands});
        let import = import(&json!({"output": {"equalizer#0": equaliser}}).to_string()).unwrap();
        assert_eq!((import.settings.left[0].frequency, import.settings.left[0].slope), (10.0, 4));
        let warnings = import.warnings.join("\n");
        for expected in ["bypassed", "x4 instead of x8", "range"] {
            assert!(warnings.contains(expected), "{warnings}");
        }
    }

    #[test]
    fn exports_sides_with_different_numbers_of_bands() {
        let mut settings = import(AUTO_EQ).unwrap().settings;
        settings.split_channels = true;
        settings.right.truncate(1);
        let imported = import(&export_easy_effects(&settings)).unwrap().settings;
        assert_eq!(imported.left, settings.left);
        assert_eq!(imported.right[0], settings.right[0]);
        assert_eq!(imported.right.len(), imported.left.len());
        assert!(imported.right[1..].iter().all(|band| band.gain == 0.0));
    }

    #[test]
    fn rejects_other_files() {
        for text in ["", "hello", "{", "{}", r#"{"input": {}}"#, r#"{"output": {}}"#, "GraphicEQ: 20 -1; 30 2"] {
            assert!(import(text).is_err(), "{text}");
        }
    }
}

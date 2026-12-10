//! Sound effects on a clip: equaliser, echo, reverb and pitch shift, and the
//! voice presets made of them (decision record 0110).
//!
//! Like the picture effects, these only *describe* the sound. They are computed
//! by `kadr-media`'s `sound_processing`, in Rust, by the same code for the
//! preview, the export and Android, so a clip sounds the same everywhere.
//!
//! Whatever the order of a clip's effects list, its sound effects apply in a
//! fixed order: the pitch shift, then the equaliser, then the echo, then the
//! reverb. A clip has at most one of each, and each can be turned off without
//! being deleted ([`crate::effect::Effect::is_enabled`]).

use serde::{Deserialize, Serialize};

use crate::effect::EffectKind;

/// The lowest frequency a setting may name, in hertz.
pub const LOWEST_FREQUENCY_IN_HERTZ: f32 = 20.0;
/// The highest frequency a setting may name, in hertz.
pub const HIGHEST_FREQUENCY_IN_HERTZ: f32 = 20_000.0;

/// A three-band equaliser, with an optional low cut and high cut.
///
/// The low band is a shelf below its frequency, the middle band a bell around
/// its frequency (about an octave and a half wide), the high band a shelf above
/// its frequency. The cuts remove everything below (low cut) or above (high cut)
/// their frequency, steeply (24 dB per octave): together they make the thin sound
/// of a telephone or a radio.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Equalizer {
    /// Removes the sound below this frequency (a high-pass filter), or nothing.
    pub low_cut_in_hertz: Option<f32>,
    /// Boost (positive) or cut (negative) of the low band, in decibels.
    pub low_gain_in_decibels: f32,
    /// Where the low band ends.
    pub low_frequency_in_hertz: f32,
    /// Boost or cut of the middle band, in decibels.
    pub mid_gain_in_decibels: f32,
    /// The middle band's centre.
    pub mid_frequency_in_hertz: f32,
    /// Boost or cut of the high band, in decibels.
    pub high_gain_in_decibels: f32,
    /// Where the high band starts.
    pub high_frequency_in_hertz: f32,
    /// Removes the sound above this frequency (a low-pass filter), or nothing.
    pub high_cut_in_hertz: Option<f32>,
}

impl Equalizer {
    /// The largest boost or cut of a band, in decibels.
    pub const LARGEST_GAIN_IN_DECIBELS: f32 = 24.0;

    /// Changes nothing: every band at 0 dB, no cut, at the usual frequencies
    /// (250 Hz, 1 kHz, 4 kHz).
    pub const FLAT: Self = Self {
        low_cut_in_hertz: None,
        low_gain_in_decibels: 0.0,
        low_frequency_in_hertz: 250.0,
        mid_gain_in_decibels: 0.0,
        mid_frequency_in_hertz: 1_000.0,
        high_gain_in_decibels: 0.0,
        high_frequency_in_hertz: 4_000.0,
        high_cut_in_hertz: None,
    };
}

/// Repeats the sound after a delay, each repeat quieter than the one before.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Echo {
    /// Time between the sound and its first repeat, and between repeats.
    pub delay_in_seconds: f32,
    /// Each repeat's level, as a fraction of the previous repeat's: 0 gives a
    /// single repeat, 0.9 a long tail.
    pub feedback_fraction: f32,
    /// The first repeat's level, as a fraction of the sound's. The sound itself
    /// keeps its level.
    pub volume_fraction: f32,
}

impl Echo {
    /// The shortest delay (a very short delay colours the sound like a metal tube).
    pub const SHORTEST_DELAY_IN_SECONDS: f32 = 0.001;
    /// The longest delay.
    pub const LONGEST_DELAY_IN_SECONDS: f32 = 2.0;
    /// The most feedback: more would make the repeats ring forever.
    pub const LARGEST_FEEDBACK_FRACTION: f32 = 0.9;

    /// A clear echo: a quarter of a second, half as loud, three or four repeats.
    pub const DEFAULT: Self = Self {
        delay_in_seconds: 0.25,
        feedback_fraction: 0.35,
        volume_fraction: 0.5,
    };
}

/// The sound of a room: many quick reflections dying away (a Freeverb-style
/// reverberator).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Reverb {
    /// How large the room sounds: 0 a small room, 1 a hall (a longer tail).
    pub room_size_fraction: f32,
    /// How much the walls soften the reflections: 0 bright, 1 dull.
    pub damping_fraction: f32,
    /// How much of the result is the room's sound: 0 the sound unchanged, 1 the
    /// room's sound only.
    pub mix_fraction: f32,
}

impl Reverb {
    /// A medium room, a third of the result.
    pub const DEFAULT: Self = Self {
        room_size_fraction: 0.5,
        damping_fraction: 0.5,
        mix_fraction: 0.3,
    };
}

/// Raises or lowers the sound's pitch without changing its length.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PitchShift {
    /// How far the pitch moves, in semitones: 12 is one octave up, −12 one octave
    /// down. Fractions are allowed.
    pub semitones: f32,
}

impl PitchShift {
    /// The largest shift either way, in semitones (one octave).
    pub const LARGEST_SHIFT_IN_SEMITONES: f32 = 12.0;

    /// How much the frequencies are multiplied by: 2 for an octave up.
    pub fn frequency_ratio(self) -> f64 {
        2.0_f64.powf(f64::from(self.semitones) / 12.0)
    }
}

/// Ready-made voices, each a set of sound effects that replaces the clip's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePreset {
    /// Lower and fuller: four semitones down, warmer lows.
    Deeper,
    /// Higher and lighter: four semitones up.
    Higher,
    /// Metallic and buzzing: a very short echo ringing on itself, slightly lower.
    Robot,
    /// Thin, as through a telephone: only 300 Hz to 3.4 kHz.
    Telephone,
    /// A small loudspeaker: lows and highs cut, the middle pushed forward.
    Radio,
}

impl VoicePreset {
    /// Every preset, in the order menus show them.
    pub const ALL: [Self; 5] = [
        Self::Deeper,
        Self::Higher,
        Self::Robot,
        Self::Telephone,
        Self::Radio,
    ];

    /// The preset's name in files and for Claude, for example `"telephone"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Deeper => "deeper",
            Self::Higher => "higher",
            Self::Robot => "robot",
            Self::Telephone => "telephone",
            Self::Radio => "radio",
        }
    }

    /// The preset called `name` (see [`Self::name`]).
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// The sound effects that make this voice, in processing order.
    pub fn sound_effects(self) -> Vec<EffectKind> {
        match self {
            Self::Deeper => vec![
                EffectKind::PitchShift(PitchShift { semitones: -4.0 }),
                EffectKind::Equalizer(Equalizer {
                    low_gain_in_decibels: 3.0,
                    ..Equalizer::FLAT
                }),
            ],
            Self::Higher => vec![
                EffectKind::PitchShift(PitchShift { semitones: 4.0 }),
                EffectKind::Equalizer(Equalizer {
                    low_cut_in_hertz: Some(120.0),
                    ..Equalizer::FLAT
                }),
            ],
            Self::Robot => vec![
                EffectKind::PitchShift(PitchShift { semitones: -2.0 }),
                EffectKind::Equalizer(Equalizer {
                    low_cut_in_hertz: Some(150.0),
                    mid_gain_in_decibels: 4.0,
                    mid_frequency_in_hertz: 1_500.0,
                    ..Equalizer::FLAT
                }),
                EffectKind::Echo(Echo {
                    delay_in_seconds: 0.012,
                    feedback_fraction: 0.75,
                    volume_fraction: 0.9,
                }),
            ],
            Self::Telephone => vec![EffectKind::Equalizer(Equalizer {
                low_cut_in_hertz: Some(300.0),
                mid_gain_in_decibels: 6.0,
                mid_frequency_in_hertz: 1_500.0,
                high_cut_in_hertz: Some(3_400.0),
                ..Equalizer::FLAT
            })],
            Self::Radio => vec![
                EffectKind::Equalizer(Equalizer {
                    low_cut_in_hertz: Some(500.0),
                    mid_gain_in_decibels: 8.0,
                    mid_frequency_in_hertz: 2_000.0,
                    high_cut_in_hertz: Some(5_000.0),
                    ..Equalizer::FLAT
                }),
                EffectKind::Reverb(Reverb {
                    room_size_fraction: 0.15,
                    damping_fraction: 0.7,
                    mix_fraction: 0.12,
                }),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_octave_doubles_the_frequencies() {
        assert!((PitchShift { semitones: 12.0 }.frequency_ratio() - 2.0).abs() < 1e-12);
        assert!((PitchShift { semitones: -12.0 }.frequency_ratio() - 0.5).abs() < 1e-12);
        assert!((PitchShift { semitones: 0.0 }.frequency_ratio() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn presets_are_found_by_name_and_use_each_effect_once() {
        for preset in VoicePreset::ALL {
            assert_eq!(VoicePreset::named(preset.name()), Some(preset));
            let effects = preset.sound_effects();
            assert!(!effects.is_empty());
            for (index, effect) in effects.iter().enumerate() {
                assert!(effect.is_sound_effect());
                assert!(
                    effects[index + 1..]
                        .iter()
                        .all(|other| std::mem::discriminant(other) != std::mem::discriminant(effect)),
                    "{preset:?} uses a {} twice",
                    effect.display_name()
                );
            }
        }
        assert_eq!(VoicePreset::named("chipmunk"), None);
    }
}

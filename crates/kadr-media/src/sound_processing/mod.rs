//! Processing decoded sound in plain Rust: sample-rate conversion, speed changes
//! with or without the pitch, and the clips' sound effects.
//!
//! Everything here works on interleaved stereo `f32` samples and runs the same
//! on every platform, so the preview, the export and Android sound the same
//! (decision record 0110). The FFmpeg backend still uses FFmpeg's own filters to
//! decode a range of sound at a speed; the Android backend uses
//! [`resampling`] and [`time_stretch`] for that.
//!
//! | Module | Does |
//! |---|---|
//! | [`resampling`] | windowed-sinc sample-rate conversion, and squeezing or stretching sound to an exact length like a tape (speed changes that do not keep the pitch) |
//! | [`time_stretch`] | WSOLA: faster or slower, keeping the pitch |
//! | [`pitch_shift`] | higher or lower, keeping the length |
//! | [`equalizer`] | low, middle and high bands, low and high cuts (biquads) |
//! | [`echo`] | repeats after a delay, with feedback |
//! | [`reverb`] | a Freeverb-style room |
//!
//! [`SoundEffectChain`] applies a clip's enabled sound effects in their fixed
//! order: pitch shift, equaliser, echo, reverb.

pub mod echo;
pub mod equalizer;
pub mod pitch_shift;
pub mod resampling;
pub mod reverb;
pub mod time_stretch;

use kadr_core::effect::{Effect, EffectKind};
use kadr_core::sound_effect::{Echo, Equalizer, PitchShift, Reverb};

use crate::audio_buffer::AudioBuffer;

/// A clip's enabled sound effects, in the order they apply. Two chains are equal
/// when they change the sound in the same way, so a chain can be part of what a
/// mixer remembers a processed sound by.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundEffectChain {
    pitch_shift: Option<PitchShift>,
    equalizer: Option<Equalizer>,
    echo: Option<Echo>,
    reverb: Option<Reverb>,
}

impl SoundEffectChain {
    /// The enabled sound effects among `effects` (a clip's list, which may hold
    /// picture effects too). A clip has at most one of each kind; if a list had
    /// more, the last one would win.
    pub fn of_enabled_effects(effects: &[Effect]) -> Self {
        let mut chain = Self::default();
        for effect in effects.iter().filter(|effect| effect.is_enabled) {
            match &effect.kind {
                EffectKind::PitchShift(pitch_shift) => chain.pitch_shift = Some(*pitch_shift),
                EffectKind::Equalizer(equalizer) => chain.equalizer = Some(*equalizer),
                EffectKind::Echo(echo) => chain.echo = Some(*echo),
                EffectKind::Reverb(reverb) => chain.reverb = Some(*reverb),
                EffectKind::ColorAdjustment(_)
                | EffectKind::ColorLut(_)
                | EffectKind::TrackedBlur(_)
                | EffectKind::Stabilization(_)
                | EffectKind::ChromaKey(_)
                | EffectKind::Sharpen(_)
                | EffectKind::Vignette(_) => {}
            }
        }
        chain
    }

    /// Whether the chain leaves the sound unchanged.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The sound with every effect of the chain applied, in order. It keeps its
    /// length exactly.
    pub fn apply(&self, sound: AudioBuffer) -> AudioBuffer {
        if self.is_empty() {
            return sound;
        }
        let sample_rate = sound.sample_rate_in_hertz();
        let mut samples = sound.interleaved_samples().to_vec();
        if let Some(pitch_shift) = &self.pitch_shift {
            samples = pitch_shift::shift_pitch(&samples, sample_rate, pitch_shift);
        }
        if let Some(equalizer) = &self.equalizer {
            equalizer::apply_equalizer(&mut samples, sample_rate, equalizer);
        }
        if let Some(echo) = &self.echo {
            echo::apply_echo(&mut samples, sample_rate, echo);
        }
        if let Some(reverb) = &self.reverb {
            reverb::apply_reverb(&mut samples, sample_rate, reverb);
        }
        AudioBuffer::from_interleaved_stereo(sample_rate, samples)
    }
}

#[cfg(test)]
mod tests {
    use kadr_core::ids::EffectId;

    use super::*;

    fn effect(raw_id: u64, is_enabled: bool, kind: EffectKind) -> Effect {
        Effect {
            id: EffectId::from_raw(raw_id),
            is_enabled,
            kind,
        }
    }

    #[test]
    fn only_enabled_sound_effects_are_kept() {
        let effects = [
            effect(
                1,
                true,
                EffectKind::ColorAdjustment(kadr_core::effect::ColorAdjustment::NEUTRAL),
            ),
            effect(2, false, EffectKind::Echo(Echo::DEFAULT)),
            effect(3, true, EffectKind::Reverb(Reverb::DEFAULT)),
        ];
        let chain = SoundEffectChain::of_enabled_effects(&effects);
        assert_eq!(chain.echo, None);
        assert_eq!(chain.reverb, Some(Reverb::DEFAULT));
        assert!(!chain.is_empty());
        assert!(SoundEffectChain::of_enabled_effects(&effects[..2]).is_empty());
    }

    #[test]
    fn the_chain_keeps_the_length_and_an_empty_chain_the_sound() {
        let sound = AudioBuffer::from_interleaved_stereo(
            48_000,
            (0..9_600)
                .map(|index| ((index as f32) * 0.05).sin() * 0.3)
                .collect(),
        );
        assert_eq!(SoundEffectChain::default().apply(sound.clone()), sound);

        let effects = [
            effect(
                1,
                true,
                EffectKind::PitchShift(PitchShift { semitones: 3.0 }),
            ),
            effect(2, true, EffectKind::Equalizer(Equalizer::FLAT)),
            effect(3, true, EffectKind::Echo(Echo::DEFAULT)),
            effect(4, true, EffectKind::Reverb(Reverb::DEFAULT)),
        ];
        let processed = SoundEffectChain::of_enabled_effects(&effects).apply(sound.clone());
        assert_eq!(processed.samples_per_channel(), sound.samples_per_channel());
        assert_ne!(processed, sound);
    }
}

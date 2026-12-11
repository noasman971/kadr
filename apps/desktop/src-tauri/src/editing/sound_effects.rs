//! Sound effects and the pitch choice of a speed (phase 8p, decision records
//! 0110 and 0111): the Sound inspector's equaliser, echo, reverb, pitch shift
//! and voice presets, each turned off without being deleted, and whether a
//! clip's sound keeps its pitch when sped up or slowed down.

use kadr_core::commands::{
    AddEffect, RemoveEffect, ReplaceEffect, SetEffectEnabled, SetSoundEffects, SetSpeedKeepsPitch,
};
use kadr_core::effect::{Effect, EffectKind};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::sound_effect::{Echo, Equalizer, PitchShift, Reverb, VoicePreset};
use serde::Deserialize;

use super::EditOutcome;

/// Undo label of a sound effect added or changed.
const SET_SOUND_EFFECT_UNDO_LABEL: &str = "setSoundEffect";
/// Undo labels of a sound effect turned on and off.
const SHOW_SOUND_EFFECT_UNDO_LABEL: &str = "turnSoundEffectOn";
const HIDE_SOUND_EFFECT_UNDO_LABEL: &str = "turnSoundEffectOff";
/// Undo label of a sound effect removed.
const REMOVE_SOUND_EFFECT_UNDO_LABEL: &str = "removeSoundEffect";
/// Undo label of a voice preset applied, or every sound effect removed.
const APPLY_VOICE_PRESET_UNDO_LABEL: &str = "applyVoicePreset";
const REMOVE_SOUND_EFFECTS_UNDO_LABEL: &str = "removeSoundEffects";
/// Undo label of the pitch choice changed.
const SET_KEEPS_PITCH_UNDO_LABEL: &str = "setKeepsPitch";

/// The settings of one sound effect that change; the others keep the value
/// they have in the project when the request is applied (their defaults when
/// the clip has no such effect yet).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum SoundEffectChanges {
    /// The equaliser. A cut of 0 removes that cut.
    Equalizer {
        /// The low cut's frequency.
        low_cut_hertz: Option<f32>,
        /// The low shelf's gain.
        low_gain_decibels: Option<f32>,
        /// The low shelf's frequency.
        low_frequency_hertz: Option<f32>,
        /// The middle bell's gain.
        mid_gain_decibels: Option<f32>,
        /// The middle bell's centre.
        mid_frequency_hertz: Option<f32>,
        /// The high shelf's gain.
        high_gain_decibels: Option<f32>,
        /// The high shelf's frequency.
        high_frequency_hertz: Option<f32>,
        /// The high cut's frequency.
        high_cut_hertz: Option<f32>,
    },
    /// The echo.
    Echo {
        /// Time between repeats.
        delay_seconds: Option<f32>,
        /// Each repeat's level relative to the one before.
        feedback: Option<f32>,
        /// The first repeat's level.
        volume: Option<f32>,
    },
    /// The reverb.
    Reverb {
        /// From a small room (0) to a hall (1).
        room_size: Option<f32>,
        /// How quickly the high frequencies die away.
        damping: Option<f32>,
        /// How much of the room is heard.
        mix: Option<f32>,
    },
    /// The pitch shift.
    PitchShift {
        /// From −12 to 12 semitones.
        semitones: Option<f32>,
    },
}

/// A voice preset, as the interface names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VoicePresetChoice {
    /// Lower and fuller.
    Deeper,
    /// Higher and lighter.
    Higher,
    /// Metallic, flat.
    Robot,
    /// Thin, through a telephone.
    Telephone,
    /// An old radio.
    Radio,
}

impl VoicePresetChoice {
    fn preset(self) -> VoicePreset {
        match self {
            Self::Deeper => VoicePreset::Deeper,
            Self::Higher => VoicePreset::Higher,
            Self::Robot => VoicePreset::Robot,
            Self::Telephone => VoicePreset::Telephone,
            Self::Radio => VoicePreset::Radio,
        }
    }
}

impl SoundEffectChanges {
    /// Whether `kind` is the kind of effect these changes are for.
    fn is_for(&self, kind: &EffectKind) -> bool {
        matches!(
            (self, kind),
            (Self::Equalizer { .. }, EffectKind::Equalizer(_))
                | (Self::Echo { .. }, EffectKind::Echo(_))
                | (Self::Reverb { .. }, EffectKind::Reverb(_))
                | (Self::PitchShift { .. }, EffectKind::PitchShift(_))
        )
    }

    /// The effect's settings after the change, from `current` (`None` for a
    /// new effect: the defaults, and no pitch shift).
    fn applied_to(&self, current: Option<&EffectKind>) -> EffectKind {
        let cut = |hertz: f32| (hertz > 0.0).then_some(hertz);
        match *self {
            Self::Equalizer {
                low_cut_hertz,
                low_gain_decibels,
                low_frequency_hertz,
                mid_gain_decibels,
                mid_frequency_hertz,
                high_gain_decibels,
                high_frequency_hertz,
                high_cut_hertz,
            } => {
                let before = match current {
                    Some(EffectKind::Equalizer(equalizer)) => *equalizer,
                    _ => Equalizer::FLAT,
                };
                EffectKind::Equalizer(Equalizer {
                    low_cut_in_hertz: low_cut_hertz.map_or(before.low_cut_in_hertz, cut),
                    low_gain_in_decibels: low_gain_decibels.unwrap_or(before.low_gain_in_decibels),
                    low_frequency_in_hertz: low_frequency_hertz
                        .unwrap_or(before.low_frequency_in_hertz),
                    mid_gain_in_decibels: mid_gain_decibels.unwrap_or(before.mid_gain_in_decibels),
                    mid_frequency_in_hertz: mid_frequency_hertz
                        .unwrap_or(before.mid_frequency_in_hertz),
                    high_gain_in_decibels: high_gain_decibels
                        .unwrap_or(before.high_gain_in_decibels),
                    high_frequency_in_hertz: high_frequency_hertz
                        .unwrap_or(before.high_frequency_in_hertz),
                    high_cut_in_hertz: high_cut_hertz.map_or(before.high_cut_in_hertz, cut),
                })
            }
            Self::Echo {
                delay_seconds,
                feedback,
                volume,
            } => {
                let before = match current {
                    Some(EffectKind::Echo(echo)) => *echo,
                    _ => Echo::DEFAULT,
                };
                EffectKind::Echo(Echo {
                    delay_in_seconds: delay_seconds.unwrap_or(before.delay_in_seconds),
                    feedback_fraction: feedback.unwrap_or(before.feedback_fraction),
                    volume_fraction: volume.unwrap_or(before.volume_fraction),
                })
            }
            Self::Reverb {
                room_size,
                damping,
                mix,
            } => {
                let before = match current {
                    Some(EffectKind::Reverb(reverb)) => *reverb,
                    _ => Reverb::DEFAULT,
                };
                EffectKind::Reverb(Reverb {
                    room_size_fraction: room_size.unwrap_or(before.room_size_fraction),
                    damping_fraction: damping.unwrap_or(before.damping_fraction),
                    mix_fraction: mix.unwrap_or(before.mix_fraction),
                })
            }
            Self::PitchShift { semitones } => {
                let before = match current {
                    Some(EffectKind::PitchShift(pitch_shift)) => pitch_shift.semitones,
                    _ => 0.0,
                };
                EffectKind::PitchShift(PitchShift {
                    semitones: semitones.unwrap_or(before),
                })
            }
        }
    }
}

/// Adds a sound effect to a clip, or changes the one it has of that kind, as
/// one undo step. The effect added is turned on; one turned off stays off.
///
/// # Errors
///
/// When the clip does not exist or has no sound, or a setting is out of range.
pub fn set_sound_effect(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: SoundEffectChanges,
) -> Result<EditOutcome, EditError> {
    let existing = session
        .project()
        .require_clip(clip_id)?
        .1
        .effects
        .iter()
        .find(|effect| changes.is_for(&effect.kind))
        .cloned();
    let settings = changes.applied_to(existing.as_ref().map(|effect| &effect.kind));
    if existing
        .as_ref()
        .is_some_and(|effect| effect.kind == settings)
    {
        return Ok(EditOutcome::default());
    }
    session.transaction(SET_SOUND_EFFECT_UNDO_LABEL, |transaction| {
        match existing {
            Some(effect) => {
                transaction.execute(ReplaceEffect::new(clip_id, effect.id, settings))?;
            }
            None => {
                transaction.execute(AddEffect::new(clip_id, settings))?;
            }
        }
        Ok(EditOutcome::default())
    })
}

/// Turns a sound effect off (kept, not heard) or back on, as one undo step.
///
/// # Errors
///
/// When the effect does not exist or is not a sound effect.
pub fn set_sound_effect_enabled(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
    is_enabled: bool,
) -> Result<EditOutcome, EditError> {
    let effect = sound_effect_of(session.project(), clip_id, effect_id)?;
    if effect.is_enabled == is_enabled {
        return Ok(EditOutcome::default());
    }
    let label = if is_enabled {
        SHOW_SOUND_EFFECT_UNDO_LABEL
    } else {
        HIDE_SOUND_EFFECT_UNDO_LABEL
    };
    session.transaction(label, |transaction| {
        transaction.execute(SetEffectEnabled::new(clip_id, effect_id, is_enabled))?;
        Ok(EditOutcome::default())
    })
}

/// Removes a sound effect, as one undo step.
///
/// # Errors
///
/// When the effect does not exist or is not a sound effect.
pub fn remove_sound_effect(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
) -> Result<EditOutcome, EditError> {
    sound_effect_of(session.project(), clip_id, effect_id)?;
    session.transaction(REMOVE_SOUND_EFFECT_UNDO_LABEL, |transaction| {
        transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
        Ok(EditOutcome::default())
    })
}

/// Replaces every sound effect of a clip with a voice preset's, or removes
/// them all (`None`), as one undo step. Picture effects stay.
///
/// # Errors
///
/// When the clip does not exist or has no sound.
pub fn apply_voice_preset(
    session: &mut EditSession,
    clip_id: ClipId,
    preset: Option<VoicePresetChoice>,
) -> Result<EditOutcome, EditError> {
    let has_sound_effects = session
        .project()
        .require_clip(clip_id)?
        .1
        .effects
        .iter()
        .any(|effect| effect.kind.is_sound_effect());
    let (label, kinds) = match preset {
        Some(choice) => (
            APPLY_VOICE_PRESET_UNDO_LABEL,
            choice.preset().sound_effects(),
        ),
        None if has_sound_effects => (REMOVE_SOUND_EFFECTS_UNDO_LABEL, Vec::new()),
        None => return Ok(EditOutcome::default()),
    };
    session.transaction(label, |transaction| {
        transaction.execute(SetSoundEffects::new(clip_id, kinds))?;
        Ok(EditOutcome::default())
    })
}

/// Chooses whether a clip's sound keeps its pitch at its speed (`true`) or
/// rises and falls with it like a tape (`false`), as one undo step.
///
/// # Errors
///
/// When the clip does not exist, has no sound or is not a media clip.
pub fn set_speed_keeps_pitch(
    session: &mut EditSession,
    clip_id: ClipId,
    keeps_pitch: bool,
) -> Result<EditOutcome, EditError> {
    session.transaction(SET_KEEPS_PITCH_UNDO_LABEL, |transaction| {
        transaction.execute(SetSpeedKeepsPitch::new(clip_id, keeps_pitch))?;
        Ok(EditOutcome::default())
    })
}

/// The sound effect `effect_id` of clip `clip_id`.
fn sound_effect_of(
    project: &Project,
    clip_id: ClipId,
    effect_id: EffectId,
) -> Result<&Effect, EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    let effect = clip
        .effects
        .iter()
        .find(|effect| effect.id == effect_id)
        .ok_or_else(|| EditError::EffectNotFound {
            clip_id,
            effect_id,
            existing_effect_ids: clip.effects.iter().map(|effect| effect.id).collect(),
        })?;
    if !effect.kind.is_sound_effect() {
        return Err(EditError::NotASoundEffect {
            effect_name: effect.kind.display_name(),
        });
    }
    Ok(effect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{TimeSpan, Timestamp};
    use kadr_core::timeline::TrackKind;
    use std::path::PathBuf;

    fn session_with_a_voice() -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("C:/sound/voice.wav"),
                display_name: "voice.wav".to_string(),
                kind: MediaKind::Audio,
                duration: Some(TimeSpan::from_whole_seconds(10)),
                picture_size: None,
                frame_rate: None,
                audio_format: Some(AudioFormat {
                    sample_rate_in_hertz: 48_000,
                    channel_count: 2,
                }),
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(5),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, clip_id)
    }

    fn effects(session: &EditSession, clip_id: ClipId) -> Vec<Effect> {
        session
            .project()
            .require_clip(clip_id)
            .unwrap()
            .1
            .effects
            .clone()
    }

    #[test]
    fn changes_name_their_kind_and_only_their_settings() {
        let changes: SoundEffectChanges =
            serde_json::from_str(r#"{"kind": "echo", "delaySeconds": 0.4}"#).unwrap();
        assert_eq!(
            changes.applied_to(None),
            EffectKind::Echo(Echo {
                delay_in_seconds: 0.4,
                ..Echo::DEFAULT
            })
        );
        let changes: SoundEffectChanges =
            serde_json::from_str(r#"{"kind": "equalizer", "lowCutHertz": 0}"#).unwrap();
        let telephone = Equalizer {
            low_cut_in_hertz: Some(300.0),
            ..Equalizer::FLAT
        };
        assert_eq!(
            changes.applied_to(Some(&EffectKind::Equalizer(telephone))),
            EffectKind::Equalizer(Equalizer::FLAT)
        );
        assert!(
            serde_json::from_str::<SoundEffectChanges>(r#"{"kind": "echo", "mix": 0.4}"#).is_err()
        );
    }

    #[test]
    fn an_effect_is_added_changed_turned_off_and_removed_one_step_each() {
        let (mut session, clip_id) = session_with_a_voice();
        set_sound_effect(
            &mut session,
            clip_id,
            SoundEffectChanges::Reverb {
                room_size: None,
                damping: None,
                mix: Some(0.4),
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some(SET_SOUND_EFFECT_UNDO_LABEL));
        let reverb = effects(&session, clip_id)[0].clone();
        assert!(reverb.is_enabled);

        set_sound_effect_enabled(&mut session, clip_id, reverb.id, false).unwrap();
        assert_eq!(
            session.next_undo_label(),
            Some(HIDE_SOUND_EFFECT_UNDO_LABEL)
        );
        set_sound_effect(
            &mut session,
            clip_id,
            SoundEffectChanges::Reverb {
                room_size: Some(0.9),
                damping: None,
                mix: None,
            },
        )
        .unwrap();
        let changed = effects(&session, clip_id)[0].clone();
        assert_eq!(changed.id, reverb.id);
        assert!(!changed.is_enabled, "a change keeps it off");
        assert_eq!(
            changed.kind,
            EffectKind::Reverb(Reverb {
                room_size_fraction: 0.9,
                mix_fraction: 0.4,
                ..Reverb::DEFAULT
            })
        );

        remove_sound_effect(&mut session, clip_id, reverb.id).unwrap();
        assert!(effects(&session, clip_id).is_empty());
        session.undo().unwrap();
        assert_eq!(effects(&session, clip_id).len(), 1);
    }

    #[test]
    fn a_preset_replaces_the_sound_effects_and_none_removes_them() {
        let (mut session, clip_id) = session_with_a_voice();
        apply_voice_preset(&mut session, clip_id, Some(VoicePresetChoice::Robot)).unwrap();
        let kinds: Vec<EffectKind> = effects(&session, clip_id)
            .into_iter()
            .map(|effect| effect.kind)
            .collect();
        assert_eq!(kinds, VoicePreset::Robot.sound_effects());

        apply_voice_preset(&mut session, clip_id, None).unwrap();
        assert_eq!(
            session.next_undo_label(),
            Some(REMOVE_SOUND_EFFECTS_UNDO_LABEL)
        );
        assert!(effects(&session, clip_id).is_empty());
        let steps = session.undo_history_labels().len();
        apply_voice_preset(&mut session, clip_id, None).unwrap();
        assert_eq!(session.undo_history_labels().len(), steps);
    }

    #[test]
    fn the_pitch_choice_is_one_step() {
        let (mut session, clip_id) = session_with_a_voice();
        set_speed_keeps_pitch(&mut session, clip_id, false).unwrap();
        assert_eq!(session.next_undo_label(), Some(SET_KEEPS_PITCH_UNDO_LABEL));
        let (_, clip) = session.project().require_clip(clip_id).unwrap();
        let kadr_core::clip::ClipContent::Media(segment) = &clip.content else {
            panic!("a media clip");
        };
        assert!(!segment.keeps_pitch);
    }
}

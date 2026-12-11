//! Sound effect tools: a clip's equaliser, echo, reverb and pitch shift, and
//! the voice presets made of them (decision record 0110).

use kadr_core::clip::Clip;
use kadr_core::commands::{
    AddEffect, CreatedObjectsExt, RemoveEffect, ReplaceEffect, SetEffectEnabled, SetSoundEffects,
};
use kadr_core::effect::{Effect, EffectKind};
use kadr_core::history::Transaction;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::sound_effect::{Echo, Equalizer, PitchShift, Reverb, VoicePreset};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::toolbox::ToolCall;
use crate::tools::timeline_tools::missing_created_object;
use crate::views::EffectView;

/// The sound effect tools.
pub(crate) fn sound_effect_tools() -> Vec<ToolEntry> {
    vec![declare_tool(
        "set_sound_effects",
        "Change a clip's sound effects",
        SET_SOUND_EFFECTS_DESCRIPTION,
        ToolEffect::ChangesProject,
        set_sound_effects,
    )]
}

const SET_SOUND_EFFECTS_DESCRIPTION: &str = "\
Adds, changes, turns off or removes the sound effects of a video or sound clip, in one undo step: \
an equaliser (three bands plus a low cut and a high cut), an echo, a reverb and a pitch shift \
(in semitones, keeping the clip's length). A clip has at most one of each; they always apply in \
the order pitch shift, equaliser, echo, reverb, and the preview, the export and Android play \
them the same.

voice_preset replaces all the clip's sound effects with a ready-made voice: \"deeper\", \
\"higher\", \"robot\", \"telephone\" or \"radio\" (applied first, so the other settings given \
adjust it). For each effect object, the fields given change and the others stay as they are (or \
take their defaults when the effect is new); \"enabled\": false turns an effect off without \
losing its settings, true turns it back on. remove deletes effects: \"equalizer\", \"echo\", \
\"reverb\", \"pitch_shift\" or \"all\". get_clip shows the effects. To play a clip faster with \
its pitch going up like a tape, use set_clip_speed's keeps_pitch instead.

Example: {\"clip_id\": 4, \"voice_preset\": \"telephone\"}, {\"clip_id\": 4, \"equalizer\": \
{\"low_gain_db\": -6, \"high_gain_db\": 3}}, {\"clip_id\": 4, \"echo\": {\"delay_seconds\": \
0.3}, \"reverb\": {\"mix\": 0.2}} or {\"clip_id\": 4, \"pitch_shift\": {\"enabled\": false}}";

/// Parameters of `set_sound_effects`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetSoundEffectsParameters {
    /// The video or sound clip, from get_timeline. Example: 4.
    clip_id: u64,
    /// Replaces every sound effect of the clip with a voice: "deeper", "higher", "robot",
    /// "telephone" or "radio".
    voice_preset: Option<String>,
    /// The equaliser to add or change.
    equalizer: Option<EqualizerParameters>,
    /// The echo to add or change.
    echo: Option<EchoParameters>,
    /// The reverb to add or change.
    reverb: Option<ReverbParameters>,
    /// The pitch shift to add or change.
    pitch_shift: Option<PitchShiftParameters>,
    /// Effects to delete: "equalizer", "echo", "reverb", "pitch_shift", or "all".
    remove: Option<Vec<String>>,
}

/// An equaliser. Bands are in decibels, from −24 (cut) to 24 (boost), 0 changes nothing;
/// frequencies in hertz, from 20 to 20000.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EqualizerParameters {
    /// false turns the equaliser off (kept), true on.
    enabled: Option<bool>,
    /// Removes everything below this frequency (24 dB per octave); 0 for no low cut.
    low_cut_hz: Option<f32>,
    /// The low shelf's boost or cut, in dB. Default 0.
    low_gain_db: Option<f32>,
    /// Where the low shelf ends. Default 250.
    low_frequency_hz: Option<f32>,
    /// The middle bell's boost or cut, in dB. Default 0.
    mid_gain_db: Option<f32>,
    /// The middle bell's centre. Default 1000.
    mid_frequency_hz: Option<f32>,
    /// The high shelf's boost or cut, in dB. Default 0.
    high_gain_db: Option<f32>,
    /// Where the high shelf starts. Default 4000.
    high_frequency_hz: Option<f32>,
    /// Removes everything above this frequency (24 dB per octave); 0 for no high cut.
    high_cut_hz: Option<f32>,
}

/// An echo.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EchoParameters {
    /// false turns the echo off (kept), true on.
    enabled: Option<bool>,
    /// Time between the sound and each repeat, from 0.001 to 2 seconds. Default 0.25.
    delay_seconds: Option<f32>,
    /// Each repeat's level relative to the one before, from 0 (a single repeat) to 0.9 (a long
    /// tail). Default 0.35.
    feedback: Option<f32>,
    /// The first repeat's level relative to the sound, from 0 to 1. Default 0.5.
    volume: Option<f32>,
}

/// A reverb (the sound of a room).
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReverbParameters {
    /// false turns the reverb off (kept), true on.
    enabled: Option<bool>,
    /// From 0 (a small room) to 1 (a hall). Default 0.5.
    room_size: Option<f32>,
    /// How quickly the high frequencies die away, from 0 (bright) to 1 (dull). Default 0.5.
    damping: Option<f32>,
    /// How much of the room is heard, from 0 (none) to 1 (only the room). Default 0.3.
    mix: Option<f32>,
}

/// A pitch shift, keeping the clip's length.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PitchShiftParameters {
    /// false turns the pitch shift off (kept), true on.
    enabled: Option<bool>,
    /// From −12 (an octave lower) to 12 (an octave higher). Needed for a new pitch shift.
    semitones: Option<f32>,
}

/// The names `remove` accepts for each kind of sound effect.
const EFFECT_NAMES: [&str; 4] = ["equalizer", "echo", "reverb", "pitch_shift"];

/// The name of a sound effect for Claude, or `None` for a picture effect.
pub(crate) fn sound_effect_name(kind: &EffectKind) -> Option<&'static str> {
    match kind {
        EffectKind::Equalizer(_) => Some("equalizer"),
        EffectKind::Echo(_) => Some("echo"),
        EffectKind::Reverb(_) => Some("reverb"),
        EffectKind::PitchShift(_) => Some("pitch_shift"),
        EffectKind::ColorAdjustment(_)
        | EffectKind::ColorLut(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::Stabilization(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_) => None,
    }
}

/// The settings of a sound effect for Claude, with the names
/// `set_sound_effects` takes; `None` for a picture effect.
pub(crate) fn sound_effect_settings(kind: &EffectKind) -> Option<serde_json::Value> {
    let rounded = |value: f32| (f64::from(value) * 1_000.0).round() / 1_000.0;
    Some(match kind {
        EffectKind::Equalizer(equalizer) => serde_json::json!({
            "low_cut_hz": equalizer.low_cut_in_hertz.map(rounded),
            "low_gain_db": rounded(equalizer.low_gain_in_decibels),
            "low_frequency_hz": rounded(equalizer.low_frequency_in_hertz),
            "mid_gain_db": rounded(equalizer.mid_gain_in_decibels),
            "mid_frequency_hz": rounded(equalizer.mid_frequency_in_hertz),
            "high_gain_db": rounded(equalizer.high_gain_in_decibels),
            "high_frequency_hz": rounded(equalizer.high_frequency_in_hertz),
            "high_cut_hz": equalizer.high_cut_in_hertz.map(rounded),
        }),
        EffectKind::Echo(echo) => serde_json::json!({
            "delay_seconds": rounded(echo.delay_in_seconds),
            "feedback": rounded(echo.feedback_fraction),
            "volume": rounded(echo.volume_fraction),
        }),
        EffectKind::Reverb(reverb) => serde_json::json!({
            "room_size": rounded(reverb.room_size_fraction),
            "damping": rounded(reverb.damping_fraction),
            "mix": rounded(reverb.mix_fraction),
        }),
        EffectKind::PitchShift(pitch_shift) => serde_json::json!({
            "semitones": rounded(pitch_shift.semitones),
        }),
        EffectKind::ColorAdjustment(_)
        | EffectKind::ColorLut(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::Stabilization(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_) => return None,
    })
}

/// What `set_sound_effects` leaves on the clip.
#[derive(Debug, Serialize)]
struct SoundEffectsView {
    clip_id: u64,
    /// The clip's sound effects, in the order they apply.
    sound_effects: Vec<EffectView>,
}

fn set_sound_effects(
    toolbox: &mut ToolCall<'_>,
    parameters: SetSoundEffectsParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let preset = parameters
        .voice_preset
        .as_deref()
        .map(|name| {
            VoicePreset::named(name).ok_or_else(|| {
                let names: Vec<&str> = VoicePreset::ALL
                    .iter()
                    .map(|preset| preset.name())
                    .collect();
                ToolError::new(format!(
                    "unknown voice_preset \"{name}\": choose {}",
                    names.join(", ")
                ))
            })
        })
        .transpose()?;
    let removed = removed_kinds(parameters.remove.as_deref())?;
    let changes = requested_changes(&parameters);
    if preset.is_none() && removed.is_empty() && changes.is_empty() {
        return Err(ToolError::new(
            "nothing to change: give voice_preset, equalizer, echo, reverb, pitch_shift or remove",
        ));
    }
    toolbox.require_project()?.require_clip(clip_id)?;
    toolbox.change_project(
        &format!("Change the sound effects of clip {clip_id}"),
        |transaction| {
            if let Some(preset) = preset {
                transaction.execute(SetSoundEffects::new(clip_id, preset.sound_effects()))?;
            }
            for name in &removed {
                if let Some(effect) = sound_effect_named(transaction.project(), clip_id, name)? {
                    transaction.execute(RemoveEffect::new(clip_id, effect.id))?;
                }
            }
            for change in &changes {
                apply_change(transaction, clip_id, change)?;
            }
            Ok(())
        },
    )?;
    let project = toolbox.require_project()?;
    let (_, clip) = project.require_clip(clip_id)?;
    let view = SoundEffectsView {
        clip_id: clip_id.raw(),
        sound_effects: sound_effects_in_order(clip)
            .into_iter()
            .map(|effect| EffectView::of(project, clip, effect))
            .collect(),
    };
    let summary: Vec<String> = sound_effects_in_order(clip)
        .into_iter()
        .filter_map(|effect| {
            let name = sound_effect_name(&effect.kind)?;
            Some(if effect.is_enabled {
                name.to_string()
            } else {
                format!("{name} (off)")
            })
        })
        .collect();
    let message = if summary.is_empty() {
        format!("Clip {clip_id} has no sound effect now. undo would change it back.")
    } else {
        format!(
            "Clip {clip_id}'s sound effects now: {}. undo would change them back.",
            summary.join(", ")
        )
    };
    Ok(ToolOutput::message_with_details(message, &view))
}

/// The kinds `remove` names, checked.
fn removed_kinds(remove: Option<&[String]>) -> Result<Vec<&'static str>, ToolError> {
    let mut kinds = Vec::new();
    for name in remove.unwrap_or_default() {
        if name == "all" {
            return Ok(EFFECT_NAMES.to_vec());
        }
        let kind = EFFECT_NAMES
            .iter()
            .find(|known| **known == name)
            .ok_or_else(|| {
                ToolError::new(format!(
                    "remove: unknown effect \"{name}\": name {} or all",
                    EFFECT_NAMES.join(", ")
                ))
            })?;
        if !kinds.contains(kind) {
            kinds.push(*kind);
        }
    }
    Ok(kinds)
}

/// One effect object of the request.
enum RequestedChange<'parameters> {
    Equalizer(&'parameters EqualizerParameters),
    Echo(&'parameters EchoParameters),
    Reverb(&'parameters ReverbParameters),
    PitchShift(&'parameters PitchShiftParameters),
}

fn requested_changes(parameters: &SetSoundEffectsParameters) -> Vec<RequestedChange<'_>> {
    let mut changes = Vec::new();
    if let Some(equalizer) = &parameters.equalizer {
        changes.push(RequestedChange::Equalizer(equalizer));
    }
    if let Some(echo) = &parameters.echo {
        changes.push(RequestedChange::Echo(echo));
    }
    if let Some(reverb) = &parameters.reverb {
        changes.push(RequestedChange::Reverb(reverb));
    }
    if let Some(pitch_shift) = &parameters.pitch_shift {
        changes.push(RequestedChange::PitchShift(pitch_shift));
    }
    changes
}

impl RequestedChange<'_> {
    fn name(&self) -> &'static str {
        match self {
            Self::Equalizer(_) => "equalizer",
            Self::Echo(_) => "echo",
            Self::Reverb(_) => "reverb",
            Self::PitchShift(_) => "pitch_shift",
        }
    }

    fn enabled(&self) -> Option<bool> {
        match self {
            Self::Equalizer(parameters) => parameters.enabled,
            Self::Echo(parameters) => parameters.enabled,
            Self::Reverb(parameters) => parameters.enabled,
            Self::PitchShift(parameters) => parameters.enabled,
        }
    }

    /// Whether the object changes settings (not only `enabled`).
    fn changes_settings(&self) -> bool {
        match self {
            Self::Equalizer(parameters) => {
                parameters.low_cut_hz.is_some()
                    || parameters.low_gain_db.is_some()
                    || parameters.low_frequency_hz.is_some()
                    || parameters.mid_gain_db.is_some()
                    || parameters.mid_frequency_hz.is_some()
                    || parameters.high_gain_db.is_some()
                    || parameters.high_frequency_hz.is_some()
                    || parameters.high_cut_hz.is_some()
            }
            Self::Echo(parameters) => {
                parameters.delay_seconds.is_some()
                    || parameters.feedback.is_some()
                    || parameters.volume.is_some()
            }
            Self::Reverb(parameters) => {
                parameters.room_size.is_some()
                    || parameters.damping.is_some()
                    || parameters.mix.is_some()
            }
            Self::PitchShift(parameters) => parameters.semitones.is_some(),
        }
    }

    /// The effect's settings after the change, from `current` (`None` for a
    /// new effect).
    fn settings_from(&self, current: Option<&EffectKind>) -> Result<EffectKind, ToolError> {
        let cut = |hertz: f32| (hertz > 0.0).then_some(hertz);
        Ok(match self {
            Self::Equalizer(parameters) => {
                let mut equalizer = match current {
                    Some(EffectKind::Equalizer(equalizer)) => *equalizer,
                    _ => Equalizer::FLAT,
                };
                if let Some(hertz) = parameters.low_cut_hz {
                    equalizer.low_cut_in_hertz = cut(hertz);
                }
                if let Some(hertz) = parameters.high_cut_hz {
                    equalizer.high_cut_in_hertz = cut(hertz);
                }
                let bands = [
                    (parameters.low_gain_db, &mut equalizer.low_gain_in_decibels),
                    (
                        parameters.low_frequency_hz,
                        &mut equalizer.low_frequency_in_hertz,
                    ),
                    (parameters.mid_gain_db, &mut equalizer.mid_gain_in_decibels),
                    (
                        parameters.mid_frequency_hz,
                        &mut equalizer.mid_frequency_in_hertz,
                    ),
                    (
                        parameters.high_gain_db,
                        &mut equalizer.high_gain_in_decibels,
                    ),
                    (
                        parameters.high_frequency_hz,
                        &mut equalizer.high_frequency_in_hertz,
                    ),
                ];
                for (given, setting) in bands {
                    if let Some(value) = given {
                        *setting = value;
                    }
                }
                EffectKind::Equalizer(equalizer)
            }
            Self::Echo(parameters) => {
                let mut echo = match current {
                    Some(EffectKind::Echo(echo)) => *echo,
                    _ => Echo::DEFAULT,
                };
                echo.delay_in_seconds = parameters.delay_seconds.unwrap_or(echo.delay_in_seconds);
                echo.feedback_fraction = parameters.feedback.unwrap_or(echo.feedback_fraction);
                echo.volume_fraction = parameters.volume.unwrap_or(echo.volume_fraction);
                EffectKind::Echo(echo)
            }
            Self::Reverb(parameters) => {
                let mut reverb = match current {
                    Some(EffectKind::Reverb(reverb)) => *reverb,
                    _ => Reverb::DEFAULT,
                };
                reverb.room_size_fraction =
                    parameters.room_size.unwrap_or(reverb.room_size_fraction);
                reverb.damping_fraction = parameters.damping.unwrap_or(reverb.damping_fraction);
                reverb.mix_fraction = parameters.mix.unwrap_or(reverb.mix_fraction);
                EffectKind::Reverb(reverb)
            }
            Self::PitchShift(parameters) => {
                let current_semitones = match current {
                    Some(EffectKind::PitchShift(pitch_shift)) => Some(pitch_shift.semitones),
                    _ => None,
                };
                let semitones = parameters.semitones.or(current_semitones).ok_or_else(|| {
                    ToolError::new(
                        "pitch_shift: give semitones (from -12 to 12) for a new pitch shift",
                    )
                })?;
                EffectKind::PitchShift(PitchShift { semitones })
            }
        })
    }
}

/// Adds or changes one effect inside the tool's transaction.
fn apply_change(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    change: &RequestedChange<'_>,
) -> Result<(), ToolError> {
    let existing = sound_effect_named(transaction.project(), clip_id, change.name())?.cloned();
    let effect_id = match &existing {
        Some(effect) => {
            if change.changes_settings() {
                let settings = change.settings_from(Some(&effect.kind))?;
                if settings != effect.kind {
                    transaction.execute(ReplaceEffect::new(clip_id, effect.id, settings))?;
                }
            }
            effect.id
        }
        None => {
            let settings = change.settings_from(None)?;
            let created = transaction.execute(AddEffect::new(clip_id, settings))?;
            created
                .first_effect_id()
                .ok_or_else(|| missing_created_object("effect"))?
        }
    };
    let is_enabled_now = existing.as_ref().is_none_or(|effect| effect.is_enabled);
    if let Some(enabled) = change.enabled()
        && enabled != is_enabled_now
    {
        transaction.execute(SetEffectEnabled::new(clip_id, effect_id, enabled))?;
    }
    Ok(())
}

/// The clip's sound effect of the kind `name`, if it has one.
fn sound_effect_named<'project>(
    project: &'project Project,
    clip_id: ClipId,
    name: &str,
) -> Result<Option<&'project Effect>, ToolError> {
    let (_, clip) = project.require_clip(clip_id)?;
    Ok(clip
        .effects
        .iter()
        .find(|effect| sound_effect_name(&effect.kind) == Some(name)))
}

/// The clip's sound effects, in the order they apply.
fn sound_effects_in_order(clip: &Clip) -> Vec<&Effect> {
    let mut effects: Vec<&Effect> = clip
        .effects
        .iter()
        .filter(|effect| effect.kind.is_sound_effect())
        .collect();
    effects.sort_by_key(|effect| {
        sound_effect_name(&effect.kind)
            .and_then(|name| {
                ["pitch_shift", "equalizer", "echo", "reverb"]
                    .iter()
                    .position(|known| *known == name)
            })
            .unwrap_or(usize::MAX)
    });
    effects
}

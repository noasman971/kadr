//! The settings of a stabilisation (docs/ux.md, "Steadying a shaky clip"): how
//! strongly the camera's motion is smoothed, turning it off and on, and
//! removing it.
//!
//! The camera path is never touched here: only the analysis
//! (`stabilization_job.rs`) writes it. A new smoothing also gives a new
//! enlargement, computed from the stored path (`stabilization_with_smoothing`),
//! so it is instant.
//!
//! A change names only the settings it changes ([`StabilizationChanges`]): the
//! others are read from the project as it is when the change is applied (the
//! same rule as `clip_settings.rs`).

use kadr_core::commands::{RemoveEffect, ReplaceEffect, SetEffectEnabled};
use kadr_core::effect::{EffectKind, Stabilization};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::validation::ValidationError;
use kadr_engine::stabilization_with_smoothing;
use serde::Deserialize;

use super::EditOutcome;

/// The settings of a stabilisation that change; those left out keep their value.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StabilizationChanges {
    /// How strongly the camera's motion is smoothed, in seconds (0.1 to 10).
    pub smoothing_in_seconds: Option<f32>,
}

/// The stabilisation `effect_id` of clip `clip_id`.
///
/// # Errors
///
/// When the clip or the effect does not exist, or the effect is not a
/// stabilisation.
pub fn stabilization_of_clip(
    project: &Project,
    clip_id: ClipId,
    effect_id: EffectId,
) -> Result<&Stabilization, EditError> {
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
    match &effect.kind {
        EffectKind::Stabilization(stabilization) => Ok(stabilization),
        EffectKind::ColorAdjustment(_)
        | EffectKind::ColorLut(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => Err(invalid_stabilization(
            clip_id,
            effect_id,
            "it is not a stabilisation".to_string(),
        )),
    }
}

fn invalid_stabilization(clip_id: ClipId, effect_id: EffectId, reason: String) -> EditError {
    EditError::WouldMakeProjectInvalid(ValidationError::InvalidEffect {
        clip_id,
        effect_id,
        reason,
    })
}

/// Changes some of a stabilisation's settings (one undo step); the others are
/// read from the project now, not from what the interface last showed.
///
/// # Errors
///
/// When the stabilisation does not exist or a value is out of range.
pub fn set_stabilization_settings(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
    changes: &StabilizationChanges,
) -> Result<EditOutcome, EditError> {
    let stabilization = stabilization_of_clip(session.project(), clip_id, effect_id)?;
    let Some(smoothing_in_seconds) = changes.smoothing_in_seconds else {
        return Ok(EditOutcome::default());
    };
    let range =
        Stabilization::MINIMUM_SMOOTHING_IN_SECONDS..=Stabilization::MAXIMUM_SMOOTHING_IN_SECONDS;
    if !range.contains(&smoothing_in_seconds) {
        return Err(invalid_stabilization(
            clip_id,
            effect_id,
            format!(
                "the smoothing must be between {} and {} seconds, not {smoothing_in_seconds}",
                range.start(),
                range.end()
            ),
        ));
    }
    let changed = stabilization_with_smoothing(stabilization, smoothing_in_seconds);
    session.transaction("changeStabilization", |transaction| {
        transaction.execute(ReplaceEffect::new(
            clip_id,
            effect_id,
            EffectKind::Stabilization(changed),
        ))?;
        Ok(EditOutcome::default())
    })
}

/// Turns a stabilisation off (kept, not drawn) or back on.
///
/// # Errors
///
/// When the stabilisation does not exist.
pub fn set_stabilization_enabled(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
    is_enabled: bool,
) -> Result<EditOutcome, EditError> {
    stabilization_of_clip(session.project(), clip_id, effect_id)?;
    let label = if is_enabled {
        "showStabilization"
    } else {
        "hideStabilization"
    };
    session.transaction(label, |transaction| {
        transaction.execute(SetEffectEnabled::new(clip_id, effect_id, is_enabled))?;
        Ok(EditOutcome::default())
    })
}

/// Removes a stabilisation (undoable).
///
/// # Errors
///
/// When the stabilisation does not exist.
pub fn remove_stabilization(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
) -> Result<EditOutcome, EditError> {
    stabilization_of_clip(session.project(), clip_id, effect_id)?;
    session.transaction("removeStabilization", |transaction| {
        transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
        Ok(EditOutcome::default())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misspelt_settings_are_refused() {
        let misspelt =
            serde_json::from_value::<StabilizationChanges>(serde_json::json!({ "smoothing": 1 }));
        assert!(misspelt.is_err());
        let fine: StabilizationChanges =
            serde_json::from_value(serde_json::json!({ "smoothingInSeconds": 1.5 })).unwrap();
        assert_eq!(fine.smoothing_in_seconds, Some(1.5));
    }
}

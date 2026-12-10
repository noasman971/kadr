//! The inspector's compositing changes to one clip (phase 8o): its blend mode,
//! its background fill and its chroma key (docs/ux.md, "Adjust a clip"). Each
//! function is one undo step.
//!
//! Like the other inspector changes, a request names only the settings it
//! changes ([`BackgroundFillChanges`], [`ChromaKeyChanges`]); the others are
//! read from the project as it is when the change is applied.

use kadr_core::color::Color;
use kadr_core::commands::{
    AddEffect, RemoveEffect, ReplaceEffect, SetClipBackgroundFill, SetClipBlendMode,
};
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::effect::{ChromaKey, EffectKind};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use serde::{Deserialize, Serialize};

use super::EditOutcome;
use super::clip_settings::find_clip;

/// A blend mode, as the front end names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BlendModeChoice {
    /// Covers what is below.
    Normal,
    /// Darkens: white changes nothing.
    Multiply,
    /// Lightens: black changes nothing.
    Screen,
    /// More contrast.
    Overlay,
    /// Adds light.
    Add,
    /// The darker of the two.
    Darken,
    /// The lighter of the two.
    Lighten,
    /// A gentle overlay.
    SoftLight,
    /// The difference between the two.
    Difference,
}

impl From<BlendModeChoice> for BlendMode {
    fn from(choice: BlendModeChoice) -> Self {
        match choice {
            BlendModeChoice::Normal => BlendMode::Normal,
            BlendModeChoice::Multiply => BlendMode::Multiply,
            BlendModeChoice::Screen => BlendMode::Screen,
            BlendModeChoice::Overlay => BlendMode::Overlay,
            BlendModeChoice::Add => BlendMode::Add,
            BlendModeChoice::Darken => BlendMode::Darken,
            BlendModeChoice::Lighten => BlendMode::Lighten,
            BlendModeChoice::SoftLight => BlendMode::SoftLight,
            BlendModeChoice::Difference => BlendMode::Difference,
        }
    }
}

impl From<BlendMode> for BlendModeChoice {
    fn from(mode: BlendMode) -> Self {
        match mode {
            BlendMode::Normal => BlendModeChoice::Normal,
            BlendMode::Multiply => BlendModeChoice::Multiply,
            BlendMode::Screen => BlendModeChoice::Screen,
            BlendMode::Overlay => BlendModeChoice::Overlay,
            BlendMode::Add => BlendModeChoice::Add,
            BlendMode::Darken => BlendModeChoice::Darken,
            BlendMode::Lighten => BlendModeChoice::Lighten,
            BlendMode::SoftLight => BlendModeChoice::SoftLight,
            BlendMode::Difference => BlendModeChoice::Difference,
        }
    }
}

/// What fills the canvas behind a clip, as the front end names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundFillKindChoice {
    /// No fill.
    None,
    /// The clip, enlarged and blurred.
    BlurredCopy,
    /// A plain colour.
    Color,
}

/// The background fill settings to change. A setting left out keeps its
/// current value (a new blurred copy gets the default strength, a new colour
/// black).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackgroundFillChanges {
    /// The kind of fill.
    pub kind: Option<BackgroundFillKindChoice>,
    /// From 0 (sharp) to 1, for a blurred copy.
    pub blur_strength: Option<f32>,
    /// `#RRGGBB`, for a colour; an unreadable colour keeps the current one.
    pub color: Option<String>,
}

impl BackgroundFillChanges {
    /// The fill once these changes are made to `current`.
    fn applied_to(&self, current: Option<BackgroundFill>) -> Option<BackgroundFill> {
        let current_kind = match current {
            None => BackgroundFillKindChoice::None,
            Some(BackgroundFill::BlurredCopy { .. }) => BackgroundFillKindChoice::BlurredCopy,
            Some(BackgroundFill::Color { .. }) => BackgroundFillKindChoice::Color,
        };
        match self.kind.unwrap_or(current_kind) {
            BackgroundFillKindChoice::None => None,
            BackgroundFillKindChoice::BlurredCopy => {
                let current_strength = match current {
                    Some(BackgroundFill::BlurredCopy { blur_strength }) => blur_strength,
                    _ => BackgroundFill::DEFAULT_BLUR_STRENGTH,
                };
                Some(BackgroundFill::BlurredCopy {
                    blur_strength: self.blur_strength.unwrap_or(current_strength),
                })
            }
            BackgroundFillKindChoice::Color => {
                let current_color = match current {
                    Some(BackgroundFill::Color { color }) => color,
                    _ => Color::BLACK,
                };
                let color = self
                    .color
                    .as_deref()
                    .and_then(|hex| Color::from_hex(hex).ok())
                    .unwrap_or(current_color);
                Some(BackgroundFill::Color { color })
            }
        }
    }
}

/// The chroma key settings to change. A setting left out keeps its current
/// value (a new key gets the defaults of [`ChromaKey::for_color`]).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChromaKeyChanges {
    /// `#RRGGBB`: the colour made transparent. Needed to add a key; an
    /// unreadable colour keeps the current one.
    pub key_color: Option<String>,
    /// 0 to 1.
    pub similarity: Option<f32>,
    /// 0 to 1.
    pub softness: Option<f32>,
    /// 0 to 1.
    pub spill_suppression: Option<f32>,
}

impl ChromaKeyChanges {
    /// The key once these changes are made to `current`, or `None` when there
    /// is no key and no colour to add one with.
    fn applied_to(&self, current: Option<ChromaKey>) -> Option<ChromaKey> {
        let requested_color = self
            .key_color
            .as_deref()
            .and_then(|hex| Color::from_hex(hex).ok());
        let base = match (current, requested_color) {
            (Some(current), Some(key_color)) => ChromaKey {
                key_color,
                ..current
            },
            (Some(current), None) => current,
            (None, Some(key_color)) => ChromaKey::for_color(key_color),
            (None, None) => return None,
        };
        Some(ChromaKey {
            similarity: self.similarity.unwrap_or(base.similarity),
            softness: self.softness.unwrap_or(base.softness),
            spill_suppression: self.spill_suppression.unwrap_or(base.spill_suppression),
            ..base
        })
    }
}

/// Sets how the clip's colours combine with what is below.
///
/// # Errors
///
/// When the clip does not exist or shows no picture.
pub fn set_clip_blend_mode(
    session: &mut EditSession,
    clip_id: ClipId,
    blend_mode: BlendModeChoice,
) -> Result<EditOutcome, EditError> {
    session.transaction("changeBlendMode", |transaction| {
        transaction.execute(SetClipBlendMode::new(clip_id, blend_mode.into()))?;
        Ok(EditOutcome::default())
    })
}

/// Changes what fills the canvas behind the clip: the settings given change,
/// the others stay as they are.
///
/// # Errors
///
/// When the clip does not exist, or is not a video or image clip.
pub fn set_clip_background_fill(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: &BackgroundFillChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("changeBackgroundFill", |transaction| {
        let (_, clip) = find_clip(transaction.project(), clip_id)?;
        let fill = changes.applied_to(clip.background_fill);
        transaction.execute(SetClipBackgroundFill::new(clip_id, fill))?;
        Ok(EditOutcome::default())
    })
}

/// Changes the clip's chroma key, adding it when a colour is given and it has
/// none: the settings given change, the others stay as they are. Without a
/// key and without a colour, nothing changes.
///
/// # Errors
///
/// When the clip does not exist, or the change is refused (a setting outside
/// 0–1, a clip without pictures).
pub fn set_clip_chroma_key(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: &ChromaKeyChanges,
) -> Result<EditOutcome, EditError> {
    let label = if changes.key_color.is_some() {
        "pickKeyColor"
    } else {
        "changeChromaKey"
    };
    session.transaction(label, |transaction| {
        let existing = chroma_key_of(transaction.project(), clip_id)?;
        let Some(chroma_key) = changes.applied_to(existing.map(|(_, chroma_key)| chroma_key))
        else {
            return Ok(EditOutcome::default());
        };
        let kind = EffectKind::ChromaKey(chroma_key);
        match existing {
            Some((effect_id, _)) => {
                transaction.execute(ReplaceEffect::new(clip_id, effect_id, kind))?
            }
            None => transaction.execute(AddEffect::new(clip_id, kind))?,
        };
        Ok(EditOutcome::default())
    })
}

/// Removes the clip's chroma key.
///
/// # Errors
///
/// When the clip does not exist.
pub fn remove_clip_chroma_key(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    let existing = chroma_key_of(session.project(), clip_id)?;
    session.transaction("removeChromaKey", |transaction| {
        if let Some((effect_id, _)) = existing {
            transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
        }
        Ok(EditOutcome::default())
    })
}

/// The clip's chroma key effect and its settings, if it has one.
pub(super) fn chroma_key_of(
    project: &Project,
    clip_id: ClipId,
) -> Result<Option<(EffectId, ChromaKey)>, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    Ok(clip.effects.iter().find_map(|effect| match effect.kind {
        EffectKind::ChromaKey(chroma_key) => Some((effect.id, chroma_key)),
        _ => None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fill_change_keeps_what_it_does_not_name() {
        let blurred = Some(BackgroundFill::BlurredCopy { blur_strength: 0.8 });
        let stronger = BackgroundFillChanges {
            blur_strength: Some(0.9),
            ..BackgroundFillChanges::default()
        };
        assert_eq!(
            stronger.applied_to(blurred),
            Some(BackgroundFill::BlurredCopy { blur_strength: 0.9 })
        );
        // A strength alone adds no fill.
        assert_eq!(stronger.applied_to(None), None);
        let to_color = BackgroundFillChanges {
            kind: Some(BackgroundFillKindChoice::Color),
            ..BackgroundFillChanges::default()
        };
        assert_eq!(
            to_color.applied_to(blurred),
            Some(BackgroundFill::Color {
                color: Color::BLACK
            })
        );
        let removed = BackgroundFillChanges {
            kind: Some(BackgroundFillKindChoice::None),
            ..BackgroundFillChanges::default()
        };
        assert_eq!(removed.applied_to(blurred), None);
    }

    #[test]
    fn a_key_needs_a_colour_to_start() {
        let softer = ChromaKeyChanges {
            softness: Some(0.3),
            ..ChromaKeyChanges::default()
        };
        assert_eq!(softer.applied_to(None), None);
        let green = ChromaKeyChanges {
            key_color: Some("#00B140".to_string()),
            ..ChromaKeyChanges::default()
        };
        let added = green.applied_to(None).unwrap();
        assert_eq!(added, ChromaKey::for_color(Color::from_rgb(0, 177, 64)));
        assert_eq!(softer.applied_to(Some(added)).unwrap().softness, 0.3);
    }
}

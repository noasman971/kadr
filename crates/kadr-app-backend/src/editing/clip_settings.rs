//! The inspector's changes to one clip: picture, sound, speed, colour, colour LUT
//! and text (docs/ux.md, "Adjust a clip"). Each function is one undo step.
//!
//! A change names only the settings it changes ([`CropChanges`], [`ColorChanges`],
//! [`LutChanges`], [`TextChanges`]); the others are read from the project as it is
//! when the change is applied. The interface's copy of the project can be behind (an earlier change
//! not answered yet, or a change made by Claude): a request carrying every setting
//! from that copy would put old values back.

use kadr_core::clip::{
    AnimatableProperty, ClipContent, CropInsets, PlaybackSpeed, TextAlignment, TextContent,
    TextStyle,
};
use kadr_core::color::Color;
use kadr_core::commands::{
    AddEffect, RemoveEffect, ReplaceEffect, SetClipCrop, SetClipFlip, SetClipPropertyValue,
    SetClipSpeed, SetClipText, SetKeyframe,
};
use kadr_core::text_style::{LetterCase, TextStyleChanges};
use std::path::PathBuf;

use kadr_core::effect::{ColorAdjustment, ColorLut, EffectKind, Sharpen, Vignette};
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use serde::Deserialize;

use super::title_style_settings::{
    BackgroundChange, GlowChange, LetterCaseChoice, OutlineChange, ShadowChange,
};
use super::{EditOutcome, keyframes, later_clips};

/// A value of a clip the inspector changes with a number field or a slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipValue {
    /// Sound level multiplier (0–4).
    Volume,
    /// 0 invisible to 1 opaque.
    Opacity,
    /// Pixels from the canvas centre.
    PositionX,
    /// Pixels from the canvas centre.
    PositionY,
    /// Size multiplier.
    Scale,
    /// Degrees, clockwise.
    Rotation,
}

impl ClipValue {
    /// The clip property this value is.
    pub(super) fn property(self) -> AnimatableProperty {
        match self {
            Self::Volume => AnimatableProperty::Volume,
            Self::Opacity => AnimatableProperty::Opacity,
            Self::PositionX => AnimatableProperty::PositionX,
            Self::PositionY => AnimatableProperty::PositionY,
            Self::Scale => AnimatableProperty::Scale,
            Self::Rotation => AnimatableProperty::Rotation,
        }
    }

    /// The undo label (a key the front end translates).
    fn undo_label(self) -> &'static str {
        match self {
            Self::Volume => "changeVolume",
            Self::Opacity => "changeOpacity",
            Self::PositionX | Self::PositionY => "changePosition",
            Self::Scale => "changeScale",
            Self::Rotation => "changeRotation",
        }
    }
}

/// The crop sides to change, as fractions of each side (0 to under 1). A side left
/// out keeps its current value.
///
/// Unknown names are refused, so a misspelt side is reported instead of changing
/// nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CropChanges {
    /// Fraction removed on the left.
    pub left: Option<f32>,
    /// Fraction removed at the top.
    pub top: Option<f32>,
    /// Fraction removed on the right.
    pub right: Option<f32>,
    /// Fraction removed at the bottom.
    pub bottom: Option<f32>,
}

impl CropChanges {
    fn applied_to(self, crop: CropInsets) -> CropInsets {
        CropInsets {
            left_fraction: self.left.unwrap_or(crop.left_fraction),
            top_fraction: self.top.unwrap_or(crop.top_fraction),
            right_fraction: self.right.unwrap_or(crop.right_fraction),
            bottom_fraction: self.bottom.unwrap_or(crop.bottom_fraction),
        }
    }
}

/// The colour settings to change. A setting left out keeps its current value, or
/// its neutral one when the clip has no colour adjustment yet.
///
/// Sharpening and the vignette are effects of their own (decision record
/// 0108): an amount of 0 removes them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColorChanges {
    /// Photographic stops.
    pub exposure: Option<f32>,
    /// Multiplier, 1 unchanged.
    pub contrast: Option<f32>,
    /// Multiplier, 1 unchanged.
    pub saturation: Option<f32>,
    /// −1 (cooler) to 1 (warmer).
    pub temperature: Option<f32>,
    /// −1 (greener) to 1 (more magenta).
    pub tint: Option<f32>,
    /// −180 to 180 degrees around the colour wheel.
    pub hue: Option<f32>,
    /// −1 (darker) to 1 (brighter) light tones.
    pub highlights: Option<f32>,
    /// −1 (darker) to 1 (brighter) dark tones.
    pub shadows: Option<f32>,
    /// 0 (none) to 1.
    pub sharpen: Option<f32>,
    /// 0 (none) to 1: how dark the corners get.
    pub vignette: Option<f32>,
    /// 0 (a sharp ring) to 1 (gradual).
    pub vignette_softness: Option<f32>,
}

impl ColorChanges {
    /// Whether the change touches the colour adjustment (not only sharpening
    /// or the vignette).
    fn changes_adjustment(self) -> bool {
        [
            self.exposure,
            self.contrast,
            self.saturation,
            self.temperature,
            self.tint,
            self.hue,
            self.highlights,
            self.shadows,
        ]
        .iter()
        .any(Option::is_some)
    }

    fn applied_to(self, adjustment: ColorAdjustment) -> ColorAdjustment {
        ColorAdjustment {
            exposure_in_stops: self.exposure.unwrap_or(adjustment.exposure_in_stops),
            contrast_multiplier: self.contrast.unwrap_or(adjustment.contrast_multiplier),
            saturation_multiplier: self.saturation.unwrap_or(adjustment.saturation_multiplier),
            temperature_shift: self.temperature.unwrap_or(adjustment.temperature_shift),
            tint_shift: self.tint.unwrap_or(adjustment.tint_shift),
            hue_shift_in_degrees: self.hue.unwrap_or(adjustment.hue_shift_in_degrees),
            highlights_shift: self.highlights.unwrap_or(adjustment.highlights_shift),
            shadows_shift: self.shadows.unwrap_or(adjustment.shadows_shift),
        }
    }

    /// The vignette once this change is made to `current`: `None` when its
    /// amount is (or stays) 0.
    fn vignette_applied_to(self, current: Option<Vignette>) -> Option<Vignette> {
        let amount = self
            .vignette
            .unwrap_or_else(|| current.map_or(0.0, |vignette| vignette.amount));
        let softness = self.vignette_softness.unwrap_or_else(|| {
            current.map_or(Vignette::DEFAULT_SOFTNESS, |vignette| vignette.softness)
        });
        (amount != 0.0).then_some(Vignette { amount, softness })
    }
}

/// The colour LUT settings to change. A setting left out keeps its current value.
///
/// The file never comes from the front end: `choose_clip_lut_file` reads it first,
/// then fills `file_path`. A request naming `filePath` is refused like any unknown
/// name.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LutChanges {
    /// The `.cube` file, already read by the back end.
    #[serde(skip_deserializing)]
    pub file_path: Option<PathBuf>,
    /// From 0 (no look) to 1 (the full look).
    pub strength: Option<f32>,
}

/// The words and style settings of a title to change. A setting left out keeps
/// its current value.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextChanges {
    /// The words, with line breaks.
    pub text: Option<String>,
    /// Font family.
    pub font_family: Option<String>,
    /// Size in canvas pixels.
    pub font_size: Option<f32>,
    /// `#RRGGBB` or `#RRGGBBAA`; an unreadable colour keeps the current one.
    pub color: Option<String>,
    /// Alignment of the lines.
    pub alignment: Option<TextAlignmentChoice>,
    /// Bold letters.
    pub bold: Option<bool>,
    /// Slanted letters.
    pub italic: Option<bool>,
    /// A line under the words.
    pub underline: Option<bool>,
    /// How the letters are shown (the words stay as typed).
    pub letter_case: Option<LetterCaseChoice>,
    /// Extra space between letters, in canvas pixels.
    pub letter_spacing: Option<f32>,
    /// Distance between lines, as a multiple of the usual one.
    pub line_spacing: Option<f32>,
    /// The outline.
    pub outline: Option<OutlineChange>,
    /// The shadow.
    pub shadow: Option<ShadowChange>,
    /// The glow.
    pub glow: Option<GlowChange>,
    /// The background box.
    pub background: Option<BackgroundChange>,
}

impl TextChanges {
    /// The style settings to change, as the style model has them.
    fn style_changes(&self) -> TextStyleChanges {
        TextStyleChanges {
            font_family: self.font_family.clone(),
            font_size_in_pixels: self.font_size,
            color: self
                .color
                .as_deref()
                .and_then(|hex| Color::from_hex(hex).ok()),
            alignment: self.alignment.map(TextAlignmentChoice::alignment),
            is_bold: self.bold,
            is_italic: self.italic,
            is_underlined: self.underline,
            letter_case: self.letter_case.map(LetterCase::from),
            letter_spacing_in_pixels: self.letter_spacing,
            line_spacing: self.line_spacing,
            outline: self.outline.as_ref().map(OutlineChange::change),
            shadow: self.shadow.as_ref().map(ShadowChange::change),
            glow: self.glow.as_ref().map(GlowChange::change),
            background: self.background.as_ref().map(BackgroundChange::change),
        }
    }

    /// The title's words and style once these changes are made.
    fn applied_to(&self, current: &TextContent) -> (String, TextStyle) {
        let changed_style = self.style_changes().applied_to(&current.style);
        let words = self.text.clone().unwrap_or_else(|| current.text.clone());
        (words, changed_style)
    }
}

/// Alignment of a title's lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextAlignmentChoice {
    /// Lines start on the left.
    Left,
    /// Lines are centred.
    Center,
    /// Lines end on the right.
    Right,
}

impl TextAlignmentChoice {
    fn alignment(self) -> TextAlignment {
        match self {
            Self::Left => TextAlignment::Left,
            Self::Center => TextAlignment::Center,
            Self::Right => TextAlignment::Right,
        }
    }
}

/// Sets one value of a clip. When the value is animated (as the project is when
/// the change is applied), it sets the keyframe at `time` (the playhead)
/// instead, adding one there if needed: the person changes what they see.
///
/// # Errors
///
/// When the clip does not exist, the value is out of range, or it is animated
/// and `time` is missing or not on the clip.
pub fn set_clip_value(
    session: &mut EditSession,
    clip_id: ClipId,
    value: ClipValue,
    amount: f32,
    time: Option<Timestamp>,
) -> Result<EditOutcome, EditError> {
    session.transaction(value.undo_label(), |transaction| {
        set_value_in(transaction, clip_id, value, amount, time)?;
        Ok(EditOutcome::default())
    })
}

/// One value of a clip and its new amount, for
/// [`EditRequest::SetClipValues`](super::EditRequest::SetClipValues).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipValueChange {
    /// Which value.
    pub value: ClipValue,
    /// The new value, in the value's own unit (multiplier, pixels, degrees).
    pub amount: f32,
}

/// Sets several values of a clip as one undo step (a finger moving a title on
/// the phone's preview changes both its positions, decision record 0150); each
/// as [`set_clip_value`] does, a keyframe at `time` for an animated value.
/// Nothing changes when `changes` is empty.
///
/// # Errors
///
/// When the clip does not exist, a value is out of range, or an animated value
/// is given without a time: then nothing changes.
pub fn set_clip_values(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: &[ClipValueChange],
    time: Option<Timestamp>,
) -> Result<EditOutcome, EditError> {
    let Some(first) = changes.first() else {
        return Ok(EditOutcome::default());
    };
    let label = first.value.undo_label();
    let label = if changes
        .iter()
        .all(|change| change.value.undo_label() == label)
    {
        label
    } else {
        CHANGE_TRANSFORM_UNDO_LABEL
    };
    session.transaction(label, |transaction| {
        for change in changes {
            set_value_in(transaction, clip_id, change.value, change.amount, time)?;
        }
        Ok(EditOutcome::default())
    })
}

/// Undo label of a change of several of a clip's picture values at once.
const CHANGE_TRANSFORM_UNDO_LABEL: &str = "changeTransform";

/// Sets one value inside `transaction`: its keyframe at `time` when it is
/// animated, its constant value otherwise.
fn set_value_in(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    value: ClipValue,
    amount: f32,
    time: Option<Timestamp>,
) -> Result<(), EditError> {
    let property = value.property();
    let keyframe = {
        let (_, clip) = find_clip(transaction.project(), clip_id)?;
        match (clip.animated_property(property).is_animated(), time) {
            (true, Some(time)) => {
                let offset = keyframes::offset_on_clip(clip, time)?;
                Some(keyframes::keyframe_with_value(
                    clip, property, offset, amount,
                ))
            }
            (true, None) => return Err(EditError::PropertyIsAnimated { clip_id, property }),
            (false, _) => None,
        }
    };
    match keyframe {
        Some(keyframe) => transaction.execute(SetKeyframe::new(clip_id, property, keyframe))?,
        None => transaction.execute(SetClipPropertyValue::new(clip_id, property, amount))?,
    };
    Ok(())
}

/// Crops the clip's picture: the sides given change, the others stay as they are.
///
/// # Errors
///
/// When the clip does not exist or the crop leaves nothing.
pub fn set_clip_crop(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: CropChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("changeCrop", |transaction| {
        let (_, clip) = find_clip(transaction.project(), clip_id)?;
        let crop = changes.applied_to(clip.transform.crop);
        transaction.execute(SetClipCrop::new(clip_id, crop))?;
        Ok(EditOutcome::default())
    })
}

/// Puts the picture settings back: centred, full size, upright, opaque, uncropped,
/// not mirrored.
/// Animated values are left as they are.
///
/// # Errors
///
/// When the clip does not exist.
pub fn reset_clip_picture(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    reset_picture_to_size(session, clip_id, 1.0)
}

/// The same, the picture going back to `size` (1 fills the canvas): an overlay of
/// the phone goes back to half of it (`overlays.rs`).
pub(super) fn reset_picture_to_size(
    session: &mut EditSession,
    clip_id: ClipId,
    size: f32,
) -> Result<EditOutcome, EditError> {
    let animated = animated_properties(session.project(), clip_id)?;
    let is_flipped = session
        .project()
        .require_clip(clip_id)?
        .1
        .transform
        .is_flipped();
    session.transaction("resetPicture", |transaction| {
        let defaults = [
            (AnimatableProperty::PositionX, 0.0),
            (AnimatableProperty::PositionY, 0.0),
            (AnimatableProperty::Scale, size),
            (AnimatableProperty::Rotation, 0.0),
            (AnimatableProperty::Opacity, 1.0),
        ];
        for (property, default_value) in defaults {
            if !animated.contains(&property) {
                transaction.execute(SetClipPropertyValue::new(clip_id, property, default_value))?;
            }
        }
        transaction.execute(SetClipCrop::new(clip_id, CropInsets::default()))?;
        if is_flipped {
            transaction.execute(
                SetClipFlip::new(clip_id)
                    .horizontally(false)
                    .vertically(false),
            )?;
        }
        Ok(EditOutcome::default())
    })
}

/// The speed the interface asks for, brought within what the engine plays.
pub(super) fn speed_from_multiplier(multiplier: f64) -> PlaybackSpeed {
    let clamped = if multiplier.is_finite() {
        multiplier.clamp(
            PlaybackSpeed::SLOWEST_MULTIPLIER,
            PlaybackSpeed::FASTEST_MULTIPLIER,
        )
    } else {
        1.0
    };
    PlaybackSpeed::from_multiplier(clamped).unwrap_or(PlaybackSpeed::NORMAL)
}

/// Changes the clip's speed. Its length on the timeline changes with it; later
/// clips stay where they are, so a longer clip that would overlap is refused,
/// unless `moves_later_clips` (a phone's magnetic main track, decision record
/// 0142): they then follow its end.
///
/// # Errors
///
/// When the clip does not exist, is not a media clip, or would overlap.
pub fn set_clip_speed(
    session: &mut EditSession,
    clip_id: ClipId,
    multiplier: f64,
    moves_later_clips: bool,
) -> Result<EditOutcome, EditError> {
    let speed = speed_from_multiplier(multiplier);
    session.transaction("changeSpeed", |transaction| {
        later_clips::execute_with_later_clips_following(
            transaction,
            clip_id,
            moves_later_clips,
            || SetClipSpeed::new(clip_id, speed),
        )?;
        Ok(EditOutcome::default())
    })
}

/// Changes the clip's colour adjustment (added on the first change), its
/// sharpening and its vignette: the settings given change, the others stay as
/// they are.
///
/// # Errors
///
/// When the clip does not exist, or a setting is out of range.
pub fn set_clip_color(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: ColorChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("changeColor", |transaction| {
        if changes.changes_adjustment() {
            let existing = color_adjustment_of(transaction.project(), clip_id)?;
            let current = existing.map_or(ColorAdjustment::NEUTRAL, |(_, adjustment)| adjustment);
            let kind = EffectKind::ColorAdjustment(changes.applied_to(current));
            replace_or_add(transaction, clip_id, existing.map(|(id, _)| id), Some(kind))?;
        }
        if let Some(amount) = changes.sharpen {
            let existing = picture_effect_of(transaction.project(), clip_id, |kind| {
                matches!(kind, EffectKind::Sharpen(_))
            })?;
            let kind = (amount != 0.0).then_some(EffectKind::Sharpen(Sharpen { amount }));
            replace_or_add(transaction, clip_id, existing, kind)?;
        }
        if changes.vignette.is_some() || changes.vignette_softness.is_some() {
            let (_, clip) = find_clip(transaction.project(), clip_id)?;
            let existing = clip.effects.iter().find_map(|effect| match effect.kind {
                EffectKind::Vignette(vignette) => Some((effect.id, vignette)),
                _ => None,
            });
            let kind = changes
                .vignette_applied_to(existing.map(|(_, vignette)| vignette))
                .map(EffectKind::Vignette);
            replace_or_add(transaction, clip_id, existing.map(|(id, _)| id), kind)?;
        }
        Ok(EditOutcome::default())
    })
}

/// Gives the clip `kind` in place of the effect `existing` (adding it when
/// there is none), or removes `existing` when `kind` is `None`.
fn replace_or_add(
    transaction: &mut kadr_core::history::Transaction<'_>,
    clip_id: ClipId,
    existing: Option<EffectId>,
    kind: Option<EffectKind>,
) -> Result<(), EditError> {
    match (existing, kind) {
        (Some(effect_id), Some(kind)) => {
            transaction.execute(ReplaceEffect::new(clip_id, effect_id, kind))?;
        }
        (None, Some(kind)) => {
            transaction.execute(AddEffect::new(clip_id, kind))?;
        }
        (Some(effect_id), None) => {
            transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
        }
        (None, None) => {}
    }
    Ok(())
}

/// The clip's first effect of the kind `is_wanted` recognises.
fn picture_effect_of(
    project: &Project,
    clip_id: ClipId,
    is_wanted: impl Fn(&EffectKind) -> bool,
) -> Result<Option<EffectId>, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    Ok(clip
        .effects
        .iter()
        .find(|effect| is_wanted(&effect.kind))
        .map(|effect| effect.id))
}

/// Removes the clip's colour adjustment, colour LUT, sharpening and vignette:
/// back to the picture as it was ("off until first touched"). Its chroma key
/// stays: it is not a colour setting.
///
/// # Errors
///
/// When the clip does not exist.
pub fn reset_clip_color(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    let adjustment = color_adjustment_of(session.project(), clip_id)?;
    let lut = color_lut_of(session.project(), clip_id)?;
    let sharpen = picture_effect_of(session.project(), clip_id, |kind| {
        matches!(kind, EffectKind::Sharpen(_))
    })?;
    let vignette = picture_effect_of(session.project(), clip_id, |kind| {
        matches!(kind, EffectKind::Vignette(_))
    })?;
    session.transaction("resetColor", |transaction| {
        let effect_ids = adjustment
            .map(|(effect_id, _)| effect_id)
            .into_iter()
            .chain(lut.map(|(effect_id, _)| effect_id))
            .chain(sharpen)
            .chain(vignette);
        for effect_id in effect_ids {
            transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
        }
        Ok(EditOutcome::default())
    })
}

/// Changes the clip's colour LUT: the settings given change, the others stay as
/// they are. A file given adds a LUT (at full strength unless one is given) to a
/// clip that has none; a strength alone changes nothing on such a clip.
///
/// # Errors
///
/// When the clip does not exist, or the change is refused (a strength outside
/// 0–1, a clip without pictures).
pub fn set_clip_lut(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: &LutChanges,
) -> Result<EditOutcome, EditError> {
    let label = if changes.file_path.is_some() {
        "chooseLut"
    } else {
        "changeLutStrength"
    };
    session.transaction(label, |transaction| {
        let existing = color_lut_of(transaction.project(), clip_id)?;
        match (existing, &changes.file_path) {
            (Some((effect_id, current)), _) => {
                let changed = ColorLut {
                    file_path: changes.file_path.clone().unwrap_or(current.file_path),
                    strength_fraction: changes.strength.unwrap_or(current.strength_fraction),
                };
                transaction.execute(ReplaceEffect::new(
                    clip_id,
                    effect_id,
                    EffectKind::ColorLut(changed),
                ))?;
            }
            (None, Some(file_path)) => {
                let added = ColorLut {
                    file_path: file_path.clone(),
                    strength_fraction: changes.strength.unwrap_or(1.0),
                };
                transaction.execute(AddEffect::new(clip_id, EffectKind::ColorLut(added)))?;
            }
            // The LUT was removed meanwhile (by Claude, or an undo): nothing to change.
            (None, None) => {}
        }
        Ok(EditOutcome::default())
    })
}

/// Removes the clip's colour LUT.
///
/// # Errors
///
/// When the clip does not exist.
pub fn remove_clip_lut(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    let existing = color_lut_of(session.project(), clip_id)?;
    session.transaction("removeLut", |transaction| {
        if let Some((effect_id, _)) = existing {
            transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
        }
        Ok(EditOutcome::default())
    })
}

/// Changes a title's words or style: the settings given change, the others stay
/// as they are.
///
/// # Errors
///
/// When the clip does not exist or is not a title.
pub fn set_clip_text(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: &TextChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("changeText", |transaction| {
        let (words, style) = changes.applied_to(text_of(transaction.project(), clip_id)?);
        transaction.execute(SetClipText::new(clip_id, words).with_style(style))?;
        Ok(EditOutcome::default())
    })
}

/// The clip's first colour LUT effect and its settings, if it has one.
fn color_lut_of(
    project: &Project,
    clip_id: ClipId,
) -> Result<Option<(EffectId, ColorLut)>, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    Ok(clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::ColorLut(color_lut) => Some((effect.id, color_lut.clone())),
        EffectKind::ColorAdjustment(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::Stabilization(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => None,
    }))
}

/// The clip's first colour adjustment effect and its settings, if it has one.
fn color_adjustment_of(
    project: &Project,
    clip_id: ClipId,
) -> Result<Option<(EffectId, ColorAdjustment)>, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    Ok(clip.effects.iter().find_map(|effect| match effect.kind {
        EffectKind::ColorAdjustment(adjustment) => Some((effect.id, adjustment)),
        _ => None,
    }))
}

/// The properties animated with keyframes, which a single value would not replace.
fn animated_properties(
    project: &Project,
    clip_id: ClipId,
) -> Result<Vec<AnimatableProperty>, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    Ok(AnimatableProperty::ALL
        .into_iter()
        .filter(|property| clip.animated_property(*property).is_animated())
        .collect())
}

/// A title's words and style.
pub(super) fn text_of(project: &Project, clip_id: ClipId) -> Result<&TextContent, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    match &clip.content {
        ClipContent::Text(text) => Ok(text),
        ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => {
            Err(EditError::NotATextClip { clip_id })
        }
    }
}

/// The clip and its track, or the error naming the clips there are.
pub(super) fn find_clip(
    project: &Project,
    clip_id: ClipId,
) -> Result<(&kadr_core::timeline::Track, &kadr_core::clip::Clip), EditError> {
    project
        .timeline()
        .find_clip(clip_id)
        .ok_or_else(|| EditError::ClipNotFound {
            clip_id,
            existing_clip_ids: project
                .timeline()
                .all_clips()
                .map(|(_, clip)| clip.id)
                .collect(),
        })
}

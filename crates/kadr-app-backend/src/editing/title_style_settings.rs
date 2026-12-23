//! A title's look beyond its font, size, colour and alignment (docs/ux.md,
//! "Style a title"): bold, italic, underline, case, spacing, outline, shadow,
//! glow and background box, and the named looks (presets) it can take.
//!
//! The requests name only what they change, like every inspector change: each
//! effect is an object whose `enabled: false` removes it and whose other
//! settings change it (turning it on, with defaults suited to the size, when
//! it was off). Subtitle tracks share the shadow and glow objects.

use kadr_core::color::Color;
use kadr_core::commands::SetClipText;
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::text_style::{
    BackgroundChanges, EffectChange, GlowChanges, LetterCase, OutlineChanges, ShadowChanges,
    TextBackground, TextGlow, TextOutline, TextShadow, TitleStylePreset,
};
use kadr_engine::text_templates::set_text_animations;
use serde::{Deserialize, Serialize};

use super::EditOutcome;
use super::clip_settings::text_of;

/// Undo label of applying a named look.
pub const APPLY_TITLE_STYLE_UNDO_LABEL: &str = "applyTitleStyle";

/// How a text's letters are shown; the words stay as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LetterCaseChoice {
    /// As typed.
    AsTyped,
    /// In capitals.
    Uppercase,
    /// In small letters.
    Lowercase,
    /// Every word capitalised.
    TitleCase,
}

impl From<LetterCaseChoice> for LetterCase {
    fn from(choice: LetterCaseChoice) -> Self {
        match choice {
            LetterCaseChoice::AsTyped => LetterCase::AsTyped,
            LetterCaseChoice::Uppercase => LetterCase::Uppercase,
            LetterCaseChoice::Lowercase => LetterCase::Lowercase,
            LetterCaseChoice::TitleCase => LetterCase::TitleCase,
        }
    }
}

impl From<LetterCase> for LetterCaseChoice {
    fn from(letter_case: LetterCase) -> Self {
        match letter_case {
            LetterCase::AsTyped => LetterCaseChoice::AsTyped,
            LetterCase::Uppercase => LetterCaseChoice::Uppercase,
            LetterCase::Lowercase => LetterCaseChoice::Lowercase,
            LetterCase::TitleCase => LetterCaseChoice::TitleCase,
        }
    }
}

/// An unreadable colour keeps the current one, as everywhere in the inspector.
fn readable_color(hex: Option<&str>) -> Option<Color> {
    hex.and_then(|hex| Color::from_hex(hex).ok())
}

/// `Remove` when `enabled` is false, else the settings given.
fn effect_change<Settings>(enabled: Option<bool>, settings: Settings) -> EffectChange<Settings> {
    if enabled == Some(false) {
        EffectChange::Remove
    } else {
        EffectChange::Set(settings)
    }
}

/// A change to a title's outline.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutlineChange {
    /// `false` removes it; `true` turns it on.
    pub enabled: Option<bool>,
    /// `#RRGGBB` or `#RRGGBBAA`.
    pub color: Option<String>,
    /// How far it reaches beyond the letters, in canvas pixels.
    pub width: Option<f32>,
}

impl OutlineChange {
    /// The change for the style model.
    pub fn change(&self) -> EffectChange<OutlineChanges> {
        effect_change(
            self.enabled,
            OutlineChanges {
                color: readable_color(self.color.as_deref()),
                width_in_pixels: self.width,
            },
        )
    }
}

/// A change to a shadow (titles and subtitle tracks).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShadowChange {
    /// `false` removes it; `true` turns it on.
    pub enabled: Option<bool>,
    /// `#RRGGBB` or `#RRGGBBAA`.
    pub color: Option<String>,
    /// How far right it falls, in canvas pixels.
    pub offset_x: Option<f32>,
    /// How far down it falls, in canvas pixels.
    pub offset_y: Option<f32>,
    /// How far its edge spreads, in canvas pixels.
    pub softness: Option<f32>,
}

impl ShadowChange {
    /// The change for the style model.
    pub fn change(&self) -> EffectChange<ShadowChanges> {
        effect_change(
            self.enabled,
            ShadowChanges {
                color: readable_color(self.color.as_deref()),
                offset_x_in_pixels: self.offset_x,
                offset_y_in_pixels: self.offset_y,
                softness_in_pixels: self.softness,
            },
        )
    }
}

/// A change to a glow (titles and subtitle tracks).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GlowChange {
    /// `false` removes it; `true` turns it on.
    pub enabled: Option<bool>,
    /// `#RRGGBB` or `#RRGGBBAA`.
    pub color: Option<String>,
    /// How far the light reaches, in canvas pixels.
    pub radius: Option<f32>,
    /// How bright it is, 0 to 1.
    pub strength: Option<f32>,
}

impl GlowChange {
    /// The change for the style model.
    pub fn change(&self) -> EffectChange<GlowChanges> {
        effect_change(
            self.enabled,
            GlowChanges {
                color: readable_color(self.color.as_deref()),
                radius_in_pixels: self.radius,
                strength: self.strength,
            },
        )
    }
}

/// A change to a title's background box.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackgroundChange {
    /// `false` removes it; `true` turns it on.
    pub enabled: Option<bool>,
    /// `#RRGGBB` or `#RRGGBBAA`.
    pub color: Option<String>,
    /// Space between the letters and the box's edge, in canvas pixels.
    pub padding: Option<f32>,
    /// Radius of its corners, in canvas pixels.
    pub corner_radius: Option<f32>,
}

impl BackgroundChange {
    /// The change for the style model.
    pub fn change(&self) -> EffectChange<BackgroundChanges> {
        effect_change(
            self.enabled,
            BackgroundChanges {
                color: readable_color(self.color.as_deref()),
                padding_in_pixels: self.padding,
                corner_radius_in_pixels: self.corner_radius,
            },
        )
    }
}

/// A title's outline, for the interface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineView {
    /// `#RRGGBBAA`.
    pub color: Color,
    /// In canvas pixels.
    pub width: f32,
}

impl From<TextOutline> for OutlineView {
    fn from(outline: TextOutline) -> Self {
        Self {
            color: outline.color,
            width: outline.width_in_pixels,
        }
    }
}

/// A shadow, for the interface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShadowView {
    /// `#RRGGBBAA`.
    pub color: Color,
    /// In canvas pixels, right positive.
    pub offset_x: f32,
    /// In canvas pixels, down positive.
    pub offset_y: f32,
    /// In canvas pixels.
    pub softness: f32,
}

impl From<TextShadow> for ShadowView {
    fn from(shadow: TextShadow) -> Self {
        Self {
            color: shadow.color,
            offset_x: shadow.offset_x_in_pixels,
            offset_y: shadow.offset_y_in_pixels,
            softness: shadow.softness_in_pixels,
        }
    }
}

/// A glow, for the interface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlowView {
    /// `#RRGGBBAA`.
    pub color: Color,
    /// In canvas pixels.
    pub radius: f32,
    /// 0 to 1.
    pub strength: f32,
}

impl From<TextGlow> for GlowView {
    fn from(glow: TextGlow) -> Self {
        Self {
            color: glow.color,
            radius: glow.radius_in_pixels,
            strength: glow.strength,
        }
    }
}

/// A title's background box, for the interface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundView {
    /// `#RRGGBBAA`.
    pub color: Color,
    /// In canvas pixels.
    pub padding: f32,
    /// In canvas pixels.
    pub corner_radius: f32,
}

impl From<TextBackground> for BackgroundView {
    fn from(background: TextBackground) -> Self {
        Self {
            color: background.color,
            padding: background.padding_in_pixels,
            corner_radius: background.corner_radius_in_pixels,
        }
    }
}

/// Gives a title the look of `preset` (keeping its words, size and
/// alignment), and its animations when the preset has any, as one undo step.
///
/// # Errors
///
/// When the clip is not a title, or the look breaks a rule.
pub fn apply_title_style_preset(
    session: &mut EditSession,
    clip_id: ClipId,
    preset: &TitleStylePreset,
) -> Result<EditOutcome, EditError> {
    session.transaction(APPLY_TITLE_STYLE_UNDO_LABEL, |transaction| {
        let current = text_of(transaction.project(), clip_id)?;
        let style = preset.applied_to(&current.style);
        let words = current.text.clone();
        transaction.execute(SetClipText::new(clip_id, words).with_style(style))?;
        if let Some(animations) = &preset.animations {
            set_text_animations(transaction, clip_id, animations)?;
        }
        Ok(EditOutcome::default())
    })
}

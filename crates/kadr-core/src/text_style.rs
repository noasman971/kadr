//! How letters look beyond their font, size and colour: outline, shadow, glow,
//! background box, letter case and spacing (decision record 0090), and the
//! title style presets (decision record 0091).
//!
//! Titles ([`TextStyle`]) have every setting. Subtitle tracks
//! ([`SubtitleStyle`](crate::subtitle::SubtitleStyle)) share the shadow, the
//! glow, the letter case, the letter spacing and italics; their outline and box
//! stay the subtitle backdrop, which suits cues better (a box behind each line).
//!
//! Every length is in **canvas pixels**, like the font size. A preset is a look,
//! not a size: applying one keeps the title's size and alignment and scales the
//! preset's lengths to it ([`TitleStylePreset::applied_to`]).

use serde::{Deserialize, Serialize};

use crate::clip::{TextAlignment, TextStyle};
use crate::color::Color;

/// How the letters' case is shown. Display only: the words stay as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LetterCase {
    /// As typed.
    #[default]
    AsTyped,
    /// EVERY LETTER IN CAPITALS.
    Uppercase,
    /// every letter in small letters.
    Lowercase,
    /// The First Letter Of Each Word In Capitals, the others small.
    TitleCase,
}

impl LetterCase {
    /// The words as they are shown.
    ///
    /// ```
    /// use kadr_core::text_style::LetterCase;
    ///
    /// assert_eq!(LetterCase::TitleCase.applied_to("JEAN-LUC's café"), "Jean-Luc's Café");
    /// ```
    pub fn applied_to(self, text: &str) -> String {
        self.applied_after(text, None)
    }

    /// Like [`LetterCase::applied_to`], for a piece of text shown right after
    /// `previous_character` (a subtitle's italic word, say), so that a word
    /// split across pieces is cased as one word.
    pub fn applied_after(self, text: &str, previous_character: Option<char>) -> String {
        match self {
            LetterCase::AsTyped => text.to_string(),
            LetterCase::Uppercase => text.to_uppercase(),
            LetterCase::Lowercase => text.to_lowercase(),
            LetterCase::TitleCase => title_case_of(text, previous_character),
        }
    }

    /// `"as typed"`, `"uppercase"`, `"lowercase"` or `"title case"`, for messages.
    pub fn display_name(self) -> &'static str {
        match self {
            LetterCase::AsTyped => "as typed",
            LetterCase::Uppercase => "uppercase",
            LetterCase::Lowercase => "lowercase",
            LetterCase::TitleCase => "title case",
        }
    }
}

/// A letter starts a word unless it follows a letter, a digit or an
/// apostrophe ("don't" keeps its small t, "Jean-Luc" gets two capitals).
fn title_case_of(text: &str, previous_character: Option<char>) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut previous = previous_character;
    for character in text.chars() {
        let starts_word = previous
            .is_none_or(|before| !(before.is_alphanumeric() || before == '\'' || before == '’'));
        if starts_word {
            shown.extend(character.to_uppercase());
        } else {
            shown.extend(character.to_lowercase());
        }
        previous = Some(character);
    }
    shown
}

/// A line around every letter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextOutline {
    /// The line's colour (its alpha too).
    pub color: Color,
    /// How far the line reaches beyond the letters.
    pub width_in_pixels: f32,
}

/// A shadow of the letters (and of their outline), shifted and softened.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextShadow {
    /// The shadow's colour, usually partly transparent.
    pub color: Color,
    /// How far right the shadow falls (negative: left).
    pub offset_x_in_pixels: f32,
    /// How far down the shadow falls (negative: up).
    pub offset_y_in_pixels: f32,
    /// How far its edge spreads (0: a hard shadow).
    pub softness_in_pixels: f32,
}

/// A soft light around the letters (and their outline).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextGlow {
    /// The light's colour.
    pub color: Color,
    /// How far the light reaches beyond the letters.
    pub radius_in_pixels: f32,
    /// How bright it is, from 0 (none) to 1 (brightest).
    pub strength: f32,
}

/// A box behind the whole text.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextBackground {
    /// The box's colour, often partly transparent.
    pub color: Color,
    /// Space between the lines' edges and the box's edges.
    pub padding_in_pixels: f32,
    /// Radius of the box's rounded corners (0: square).
    pub corner_radius_in_pixels: f32,
}

// ----- Limits, checked by `validation.rs` -----

/// The furthest letters may be pulled apart or together.
pub const MAXIMUM_LETTER_SPACING_IN_PIXELS: f32 = 1000.0;
/// The tightest line spacing, as a multiple of the normal one.
pub const MINIMUM_LINE_SPACING: f32 = 0.5;
/// The loosest line spacing, as a multiple of the normal one.
pub const MAXIMUM_LINE_SPACING: f32 = 4.0;
/// The thinnest outline.
pub const MINIMUM_OUTLINE_WIDTH_IN_PIXELS: f32 = 0.1;
/// The widest outline.
pub const MAXIMUM_OUTLINE_WIDTH_IN_PIXELS: f32 = 200.0;
/// The furthest a shadow may fall, in each direction.
pub const MAXIMUM_SHADOW_OFFSET_IN_PIXELS: f32 = 1000.0;
/// The softest shadow, and the widest glow.
pub const MAXIMUM_BLUR_IN_PIXELS: f32 = 500.0;
/// The smallest glow.
pub const MINIMUM_GLOW_RADIUS_IN_PIXELS: f32 = 0.5;
/// The largest padding and corner radius of a background box.
pub const MAXIMUM_BACKGROUND_LENGTH_IN_PIXELS: f32 = 1000.0;

// ----- Defaults when an effect is turned on, as fractions of the font size -----

const DEFAULT_OUTLINE_WIDTH_PER_FONT_SIZE: f32 = 0.06;
const DEFAULT_SHADOW_OFFSET_PER_FONT_SIZE: f32 = 0.04;
const DEFAULT_SHADOW_SOFTNESS_PER_FONT_SIZE: f32 = 0.08;
const DEFAULT_GLOW_RADIUS_PER_FONT_SIZE: f32 = 0.25;
const DEFAULT_GLOW_STRENGTH: f32 = 0.6;
const DEFAULT_BACKGROUND_PADDING_PER_FONT_SIZE: f32 = 0.25;
const DEFAULT_BACKGROUND_CORNER_PER_FONT_SIZE: f32 = 0.15;
/// Black at 60 %, the default colour of shadows and boxes.
const DEFAULT_SHADE: Color = Color {
    red: 0,
    green: 0,
    blue: 0,
    alpha: 153,
};

/// `fraction` of `font_size`, rounded to a tenth of a pixel.
fn length_for(font_size_in_pixels: f32, fraction: f32) -> f32 {
    (font_size_in_pixels * fraction * 10.0).round() / 10.0
}

impl TextOutline {
    /// A black outline suited to `font_size_in_pixels`.
    pub fn default_for_font_size(font_size_in_pixels: f32) -> Self {
        Self {
            color: Color::BLACK,
            width_in_pixels: length_for(font_size_in_pixels, DEFAULT_OUTLINE_WIDTH_PER_FONT_SIZE)
                .max(MINIMUM_OUTLINE_WIDTH_IN_PIXELS),
        }
    }

    /// Every length multiplied by `factor`.
    pub fn scaled_by(self, factor: f32) -> Self {
        Self {
            width_in_pixels: self.width_in_pixels * factor,
            ..self
        }
    }
}

impl TextShadow {
    /// A soft shadow falling slightly down, suited to `font_size_in_pixels`.
    pub fn default_for_font_size(font_size_in_pixels: f32) -> Self {
        Self {
            color: DEFAULT_SHADE,
            offset_x_in_pixels: 0.0,
            offset_y_in_pixels: length_for(
                font_size_in_pixels,
                DEFAULT_SHADOW_OFFSET_PER_FONT_SIZE,
            ),
            softness_in_pixels: length_for(
                font_size_in_pixels,
                DEFAULT_SHADOW_SOFTNESS_PER_FONT_SIZE,
            ),
        }
    }

    /// Every length multiplied by `factor`.
    pub fn scaled_by(self, factor: f32) -> Self {
        Self {
            offset_x_in_pixels: self.offset_x_in_pixels * factor,
            offset_y_in_pixels: self.offset_y_in_pixels * factor,
            softness_in_pixels: self.softness_in_pixels * factor,
            ..self
        }
    }
}

impl TextGlow {
    /// A glow of `color` suited to `font_size_in_pixels`.
    pub fn default_for_font_size(font_size_in_pixels: f32, color: Color) -> Self {
        Self {
            color,
            radius_in_pixels: length_for(font_size_in_pixels, DEFAULT_GLOW_RADIUS_PER_FONT_SIZE)
                .max(MINIMUM_GLOW_RADIUS_IN_PIXELS),
            strength: DEFAULT_GLOW_STRENGTH,
        }
    }

    /// Every length multiplied by `factor`.
    pub fn scaled_by(self, factor: f32) -> Self {
        Self {
            radius_in_pixels: self.radius_in_pixels * factor,
            ..self
        }
    }
}

impl TextBackground {
    /// A dark, rounded box suited to `font_size_in_pixels`.
    pub fn default_for_font_size(font_size_in_pixels: f32) -> Self {
        Self {
            color: DEFAULT_SHADE,
            padding_in_pixels: length_for(
                font_size_in_pixels,
                DEFAULT_BACKGROUND_PADDING_PER_FONT_SIZE,
            ),
            corner_radius_in_pixels: length_for(
                font_size_in_pixels,
                DEFAULT_BACKGROUND_CORNER_PER_FONT_SIZE,
            ),
        }
    }

    /// Every length multiplied by `factor`.
    pub fn scaled_by(self, factor: f32) -> Self {
        Self {
            padding_in_pixels: self.padding_in_pixels * factor,
            corner_radius_in_pixels: self.corner_radius_in_pixels * factor,
            ..self
        }
    }
}

impl TextStyle {
    /// The style with every length (font size, spacing, outline, shadow, glow,
    /// box) multiplied by `factor`.
    pub fn scaled_by(&self, factor: f32) -> Self {
        Self {
            font_size_in_pixels: self.font_size_in_pixels * factor,
            letter_spacing_in_pixels: self.letter_spacing_in_pixels * factor,
            outline: self.outline.map(|outline| outline.scaled_by(factor)),
            shadow: self.shadow.map(|shadow| shadow.scaled_by(factor)),
            glow: self.glow.map(|glow| glow.scaled_by(factor)),
            background: self
                .background
                .map(|background| background.scaled_by(factor)),
            ..self.clone()
        }
    }

    /// Whether anything is drawn besides the letters themselves.
    pub fn has_effects(&self) -> bool {
        self.outline.is_some()
            || self.shadow.is_some()
            || self.glow.is_some()
            || self.background.is_some()
    }
}

// ----- Changing part of a style -----

/// A change to one effect of a style (outline, shadow, glow or box).
#[derive(Debug, Clone, PartialEq)]
pub enum EffectChange<Settings> {
    /// Turns the effect off.
    Remove,
    /// Changes the settings given; an effect that was off is turned on, with
    /// defaults suited to the font size for the settings not given.
    Set(Settings),
}

/// Outline settings to change; `None` keeps the current value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OutlineChanges {
    /// The line's colour.
    pub color: Option<Color>,
    /// Its width.
    pub width_in_pixels: Option<f32>,
}

/// Shadow settings to change; `None` keeps the current value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ShadowChanges {
    /// The shadow's colour.
    pub color: Option<Color>,
    /// How far right it falls.
    pub offset_x_in_pixels: Option<f32>,
    /// How far down it falls.
    pub offset_y_in_pixels: Option<f32>,
    /// How far its edge spreads.
    pub softness_in_pixels: Option<f32>,
}

/// Glow settings to change; `None` keeps the current value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GlowChanges {
    /// The light's colour.
    pub color: Option<Color>,
    /// How far it reaches.
    pub radius_in_pixels: Option<f32>,
    /// How bright it is, 0 to 1.
    pub strength: Option<f32>,
}

/// Background box settings to change; `None` keeps the current value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BackgroundChanges {
    /// The box's colour.
    pub color: Option<Color>,
    /// Space around the lines.
    pub padding_in_pixels: Option<f32>,
    /// Radius of its corners.
    pub corner_radius_in_pixels: Option<f32>,
}

/// Settings of a [`TextStyle`] to change; `None` keeps the current value.
///
/// The desktop app and Claude's tools read their requests into this, so both
/// change a style the same way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextStyleChanges {
    /// The font.
    pub font_family: Option<String>,
    /// The size.
    pub font_size_in_pixels: Option<f32>,
    /// The letters' colour.
    pub color: Option<Color>,
    /// The lines' alignment.
    pub alignment: Option<TextAlignment>,
    /// Bold.
    pub is_bold: Option<bool>,
    /// Italic.
    pub is_italic: Option<bool>,
    /// Underlined.
    pub is_underlined: Option<bool>,
    /// The case shown.
    pub letter_case: Option<LetterCase>,
    /// Extra space between letters.
    pub letter_spacing_in_pixels: Option<f32>,
    /// Space between lines, as a multiple of the normal one.
    pub line_spacing: Option<f32>,
    /// The outline.
    pub outline: Option<EffectChange<OutlineChanges>>,
    /// The shadow.
    pub shadow: Option<EffectChange<ShadowChanges>>,
    /// The glow.
    pub glow: Option<EffectChange<GlowChanges>>,
    /// The background box.
    pub background: Option<EffectChange<BackgroundChanges>>,
}

/// The effect once `change` is applied to `current`.
fn changed_effect<Effect, Settings>(
    current: Option<Effect>,
    change: Option<&EffectChange<Settings>>,
    default: impl FnOnce() -> Effect,
    apply: impl FnOnce(&mut Effect, &Settings),
) -> Option<Effect> {
    match change {
        None => current,
        Some(EffectChange::Remove) => None,
        Some(EffectChange::Set(settings)) => {
            let mut effect = current.unwrap_or_else(default);
            apply(&mut effect, settings);
            Some(effect)
        }
    }
}

/// A shadow once `change` is applied to `current`: what titles and subtitle
/// tracks share. A shadow turned on gets defaults suited to `font_size`.
pub fn changed_shadow(
    current: Option<TextShadow>,
    change: Option<&EffectChange<ShadowChanges>>,
    font_size_in_pixels: f32,
) -> Option<TextShadow> {
    changed_effect(
        current,
        change,
        || TextShadow::default_for_font_size(font_size_in_pixels),
        |shadow, changes: &ShadowChanges| {
            shadow.color = changes.color.unwrap_or(shadow.color);
            shadow.offset_x_in_pixels = changes
                .offset_x_in_pixels
                .unwrap_or(shadow.offset_x_in_pixels);
            shadow.offset_y_in_pixels = changes
                .offset_y_in_pixels
                .unwrap_or(shadow.offset_y_in_pixels);
            shadow.softness_in_pixels = changes
                .softness_in_pixels
                .unwrap_or(shadow.softness_in_pixels);
        },
    )
}

/// A glow once `change` is applied to `current`: what titles and subtitle
/// tracks share. A glow turned on gets defaults suited to `font_size`, in
/// `letters_color`.
pub fn changed_glow(
    current: Option<TextGlow>,
    change: Option<&EffectChange<GlowChanges>>,
    font_size_in_pixels: f32,
    letters_color: Color,
) -> Option<TextGlow> {
    changed_effect(
        current,
        change,
        || TextGlow::default_for_font_size(font_size_in_pixels, letters_color),
        |glow, changes: &GlowChanges| {
            glow.color = changes.color.unwrap_or(glow.color);
            glow.radius_in_pixels = changes.radius_in_pixels.unwrap_or(glow.radius_in_pixels);
            glow.strength = changes.strength.unwrap_or(glow.strength);
        },
    )
}

impl TextStyleChanges {
    /// Whether nothing changes.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// `style` with these changes. Effects turned on get defaults suited to
    /// the new font size. Nothing is checked here: the project's validation
    /// refuses out-of-range values.
    pub fn applied_to(&self, style: &TextStyle) -> TextStyle {
        let font_size = self
            .font_size_in_pixels
            .unwrap_or(style.font_size_in_pixels);
        let color = self.color.unwrap_or(style.color);
        TextStyle {
            font_family: self
                .font_family
                .clone()
                .unwrap_or_else(|| style.font_family.clone()),
            font_size_in_pixels: font_size,
            color,
            alignment: self.alignment.unwrap_or(style.alignment),
            is_bold: self.is_bold.unwrap_or(style.is_bold),
            is_italic: self.is_italic.unwrap_or(style.is_italic),
            is_underlined: self.is_underlined.unwrap_or(style.is_underlined),
            letter_case: self.letter_case.unwrap_or(style.letter_case),
            letter_spacing_in_pixels: self
                .letter_spacing_in_pixels
                .unwrap_or(style.letter_spacing_in_pixels),
            line_spacing: self.line_spacing.unwrap_or(style.line_spacing),
            outline: changed_effect(
                style.outline,
                self.outline.as_ref(),
                || TextOutline::default_for_font_size(font_size),
                |outline, changes: &OutlineChanges| {
                    outline.color = changes.color.unwrap_or(outline.color);
                    outline.width_in_pixels =
                        changes.width_in_pixels.unwrap_or(outline.width_in_pixels);
                },
            ),
            shadow: changed_shadow(style.shadow, self.shadow.as_ref(), font_size),
            glow: changed_glow(style.glow, self.glow.as_ref(), font_size, color),
            background: changed_effect(
                style.background,
                self.background.as_ref(),
                || TextBackground::default_for_font_size(font_size),
                |background, changes: &BackgroundChanges| {
                    background.color = changes.color.unwrap_or(background.color);
                    background.padding_in_pixels = changes
                        .padding_in_pixels
                        .unwrap_or(background.padding_in_pixels);
                    background.corner_radius_in_pixels = changes
                        .corner_radius_in_pixels
                        .unwrap_or(background.corner_radius_in_pixels);
                },
            ),
        }
    }
}

// ----- Presets -----

/// A named title look, built into Kadr or saved by the user (decision record
/// 0091). Saved presets live in the app's settings, never in projects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleStylePreset {
    /// How it is picked: a built-in preset's id (`"bold_outline"`), or the
    /// name the user gave.
    pub name: String,
    /// The look, at the font size it was saved with (its lengths are scaled
    /// from that size when it is applied).
    pub style: TextStyle,
}

/// The font size the built-in presets are written for.
const BUILT_IN_PRESET_FONT_SIZE_IN_PIXELS: f32 = 100.0;

/// The longest name a saved preset may have, in characters.
pub const MAXIMUM_PRESET_NAME_LENGTH: usize = 60;

impl TitleStylePreset {
    /// `current` with this preset's look: everything but the size and the
    /// alignment, which stay `current`'s, with the preset's lengths (spacing,
    /// outline, shadow, glow, box) scaled to that size.
    pub fn applied_to(&self, current: &TextStyle) -> TextStyle {
        let preset_size = self.style.font_size_in_pixels;
        let factor = if preset_size > 0.0 && preset_size.is_finite() {
            current.font_size_in_pixels / preset_size
        } else {
            1.0
        };
        TextStyle {
            font_size_in_pixels: current.font_size_in_pixels,
            alignment: current.alignment,
            ..self.style.scaled_by(factor)
        }
    }

    /// Whether this is one of Kadr's built-in presets.
    pub fn is_built_in(&self) -> bool {
        built_in_preset_named(&self.name).is_some()
    }
}

/// Why a name cannot be given to a saved preset, or `None` when it can.
pub fn find_preset_name_problem(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Some("the name is empty".to_string());
    }
    if trimmed.chars().count() > MAXIMUM_PRESET_NAME_LENGTH {
        return Some(format!(
            "the name is longer than {MAXIMUM_PRESET_NAME_LENGTH} characters"
        ));
    }
    if built_in_preset_named(trimmed).is_some() {
        return Some(format!(
            "\"{trimmed}\" is the name of a built-in style: choose another"
        ));
    }
    None
}

/// The built-in preset called `name` (its id, in any case).
pub fn built_in_preset_named(name: &str) -> Option<TitleStylePreset> {
    built_in_title_style_presets()
        .into_iter()
        .find(|preset| preset.name.eq_ignore_ascii_case(name.trim()))
}

/// The presets Kadr ships, in the order they are offered. They use the
/// bundled Inter font, so they look the same on every computer.
pub fn built_in_title_style_presets() -> Vec<TitleStylePreset> {
    let base = TextStyle {
        font_size_in_pixels: BUILT_IN_PRESET_FONT_SIZE_IN_PIXELS,
        ..TextStyle::default()
    };
    let preset = |name: &str, style: TextStyle| TitleStylePreset {
        name: name.to_string(),
        style,
    };
    let ink = Color::from_rgb(17, 17, 17);
    vec![
        preset(
            "soft_shadow",
            TextStyle {
                shadow: Some(TextShadow {
                    color: Color {
                        alpha: 140,
                        ..Color::BLACK
                    },
                    offset_x_in_pixels: 0.0,
                    offset_y_in_pixels: 4.0,
                    softness_in_pixels: 12.0,
                }),
                ..base.clone()
            },
        ),
        preset(
            "bold_outline",
            TextStyle {
                is_bold: true,
                outline: Some(TextOutline {
                    color: Color::BLACK,
                    width_in_pixels: 7.0,
                }),
                ..base.clone()
            },
        ),
        preset(
            "caption_box",
            TextStyle {
                background: Some(TextBackground {
                    color: Color {
                        alpha: 179,
                        ..Color::BLACK
                    },
                    padding_in_pixels: 22.0,
                    corner_radius_in_pixels: 14.0,
                }),
                ..base.clone()
            },
        ),
        preset(
            "highlight",
            TextStyle {
                is_bold: true,
                color: ink,
                background: Some(TextBackground {
                    color: Color::from_rgb(255, 212, 0),
                    padding_in_pixels: 16.0,
                    corner_radius_in_pixels: 10.0,
                }),
                ..base.clone()
            },
        ),
        preset(
            "neon",
            TextStyle {
                is_bold: true,
                color: Color::from_rgb(242, 254, 255),
                glow: Some(TextGlow {
                    color: Color::from_rgb(0, 217, 255),
                    radius_in_pixels: 28.0,
                    strength: 0.85,
                }),
                ..base.clone()
            },
        ),
        preset(
            "cinematic",
            TextStyle {
                letter_case: LetterCase::Uppercase,
                letter_spacing_in_pixels: 24.0,
                shadow: Some(TextShadow {
                    color: Color {
                        alpha: 153,
                        ..Color::BLACK
                    },
                    offset_x_in_pixels: 0.0,
                    offset_y_in_pixels: 2.0,
                    softness_in_pixels: 14.0,
                }),
                ..base.clone()
            },
        ),
        preset(
            "pop",
            TextStyle {
                is_bold: true,
                color: Color::from_rgb(255, 225, 77),
                outline: Some(TextOutline {
                    color: Color::from_rgb(26, 26, 26),
                    width_in_pixels: 5.0,
                }),
                shadow: Some(TextShadow {
                    color: Color::from_rgb(26, 26, 26),
                    offset_x_in_pixels: 7.0,
                    offset_y_in_pixels: 7.0,
                    softness_in_pixels: 0.0,
                }),
                ..base
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letter_case_is_shown_without_changing_the_words() {
        let typed = "Hello WORLD, it's l'été";
        assert_eq!(LetterCase::AsTyped.applied_to(typed), typed);
        assert_eq!(
            LetterCase::Uppercase.applied_to(typed),
            "HELLO WORLD, IT'S L'ÉTÉ"
        );
        assert_eq!(
            LetterCase::Lowercase.applied_to(typed),
            "hello world, it's l'été"
        );
        assert_eq!(
            LetterCase::TitleCase.applied_to(typed),
            "Hello World, It's L'été"
        );
        assert_eq!(
            LetterCase::TitleCase.applied_to("jean-luc (paris)\nnew line"),
            "Jean-Luc (Paris)\nNew Line"
        );
        assert_eq!(LetterCase::Uppercase.applied_to("straße"), "STRASSE");
        assert_eq!(
            LetterCase::TitleCase.applied_after("LLO world", Some('e')),
            "llo World"
        );
    }

    #[test]
    fn changes_keep_what_they_do_not_name() {
        let style = TextStyle::default();
        assert!(TextStyleChanges::default().is_empty());
        assert_eq!(TextStyleChanges::default().applied_to(&style), style);
        let bold = TextStyleChanges {
            is_bold: Some(true),
            ..TextStyleChanges::default()
        }
        .applied_to(&style);
        assert!(bold.is_bold);
        assert_eq!(
            TextStyle {
                is_bold: false,
                ..bold
            },
            style
        );
    }

    #[test]
    fn an_effect_turned_on_gets_defaults_for_the_new_size() {
        let style = TextStyle::default();
        let changed = TextStyleChanges {
            font_size_in_pixels: Some(200.0),
            outline: Some(EffectChange::Set(OutlineChanges {
                color: Some(Color::from_rgb(255, 0, 0)),
                width_in_pixels: None,
            })),
            glow: Some(EffectChange::Set(GlowChanges::default())),
            ..TextStyleChanges::default()
        }
        .applied_to(&style);
        let outline = changed.outline.unwrap();
        assert_eq!(outline.color, Color::from_rgb(255, 0, 0));
        assert_eq!(outline.width_in_pixels, 12.0);
        let glow = changed.glow.unwrap();
        assert_eq!(
            glow.color, style.color,
            "a new glow takes the letters' colour"
        );
        assert_eq!(glow.radius_in_pixels, 50.0);

        let removed = TextStyleChanges {
            outline: Some(EffectChange::Remove),
            glow: Some(EffectChange::Set(GlowChanges {
                strength: Some(0.2),
                ..GlowChanges::default()
            })),
            ..TextStyleChanges::default()
        }
        .applied_to(&changed);
        assert_eq!(removed.outline, None);
        assert_eq!(removed.glow.unwrap().strength, 0.2);
        assert_eq!(removed.glow.unwrap().radius_in_pixels, 50.0, "kept");
    }

    #[test]
    fn a_preset_keeps_the_titles_size_and_alignment_and_scales_its_lengths() {
        let neon = built_in_preset_named("NEON").unwrap();
        let title = TextStyle {
            font_size_in_pixels: 50.0,
            alignment: TextAlignment::Left,
            ..TextStyle::default()
        };
        let styled = neon.applied_to(&title);
        assert_eq!(styled.font_size_in_pixels, 50.0);
        assert_eq!(styled.alignment, TextAlignment::Left);
        assert!(styled.is_bold);
        assert_eq!(styled.glow.unwrap().radius_in_pixels, 14.0);
        assert_eq!(styled.color, neon.style.color);
    }

    #[test]
    fn built_in_names_are_unique_and_reserved() {
        let presets = built_in_title_style_presets();
        assert!(presets.len() >= 5);
        for (index, preset) in presets.iter().enumerate() {
            assert!(preset.is_built_in());
            assert!(
                presets[index + 1..]
                    .iter()
                    .all(|other| other.name != preset.name)
            );
            assert!(find_preset_name_problem(&preset.name.to_uppercase()).is_some());
        }
        assert_eq!(find_preset_name_problem("My brand"), None);
        assert!(find_preset_name_problem("  ").is_some());
        assert!(find_preset_name_problem(&"x".repeat(61)).is_some());
    }

    #[test]
    fn scaling_a_style_scales_every_length() {
        let style = TextStyle {
            letter_spacing_in_pixels: 4.0,
            ..built_in_preset_named("pop").unwrap().style
        };
        let doubled = style.scaled_by(2.0);
        assert_eq!(doubled.font_size_in_pixels, 200.0);
        assert_eq!(doubled.letter_spacing_in_pixels, 8.0);
        assert_eq!(doubled.outline.unwrap().width_in_pixels, 10.0);
        assert_eq!(doubled.shadow.unwrap().offset_x_in_pixels, 14.0);
        assert_eq!(doubled.line_spacing, style.line_spacing);
    }
}

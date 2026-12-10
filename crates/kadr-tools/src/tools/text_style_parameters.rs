//! The `style` object of `add_text` and `edit_text` (bold, italic, case,
//! spacing, outline, shadow, glow, background box), and the shadow and glow
//! objects subtitle tracks share with titles.
//!
//! The object is nested rather than flattened into the tool's parameters:
//! `serde`'s `flatten` does not work with `deny_unknown_fields`, which reports
//! a misspelt argument to Claude.

use kadr_core::color::Color;
use kadr_core::text_style::{
    BackgroundChanges, EffectChange, GlowChanges, LetterCase, OutlineChanges, ShadowChanges,
    TextStyleChanges,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::output::ToolError;
use crate::tools::common::parse_color;

/// How a title looks beyond its font, size, colour and alignment. Omitted
/// values are unchanged.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TitleStyleParameters {
    /// Bold letters: the font's bold face, or thickened letters when it has none (get_clip says which).
    bold: Option<bool>,
    /// Slanted letters: the font's italic face, or slanted letters when it has none (get_clip says which).
    italic: Option<bool>,
    /// A line under the words.
    underline: Option<bool>,
    /// How the letters are shown; the words stay as typed: "as_typed" (default), "uppercase", "lowercase" or "title_case".
    case: Option<CaseParameter>,
    /// Extra space between letters, in canvas pixels (negative tightens). Default 0.
    letter_spacing_in_pixels: Option<f32>,
    /// Distance between lines, as a multiple of the usual one (0.5 to 4). Default 1.
    line_spacing: Option<f32>,
    /// A line around every letter.
    outline: Option<OutlineParameters>,
    /// A shadow under the letters.
    shadow: Option<ShadowParameters>,
    /// A soft light around the letters.
    glow: Option<GlowParameters>,
    /// A box behind the lines.
    background: Option<BackgroundParameters>,
}

/// How the letters of a text are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CaseParameter {
    /// As typed.
    AsTyped,
    /// IN CAPITALS.
    Uppercase,
    /// in small letters.
    Lowercase,
    /// Every Word Capitalised.
    TitleCase,
}

impl From<CaseParameter> for LetterCase {
    fn from(case: CaseParameter) -> Self {
        match case {
            CaseParameter::AsTyped => LetterCase::AsTyped,
            CaseParameter::Uppercase => LetterCase::Uppercase,
            CaseParameter::Lowercase => LetterCase::Lowercase,
            CaseParameter::TitleCase => LetterCase::TitleCase,
        }
    }
}

/// An outline. {"enabled": false} removes it; any other value turns it on, with defaults suited to the font size for what is left out.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutlineParameters {
    /// false removes the outline.
    enabled: Option<bool>,
    /// "#RRGGBB" or "#RRGGBBAA". Default black.
    color: Option<String>,
    /// How far it reaches beyond the letters, in canvas pixels (0.1 to 200). Default 6 % of the font size.
    width_in_pixels: Option<f32>,
}

/// A shadow. {"enabled": false} removes it; any other value turns it on, with defaults suited to the font size for what is left out.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShadowParameters {
    /// false removes the shadow.
    enabled: Option<bool>,
    /// "#RRGGBB" or "#RRGGBBAA". Default 60 % opaque black ("#00000099").
    color: Option<String>,
    /// How far right it falls, in canvas pixels (negative: left). Default 0.
    offset_x_in_pixels: Option<f32>,
    /// How far down it falls, in canvas pixels (negative: up). Default 4 % of the font size.
    offset_y_in_pixels: Option<f32>,
    /// How far its edge spreads, in canvas pixels (0 = a hard shadow, up to 500). Default 8 % of the font size.
    softness_in_pixels: Option<f32>,
}

/// A glow. {"enabled": false} removes it; any other value turns it on, with defaults suited to the font size for what is left out.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GlowParameters {
    /// false removes the glow.
    enabled: Option<bool>,
    /// "#RRGGBB" or "#RRGGBBAA". Default: the letters' colour.
    color: Option<String>,
    /// How far the light reaches, in canvas pixels (0.5 to 500). Default 25 % of the font size.
    radius_in_pixels: Option<f32>,
    /// How bright it is, 0 to 1. Default 0.6.
    strength: Option<f32>,
}

/// A box behind the lines. {"enabled": false} removes it; any other value turns it on, with defaults suited to the font size for what is left out.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct BackgroundParameters {
    /// false removes the box.
    enabled: Option<bool>,
    /// "#RRGGBB" or "#RRGGBBAA". Default 60 % opaque black ("#00000099").
    color: Option<String>,
    /// Space between the letters and the box's edge, in canvas pixels (0 to 1000). Default 25 % of the font size.
    padding_in_pixels: Option<f32>,
    /// Radius of its corners, in canvas pixels (0 = square, up to 1000). Default 15 % of the font size.
    corner_radius_in_pixels: Option<f32>,
}

impl TitleStyleParameters {
    /// These parameters added to `changes` (which holds the top-level font,
    /// size, colour and alignment).
    pub(crate) fn add_to(&self, changes: &mut TextStyleChanges) -> Result<(), ToolError> {
        changes.is_bold = self.bold;
        changes.is_italic = self.italic;
        changes.is_underlined = self.underline;
        changes.letter_case = self.case.map(LetterCase::from);
        changes.letter_spacing_in_pixels = self.letter_spacing_in_pixels;
        changes.line_spacing = self.line_spacing;
        changes.outline = self.outline.as_ref().map(outline_change).transpose()?;
        changes.shadow = self
            .shadow
            .as_ref()
            .map(|shadow| shadow_change("style.shadow", shadow))
            .transpose()?;
        changes.glow = self
            .glow
            .as_ref()
            .map(|glow| glow_change("style.glow", glow))
            .transpose()?;
        changes.background = self
            .background
            .as_ref()
            .map(background_change)
            .transpose()?;
        Ok(())
    }
}

/// `EffectChange::Remove` for `"enabled": false` (with nothing else), or the
/// settings built by `settings`.
fn effect_change<Settings>(
    name: &str,
    enabled: Option<bool>,
    has_settings: bool,
    settings: impl FnOnce() -> Result<Settings, ToolError>,
) -> Result<EffectChange<Settings>, ToolError> {
    if enabled == Some(false) {
        if has_settings {
            return Err(ToolError::new(format!(
                "{name}: \"enabled\": false removes it, so give no other setting with it"
            )));
        }
        return Ok(EffectChange::Remove);
    }
    Ok(EffectChange::Set(settings()?))
}

fn optional_color(field: &str, text: Option<&String>) -> Result<Option<Color>, ToolError> {
    text.map(|text| parse_color(field, text)).transpose()
}

fn outline_change(outline: &OutlineParameters) -> Result<EffectChange<OutlineChanges>, ToolError> {
    let has_settings = outline.color.is_some() || outline.width_in_pixels.is_some();
    effect_change("style.outline", outline.enabled, has_settings, || {
        Ok(OutlineChanges {
            color: optional_color("style.outline.color", outline.color.as_ref())?,
            width_in_pixels: outline.width_in_pixels,
        })
    })
}

/// The change a shadow object asks for; `name` is where it was given, for
/// error messages.
pub(crate) fn shadow_change(
    name: &str,
    shadow: &ShadowParameters,
) -> Result<EffectChange<ShadowChanges>, ToolError> {
    let has_settings = shadow.color.is_some()
        || shadow.offset_x_in_pixels.is_some()
        || shadow.offset_y_in_pixels.is_some()
        || shadow.softness_in_pixels.is_some();
    effect_change(name, shadow.enabled, has_settings, || {
        Ok(ShadowChanges {
            color: optional_color(&format!("{name}.color"), shadow.color.as_ref())?,
            offset_x_in_pixels: shadow.offset_x_in_pixels,
            offset_y_in_pixels: shadow.offset_y_in_pixels,
            softness_in_pixels: shadow.softness_in_pixels,
        })
    })
}

/// The change a glow object asks for; `name` is where it was given, for
/// error messages.
pub(crate) fn glow_change(
    name: &str,
    glow: &GlowParameters,
) -> Result<EffectChange<GlowChanges>, ToolError> {
    let has_settings =
        glow.color.is_some() || glow.radius_in_pixels.is_some() || glow.strength.is_some();
    effect_change(name, glow.enabled, has_settings, || {
        Ok(GlowChanges {
            color: optional_color(&format!("{name}.color"), glow.color.as_ref())?,
            radius_in_pixels: glow.radius_in_pixels,
            strength: glow.strength,
        })
    })
}

fn background_change(
    background: &BackgroundParameters,
) -> Result<EffectChange<BackgroundChanges>, ToolError> {
    let has_settings = background.color.is_some()
        || background.padding_in_pixels.is_some()
        || background.corner_radius_in_pixels.is_some();
    effect_change("style.background", background.enabled, has_settings, || {
        Ok(BackgroundChanges {
            color: optional_color("style.background.color", background.color.as_ref())?,
            padding_in_pixels: background.padding_in_pixels,
            corner_radius_in_pixels: background.corner_radius_in_pixels,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::clip::TextStyle;

    fn parsed(json: &str) -> Result<TitleStyleParameters, serde_json::Error> {
        serde_json::from_str(json)
    }

    #[test]
    fn a_style_object_becomes_the_same_changes_the_app_makes() {
        let parameters = parsed(
            r##"{ "bold": true, "case": "title_case", "letter_spacing_in_pixels": 3,
                 "outline": { "width_in_pixels": 4 }, "glow": {},
                 "shadow": { "enabled": false }, "background": { "color": "#FF000080" } }"##,
        )
        .unwrap();
        let mut changes = TextStyleChanges::default();
        parameters.add_to(&mut changes).unwrap();

        let style = changes.applied_to(&TextStyle {
            shadow: Some(kadr_core::text_style::TextShadow::default_for_font_size(
                80.0,
            )),
            ..TextStyle::default()
        });
        assert!(style.is_bold);
        assert_eq!(style.letter_case, LetterCase::TitleCase);
        assert_eq!(style.letter_spacing_in_pixels, 3.0);
        assert_eq!(style.outline.unwrap().width_in_pixels, 4.0);
        assert_eq!(style.outline.unwrap().color, Color::BLACK);
        assert!(style.glow.is_some(), "an empty object turns the glow on");
        assert_eq!(style.shadow, None);
        assert_eq!(
            style.background.unwrap().color,
            Color {
                red: 255,
                green: 0,
                blue: 0,
                alpha: 128
            }
        );
    }

    #[test]
    fn misspelt_settings_and_contradictions_are_reported() {
        assert!(parsed(r#"{ "outline": { "widht": 4 } }"#).is_err());
        assert!(parsed(r#"{ "upper_case": true }"#).is_err());
        assert!(parsed(r#"{ "case": "UPPER" }"#).is_err());

        let removing_with_settings =
            parsed(r##"{ "shadow": { "enabled": false, "color": "#000000" } }"##).unwrap();
        let error = removing_with_settings
            .add_to(&mut TextStyleChanges::default())
            .unwrap_err();
        assert!(error.to_string().contains("style.shadow"), "{error}");

        let bad_color = parsed(r#"{ "glow": { "color": "blue" } }"#).unwrap();
        let error = bad_color
            .add_to(&mut TextStyleChanges::default())
            .unwrap_err();
        assert!(error.to_string().contains("style.glow.color"), "{error}");
    }
}

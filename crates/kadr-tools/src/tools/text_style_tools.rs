//! Title style tools: the named looks `add_text` and `edit_text` take as
//! `preset` (decision record 0091), the ready-made moving titles they take as
//! `template`, and Kadr's fonts (decision record 0155).

use kadr_core::text_style::{TitleStylePreset, built_in_title_style_presets};
use kadr_engine::fonts::{FontCategory, bundled_fonts};
use kadr_engine::text_templates::{TextTemplate, text_templates};
use kadr_engine::title_style_presets::load_saved_title_style_presets;
use serde::Serialize;

use crate::catalog::{NoParameters, ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::toolbox::ToolCall;
use crate::views::TextStyleView;

/// The title style tools.
pub(crate) fn text_style_tools() -> Vec<ToolEntry> {
    vec![declare_tool(
        "list_title_styles",
        "List the title styles",
        LIST_TITLE_STYLES_DESCRIPTION,
        ToolEffect::ReadsOnly,
        list_title_styles,
    )]
}

const LIST_TITLE_STYLES_DESCRIPTION: &str = "\
Lists what titles can look like. Templates: ready-made moving titles (font, size, look, place, \
entry, loop and exit animations); give a name as \"template\" to add_text or edit_text. Styles: \
named looks (presets), Kadr's own then those the user saved in the app; give a name as \
\"preset\": the text takes the look (font, colour, bold, case, spacing, outline, shadow, glow, \
box) and keeps its own size and alignment, the lengths scaled to that size; a style the user \
saved from a moving title brings its animations too. Fonts: the families that are part of Kadr, \
by category, for \"font_family\". Pick one template or style and one font for a whole video: \
titles that match look better than many different ones.";

/// One preset, for Claude.
#[derive(Debug, Serialize)]
struct TitleStylePresetView {
    name: String,
    built_in: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'static str>,
    /// The whole look, for a saved one: Kadr's own have a description.
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<TextStyleView>,
    /// Whether it brings animations.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    moves: bool,
}

impl TitleStylePresetView {
    fn of(preset: &TitleStylePreset, built_in: bool) -> Self {
        Self {
            name: preset.name.clone(),
            built_in,
            description: built_in
                .then(|| built_in_style_description(&preset.name))
                .flatten(),
            style: (!built_in).then(|| TextStyleView::of(&preset.style)),
            moves: preset.animations.is_some(),
        }
    }
}

/// What a built-in look is, to help Claude choose one.
fn built_in_style_description(name: &str) -> Option<&'static str> {
    Some(match name {
        "soft_shadow" => "white letters with a soft shadow: readable on most videos",
        "bold_outline" => "bold white letters with a thick black outline: readable on anything",
        "caption_box" => "white letters on a rounded, partly transparent black box",
        "highlight" => "bold dark letters on a bright yellow box, like a highlighter",
        "neon" => "bold pale letters with a strong cyan glow: for dark videos",
        "cinematic" => "spaced-out capitals with a faint soft shadow: film titles",
        "pop" => "bold yellow letters, dark outline and a hard offset shadow: lively, playful",
        "sticker" => "round red letters with a thick white edge, like a cut-out sticker",
        "comic" => "yellow comic-book letters, black outline, hard red shadow",
        "breaking" => "tall white capitals on a red strip: news, alerts",
        "hollow" => "wide capitals drawn by their white outline only: the video shows through",
        "riso_print" => "heavy coral letters with a blue misprint behind them",
        "marker" => "white letters written with a thick marker",
        "pill" => "dark letters on a white capsule: buttons, short labels",
        "neon_sign" => "striped tube letters with a pink glow: a neon sign, for dark videos",
        "neon_script" => "joined handwriting with an orange glow: for dark videos",
        "diner" => "cream brush script with a red outline and a deep shadow: a 50s diner",
        "western" => "golden slab capitals with a brown outline: a western poster",
        "terminal" => "green pixel letters that glow: an old computer screen",
        "typewriter" => "typed letters on a strip of cream paper",
        "editorial" => "cream italic serif letters: a magazine",
        "gold" => "spaced-out golden Roman capitals: luxury, ceremonies",
        "signature" => "thin cream calligraphy: weddings, signatures",
        _ => return None,
    })
}

/// One template, for Claude.
#[derive(Debug, Serialize)]
struct TextTemplateView {
    name: &'static str,
    category: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'static str>,
}

impl TextTemplateView {
    fn of(template: &TextTemplate) -> Self {
        Self {
            name: template.id,
            category: template.category.id(),
            description: template_description(template.id),
        }
    }
}

/// What a template looks like and does, to help Claude choose one.
fn template_description(name: &str) -> Option<&'static str> {
    Some(match name {
        "bold_caption" => "bold white, black outline, below the middle; the words pop up in turn",
        "punch_word" => "huge yellow capitals that stamp onto the screen: one or two words",
        "coral_tag" => "white on a coral rounded box; the words slide in with a bounce",
        "night_neon" => "pink neon handwriting that flickers on, then glows: dark videos",
        "soft_focus" => "large tight white letters that come into focus one by one",
        "big_headline" => "huge tall white capitals; each line rises out of a hidden edge",
        "wide_cinema" => "small, very spaced-out white capitals that spread slowly: film titles",
        "name_strip" => "bold dark letters on a white strip, low on the screen: names, places",
        "chapter" => "underlined capitals rising letter by letter: parts of a video",
        "impact" => "heavy white capitals that land and pulse on the beat",
        "handwritten_note" => "quick white handwriting, written letter by letter",
        "travel_diary" => "tall thin hand-drawn capitals whose letters fall into place",
        "day_marker" => "yellow marker near the top, uncovered from the left: \"Day 1\"",
        "soft_diary" => "small cream serif letters low on the screen that drift: thoughts",
        "weekend_script" => "bold white joined handwriting, uncovered as if written",
        "follow_pill" => "dark letters on a white capsule that pulses: calls to action",
        "question_box" => "white on a blue rounded box near the top: questions, answers",
        "price_tag" => "wide dark capitals on a lime box that wobbles: prices, offers",
        "breaking_news" => "white capitals on a red strip sliding in from the right",
        "wedding_script" => "large cream calligraphy written across, then floating",
        "fashion_cover" => "large white italic serif letters coming into focus one by one",
        "museum" => "spaced-out golden Roman capitals appearing in no order",
        "magazine" => "large white serif letters with tight lines rising into view",
        "premiere" => "heavy pale-pink serif letters closing up into place",
        "video_tape" => "pixel capitals with a red ghost near the top that flicker: old tapes",
        "diner_sign" => "cream brush script, red outline, swinging like a hanging sign",
        "typewriter_page" => "typed on a strip of paper, letter by letter with a cursor",
        "disco_lights" => "striped tube letters with an orange glow that breathes",
        "sunset_groove" => "round orange 70s letters that turn in, then wave",
        "comic_bang" => "yellow comic-book letters that spin in and shake: jokes, shocks",
        "jelly_bean" => "round pink letters that bounce in and wobble",
        "rainbow_wave" => "white letters that wave in and drift through every colour",
        "balloon" => "round white letters with a blue outline that bounce one by one",
        _ => return None,
    })
}

/// Kadr's fonts of one category.
#[derive(Debug, Serialize)]
struct FontCategoryView {
    category: &'static str,
    families: Vec<&'static str>,
}

/// Every font of Kadr under its main category, so that none is listed twice.
fn fonts_by_category() -> Vec<FontCategoryView> {
    FontCategory::ALL
        .into_iter()
        .map(|category| FontCategoryView {
            category: category.id(),
            families: bundled_fonts()
                .filter(|font| font.categories.first() == Some(&category))
                .map(|font| font.family)
                .collect(),
        })
        .collect()
}

/// The answer's details.
#[derive(Debug, Serialize)]
struct TitleStylesView {
    templates: Vec<TextTemplateView>,
    styles: Vec<TitleStylePresetView>,
    fonts: Vec<FontCategoryView>,
}

fn list_title_styles(
    toolbox: &mut ToolCall<'_>,
    _parameters: NoParameters,
) -> Result<ToolOutput, ToolError> {
    let mut styles: Vec<TitleStylePresetView> = built_in_title_style_presets()
        .iter()
        .map(|preset| TitleStylePresetView::of(preset, true))
        .collect();
    let built_in_count = styles.len();
    let mut notes = Vec::new();
    match toolbox.title_style_presets_file() {
        None => notes.push(
            "Styles the user saves in the Kadr app are not available here (no settings file)."
                .to_string(),
        ),
        Some(file_path) => match load_saved_title_style_presets(file_path) {
            Ok(saved) => {
                styles.extend(
                    saved
                        .presets
                        .iter()
                        .map(|preset| TitleStylePresetView::of(preset, false)),
                );
                if saved.unreadable_count > 0 {
                    notes.push(format!(
                        "{} saved styles were made by a newer version of Kadr and are left out.",
                        saved.unreadable_count
                    ));
                }
            }
            Err(error) => notes.push(format!("The user's saved styles are left out: {error}.")),
        },
    }
    let saved_count = styles.len() - built_in_count;
    let templates: Vec<TextTemplateView> =
        text_templates().iter().map(TextTemplateView::of).collect();
    let mut message = format!(
        "{} templates (\"template\" in add_text and edit_text), {built_in_count} built-in title \
         styles and {saved_count} saved by the user (\"preset\").",
        templates.len()
    );
    for note in notes {
        message.push(' ');
        message.push_str(&note);
    }
    Ok(ToolOutput::message_with_details(
        message,
        &TitleStylesView {
            templates,
            styles,
            fonts: fonts_by_category(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_kadr_brings_is_described() {
        for preset in built_in_title_style_presets() {
            assert!(
                built_in_style_description(&preset.name).is_some(),
                "{}",
                preset.name
            );
        }
        for template in text_templates() {
            assert!(
                template_description(template.id).is_some(),
                "{}",
                template.id
            );
        }
        let listed: usize = fonts_by_category()
            .iter()
            .map(|category| category.families.len())
            .sum();
        assert_eq!(listed, bundled_fonts().count());
    }
}

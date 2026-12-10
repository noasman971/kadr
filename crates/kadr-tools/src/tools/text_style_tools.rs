//! Title style tools: the named looks `add_text` and `edit_text` take as
//! `preset` (decision record 0091).

use kadr_core::text_style::{TitleStylePreset, built_in_title_style_presets};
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
Lists the named title looks (presets): Kadr's built-in ones, then those the user saved in the \
app. Give a name as \"preset\" to add_text or edit_text: the text takes its look (font, colour, \
bold, case, spacing, outline, shadow, glow, box) and keeps its own size and alignment, the \
preset's lengths scaled to that size. Each style is shown at the size it was made for.";

/// One preset, for Claude.
#[derive(Debug, Serialize)]
struct TitleStylePresetView {
    name: String,
    built_in: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'static str>,
    style: TextStyleView,
}

impl TitleStylePresetView {
    fn of(preset: &TitleStylePreset, built_in: bool) -> Self {
        Self {
            name: preset.name.clone(),
            built_in,
            description: built_in
                .then(|| built_in_style_description(&preset.name))
                .flatten(),
            style: TextStyleView::of(&preset.style),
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
        _ => return None,
    })
}

/// The answer's details.
#[derive(Debug, Serialize)]
struct TitleStylesView {
    styles: Vec<TitleStylePresetView>,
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
    let mut message = format!(
        "{built_in_count} built-in title styles and {saved_count} saved by the user. Give a name \
         as \"preset\" to add_text or edit_text."
    );
    for note in notes {
        message.push(' ');
        message.push_str(&note);
    }
    Ok(ToolOutput::message_with_details(
        message,
        &TitleStylesView { styles },
    ))
}

//! Commands for a title's look: what the title tools offer (text templates,
//! letterings, animations, fonts, and the looks the user saved, decision
//! records 0091 and 0155), and what the computer's fonts have (docs/ux.md,
//! "Style a title"). The work is `kadr-app-backend`'s `text_library`, shared
//! with the phone.
//!
//! Saved looks live in `title-style-presets.json` in the app's configuration
//! folder, where `kadr-mcp` finds them too. Every command reads the file again:
//! Claude may have changed nothing there, but another Kadr window may have.

use std::path::PathBuf;

use kadr_core::ids::ClipId;
use kadr_engine::fonts::{font_face_support, installed_font_families};
use kadr_engine::title_style_presets::TITLE_STYLE_PRESETS_FILE_NAME;
use serde::Serialize;
use tauri::State;
use tauri::ipc::Response;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::editing_commands::EditResponse;
use crate::editing::apply_title_style_preset;
use crate::text_library::{
    SavedTitleStyleResponse, TextLibraryView, TextTileRequest, TitleStylesView, delete_saved_look,
    draw_text_tiles, save_look_of_title, text_library, title_style_named, title_styles,
};

/// Which faces a font has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontFacesView {
    /// Whether the family is on this computer (another font is drawn instead).
    pub is_installed: bool,
    /// Whether bold is the font's own face (else Kadr thickens the letters).
    pub has_bold_face: bool,
    /// Whether italic is the font's own face (else Kadr slants the letters).
    pub has_italic_face: bool,
}

fn presets_file(state: &AppState) -> PathBuf {
    state
        .configuration_folder
        .join(TITLE_STYLE_PRESETS_FILE_NAME)
}

/// Everything the title tools offer.
#[tauri::command]
pub async fn get_text_library(state: State<'_, AppState>) -> CommandResult<TextLibraryView> {
    Ok(text_library(Some(&presets_file(&state))))
}

/// The moving tiles of the title tools' lists, in one binary message (see
/// `binary_messages.rs`).
#[tauri::command]
pub async fn get_text_tiles(
    state: State<'_, AppState>,
    requests: Vec<TextTileRequest>,
) -> CommandResult<Response> {
    let file_path = presets_file(&state);
    let message =
        tauri::async_runtime::spawn_blocking(move || draw_text_tiles(&requests, Some(&file_path)))
            .await
            .map_err(CommandError::internal)??;
    Ok(Response::new(message))
}

/// The font families of this computer that Kadr does not bring itself, sorted
/// by name. The first question reads the computer's fonts, so it runs in the
/// background.
#[tauri::command]
pub async fn list_installed_fonts() -> CommandResult<Vec<String>> {
    tauri::async_runtime::spawn_blocking(installed_font_families)
        .await
        .map_err(CommandError::internal)
}

/// The named looks on offer.
#[tauri::command]
pub async fn list_title_styles(state: State<'_, AppState>) -> CommandResult<TitleStylesView> {
    Ok(title_styles(Some(&presets_file(&state))))
}

/// Gives the title `clip_id` the look `name` (keeping its words, size and
/// alignment), and its animations when it was saved with some, as one undo
/// step, in the project of `opening_identity` only.
#[tauri::command]
pub async fn apply_title_style(
    state: State<'_, AppState>,
    clip_id: ClipId,
    name: String,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    let preset = title_style_named(&name, Some(&presets_file(&state)))?;
    state.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        let outcome =
            open_project.edit(|session, _| apply_title_style_preset(session, clip_id, &preset))?;
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })
}

/// Saves the look and the animations of the title `clip_id` (as the project
/// has it now) under `name`, replacing the saved look of that name.
#[tauri::command]
pub async fn save_title_style(
    state: State<'_, AppState>,
    clip_id: ClipId,
    name: String,
    opening_identity: Option<u64>,
) -> CommandResult<SavedTitleStyleResponse> {
    let project = state.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        Ok(open_project.snapshot())
    })?;
    save_look_of_title(&presets_file(&state), &project, clip_id, &name)
}

/// Deletes the saved look `name`.
#[tauri::command]
pub async fn delete_title_style(
    state: State<'_, AppState>,
    name: String,
) -> CommandResult<TitleStylesView> {
    delete_saved_look(&presets_file(&state), &name)
}

/// Which faces the font `family` has. The first question about a font Kadr
/// does not bring reads the computer's fonts, so it runs in the background.
#[tauri::command]
pub async fn font_faces(family: String) -> CommandResult<FontFacesView> {
    let support = tauri::async_runtime::spawn_blocking(move || font_face_support(&family))
        .await
        .map_err(CommandError::internal)?;
    Ok(FontFacesView {
        is_installed: support.is_installed,
        has_bold_face: support.has_bold_face,
        has_italic_face: support.has_italic_face,
    })
}

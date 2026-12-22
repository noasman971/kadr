//! The text sheet's commands (decision record 0155): what it offers (templates,
//! fonts, letterings, animations, the looks saved on this phone), the small
//! moving pictures that show them, and the saved looks themselves.
//!
//! The lists and the pictures are the ones both apps share
//! ([`kadr_app_backend::text_library`]); the phone's saved looks are in its own
//! file ([`crate::app_folders::AppFolders::title_styles_file`]). Templates,
//! letterings, fonts and animations are ordinary edits (`apply_edit`), so a
//! finger can try them; only a saved look needs a command of its own.

use kadr_app_backend::command_error::CommandResult;
use kadr_app_backend::editing::{EditResponse, apply_title_style_preset};
use kadr_app_backend::text_library::{
    SavedTitleStyleResponse, TextLibraryView, TextTileRequest, TitleStylesView, delete_saved_look,
    draw_text_tiles, save_look_of_title, text_library, title_style_named,
};
use kadr_core::ids::ClipId;
use tauri::State;
use tauri::ipc::Response;

use crate::app_state::MobileState;
use crate::editor_commands::run_blocking;

/// Everything the text sheet offers, with the looks saved on this phone.
#[tauri::command]
pub async fn get_text_library(state: State<'_, MobileState>) -> CommandResult<TextLibraryView> {
    let presets_file = state.folders.title_styles_file();
    run_blocking(move || Ok(text_library(Some(&presets_file)))).await
}

/// The pictures `requests` ask for, one after another in one binary message
/// (`draw_text_tiles`): the sheet asks for the tiles on the screen together.
#[tauri::command]
pub async fn get_text_tiles(
    state: State<'_, MobileState>,
    requests: Vec<TextTileRequest>,
) -> CommandResult<Response> {
    let presets_file = state.folders.title_styles_file();
    let pictures = run_blocking(move || draw_text_tiles(&requests, Some(&presets_file))).await?;
    Ok(Response::new(pictures))
}

/// Gives title `clip_id` the look `name`, one of Kadr's letterings or one saved
/// on this phone (keeping its words, size and alignment), as one undo step, in
/// the project of `opening_identity` only.
#[tauri::command]
pub async fn apply_title_style(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    name: String,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    let preset = title_style_named(&name, Some(&state.folders.title_styles_file()))?;
    state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        let outcome =
            open_project.edit(|session, _| apply_title_style_preset(session, clip_id, &preset))?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })
}

/// Saves the look and the animations title `clip_id` has now under `name`,
/// replacing the saved look of that name; the project does not change.
#[tauri::command]
pub async fn save_title_style(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    name: String,
    opening_identity: Option<u64>,
) -> CommandResult<SavedTitleStyleResponse> {
    let project = state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        Ok(open_project.snapshot())
    })?;
    let presets_file = state.folders.title_styles_file();
    run_blocking(move || save_look_of_title(&presets_file, &project, clip_id, &name)).await
}

/// Deletes the look saved as `name` on this phone.
#[tauri::command]
pub async fn delete_title_style(
    state: State<'_, MobileState>,
    name: String,
) -> CommandResult<TitleStylesView> {
    let presets_file = state.folders.title_styles_file();
    run_blocking(move || delete_saved_look(&presets_file, &name)).await
}

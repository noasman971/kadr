//! The title tool's commands (phase 9l, decision record 0150): where a title's
//! box is on the preview, so a finger moves or pinches it, and Kadr's built-in
//! looks. Adding a title and changing its words, colour, size, place and
//! animations are ordinary edits (`apply_edit`).
//!
//! The phone offers the built-in looks only: looks saved on a computer live in
//! that computer's settings (decision record 0091), not in projects.

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::editing::{EditResponse, apply_title_style_preset};
use kadr_app_backend::title_overlay::{TitleOverlay, title_overlay_at};
use kadr_core::ids::ClipId;
use kadr_core::text_style::built_in_preset_named;
use kadr_core::time::Timestamp;
use tauri::State;

use crate::app_state::MobileState;

/// Where title `clip_id`'s picture is on the canvas at `time_ticks`; `None`
/// when it does not show then.
#[tauri::command]
pub async fn get_title_overlay(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    time_ticks: u64,
) -> CommandResult<Option<TitleOverlay>> {
    let project = state
        .editor
        .with_open_project(|open_project| Ok(open_project.snapshot()))?;
    // Measuring the words lays them out: off the web view's thread.
    tauri::async_runtime::spawn_blocking(move || {
        title_overlay_at(&project, clip_id, Timestamp::from_ticks(time_ticks))
    })
    .await
    .map_err(CommandError::internal)?
}

/// Gives title `clip_id` the built-in look `name` (keeping its words, size and
/// alignment), as one undo step, in the project of `opening_identity` only.
#[tauri::command]
pub async fn apply_title_style(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    name: String,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    let preset = built_in_preset_named(&name).ok_or_else(|| {
        CommandError::new(
            ErrorCode::TitleStyleNotFound,
            format!("Kadr has no built-in look named \"{}\"", name.trim()),
        )
    })?;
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

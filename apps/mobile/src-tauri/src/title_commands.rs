//! Where a title's box is on the preview, so that a finger moves or pinches it
//! (phase 9l, decision record 0150). Adding a title and changing its words,
//! place and animations are ordinary edits (`apply_edit`); what its sheet
//! offers is in [`crate::text_commands`].

use kadr_app_backend::command_error::{CommandError, CommandResult};
use kadr_app_backend::title_overlay::{TitleOverlay, title_overlay_at};
use kadr_core::ids::ClipId;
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

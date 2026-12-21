//! The Sound sheet's automatic tools (phase 9q, decision record 0143): find a
//! clip's silences before they are cut out, and find its beats to keep them as
//! markers.
//!
//! The work is the desktop's (`kadr_app_backend::silence_search` and
//! `beat_jobs`): the sound is read from a snapshot of the project on a thread
//! of its own, so the editor stays usable meanwhile. Finding silences changes
//! nothing (cutting them is the `removeSilences` edit); beats are kept only if
//! the same opening is still open and the clip still plays the same file.
//! Opening, creating or closing a project stops both (`editor_commands.rs`).

use std::sync::Arc;

use kadr_app_backend::beat_jobs::{
    beat_analysis_of, check_found_beats_still_fit, find_beats, store_found_beats,
};
use kadr_app_backend::command_error::{CommandError, CommandResult};
use kadr_app_backend::project_view::ProjectView;
use kadr_app_backend::silence_search::{SilencePlanView, SilenceSearchSettings, search_silences};
use kadr_core::ids::ClipId;
use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::MobileState;

/// Finds what removing the silences of clip `clip_id` would cut, in the
/// project of `opening_identity` as it is now. Changes nothing. `on_progress`
/// receives the fraction analysed. A newer search, or
/// [`stop_silence_search`], ends this one with a `superseded` error.
#[tauri::command]
pub async fn find_clip_silences(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    settings: SilenceSearchSettings,
    opening_identity: Option<u64>,
    on_progress: Channel<f64>,
) -> CommandResult<SilencePlanView> {
    let (project, _) = state.editor.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let backend = Arc::clone(&state.backend);
    let ticket = state.silence_searches.start_new();
    tauri::async_runtime::spawn_blocking(move || {
        search_silences(
            &project,
            backend.as_ref(),
            clip_id,
            settings,
            &ticket,
            |fraction| {
                // The sheet may have closed meanwhile: nobody is listening then.
                let _ = on_progress.send(fraction);
            },
        )
    })
    .await
    .map_err(CommandError::internal)?
}

/// Stops looking for silences (the sheet closed, or a setting changed).
#[tauri::command]
pub async fn stop_silence_search(state: State<'_, MobileState>) -> CommandResult<()> {
    state.silence_searches.stop_all();
    Ok(())
}

/// Finds the beats of clip `clip_id` in the project of `opening_identity` as
/// it is now, then keeps them on the clip in one undo step. Refused when
/// another project was opened meanwhile, or the clip was removed or plays
/// another file. `on_progress` receives the fraction analysed. A newer
/// detection, or [`stop_beat_detection`], ends this one with a `superseded`
/// error.
#[tauri::command]
pub async fn detect_clip_beats(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    opening_identity: Option<u64>,
    on_progress: Channel<f64>,
) -> CommandResult<ProjectView> {
    let (project, opening) = state.editor.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let request = beat_analysis_of(&project, clip_id)?;
    let backend = Arc::clone(&state.backend);
    let ticket = state.beat_analyses.start_new();
    let found = tauri::async_runtime::spawn_blocking(move || {
        find_beats(request, opening, backend.as_ref(), &ticket, |fraction| {
            // The sheet may have closed meanwhile: nobody is listening then.
            let _ = on_progress.send(fraction);
        })
    })
    .await
    .map_err(CommandError::internal)??;
    state.editor.with_open_project(|open_project| {
        check_found_beats_still_fit(&found, &open_project.snapshot(), open_project.identity())?;
        open_project.edit(|session, _| store_found_beats(session, found))?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(open_project.view())
    })
}

/// Stops finding beats (the sheet closed, or the user stopped it).
#[tauri::command]
pub async fn stop_beat_detection(state: State<'_, MobileState>) -> CommandResult<()> {
    state.beat_analyses.stop_all();
    Ok(())
}

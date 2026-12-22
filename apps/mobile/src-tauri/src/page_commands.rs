//! What a page asks when it starts: usually nothing went on before it, but
//! Android can make the page again (some changes of the phone's settings do) or
//! end the app at any moment.
//!
//! - In the same run, the project being edited is shown again, with its export
//!   under way or just ended ([`start_page`]).
//! - After the app was ended, an export finished just before goes into the
//!   gallery ([`publish_waiting_exports`]), and files chosen in a picker
//!   meanwhile are said to be lost, since Android gives them to nobody.

use kadr_app_backend::command_error::CommandResult;
use kadr_app_backend::export_job::ExportEvent;
use kadr_app_backend::lock_shared;
use kadr_app_backend::project_view::ProjectView;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime, State};

use crate::app_state::MobileState;
use crate::editor_commands::run_blocking;
use crate::export_follow::ExportStanding;
use crate::gallery::PermissionQuestion;
use crate::report_log::log_text;

/// What went on before the page started.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageStart {
    /// The project being edited, when another page showed it.
    pub view: Option<ProjectView>,
    /// The export under way, or ended without a page to say so.
    pub export: Option<ExportStanding>,
    /// Whether files were being chosen or copied for a page that is gone: they
    /// were added nowhere.
    pub is_pick_lost: bool,
}

/// Takes up again what an earlier page was doing; `on_export_event` hears the
/// rest of its export. The analyses it had started stop: nothing would show how
/// they go.
#[tauri::command]
pub async fn start_page<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    on_export_event: Channel<ExportEvent>,
) -> CommandResult<PageStart> {
    let is_pick_lost = run_blocking(move || Ok(crate::media_picker::take_lost_pick(&app))).await?;
    let view = state
        .editor
        .lock()
        .as_ref()
        .map(|open_project| open_project.view());
    if view.is_some() {
        state.stop_timeline_pictures();
        state.stop_analyses();
    }
    let export = state.export_follower.take_up(move |event| {
        let _ = on_export_event.send(event);
    });
    Ok(PageStart {
        view,
        export,
        is_pick_lost,
    })
}

/// The page showed how the last export ended.
#[tauri::command]
pub async fn forget_export(state: State<'_, MobileState>) -> CommandResult<()> {
    state.export_follower.forget_ended();
    Ok(())
}

/// Moves into the gallery the exports that an earlier run of the app finished
/// but had no time to move; answers how many there were. One that cannot be
/// moved now waits for the next run.
#[tauri::command]
pub async fn publish_waiting_exports<R: Runtime>(app: AppHandle<R>) -> CommandResult<u32> {
    if !crate::gallery::has_gallery() {
        return Ok(0);
    }
    run_blocking(move || {
        let state = app.state::<MobileState>();
        let waiting = std::mem::take(&mut *lock_shared(&state.waiting_exports));
        let mut moved_count = 0;
        for export_path in waiting {
            let moved = state.gallery_moves.publish_once(&export_path, |path| {
                crate::gallery::publish_video(&app, path, PermissionQuestion::LeftForLater)
            });
            match moved {
                Ok(Some(_)) => moved_count += 1,
                // It stays in the app's folder, as Android 9's user chose.
                Ok(None) => {}
                Err(error) => log_text(&format!(
                    "{} still waits for the gallery: {}",
                    export_path.display(),
                    error.details
                )),
            }
        }
        Ok(moved_count)
    })
    .await
}

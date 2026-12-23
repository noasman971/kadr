//! The Tauri commands of the phase 9 trial (the measurement screen); the
//! editor's are in [`crate::editor_commands`]. Every command is `async` and does its
//! work off the interface's thread; frames are answered as raw bytes
//! ([`crate::timed_frame`]), never JSON.

use std::sync::mpsc::Receiver;

use kadr_core::media_asset::PictureSize;
use kadr_core::time::Timestamp;
use tauri::State;
use tauri::ipc::Response;

use crate::app_state::MobileState;
use crate::command_error::{CommandError, CommandResult};
use crate::preview_engine::OpenedVideo;
use crate::proxy_maker::{ProxyStatus, VideoPreparation};
use crate::report_log::{log_measurement_failure, log_measurement_summary};
use crate::timed_frame::RequestArrival;
use crate::trial_folder::TrialFolderListing;

/// Preview frames are never larger than 4K, whatever the interface asks.
const LARGEST_PREVIEW_SIDE_IN_PIXELS: u32 = 3840;
/// Nor smaller than this.
const SMALLEST_PREVIEW_SIDE_IN_PIXELS: u32 = 16;

/// The videos of the trial folder, and where the folder is.
#[tauri::command]
pub async fn list_trial_videos(state: State<'_, MobileState>) -> CommandResult<TrialFolderListing> {
    let folder = state.trial.clone();
    run_blocking(move || folder.list()).await
}

/// Opens the video called `name` as a one-clip project, replacing the open
/// one, and has its proxy found or made ([`proxy_status`]).
#[tauri::command]
pub async fn open_trial_video(
    state: State<'_, MobileState>,
    name: String,
) -> CommandResult<OpenedVideo> {
    let file_path = state.trial.video_path(&name)?;
    let opened = wait_for(state.engine.open_video(file_path.clone())).await?;
    state.proxies.make_only_proxies_of(&[file_path]);
    Ok(opened)
}

/// Where the proxy of the video called `name` stands (`null`: never opened).
#[tauri::command]
pub async fn proxy_status(
    state: State<'_, MobileState>,
    name: String,
) -> CommandResult<Option<ProxyStatus>> {
    let file_path = state.trial.video_path(&name)?;
    Ok(state.proxies.status_of(&file_path))
}

/// How far the proxies of the open project's videos are: the editor says so until
/// they are all made.
#[tauri::command]
pub async fn video_preparation(state: State<'_, MobileState>) -> CommandResult<VideoPreparation> {
    Ok(state.proxies.preparation())
}

/// Turns the preview's use of proxies on or off (to compare); they are still
/// made.
#[tauri::command]
pub async fn set_proxies_enabled(
    state: State<'_, MobileState>,
    enabled: bool,
) -> CommandResult<()> {
    state.proxies.set_enabled(enabled);
    Ok(())
}

/// The open project's preview frame at `time_ticks`, fitting
/// `max_width × max_height`, with the engine's timings (see
/// [`crate::timed_frame`]).
#[tauri::command]
pub async fn render_timed_preview_frame(
    state: State<'_, MobileState>,
    time_ticks: u64,
    max_width: u32,
    max_height: u32,
) -> CommandResult<Response> {
    let arrival = RequestArrival::now();
    let answer = state.engine.render_frame(
        Timestamp::from_ticks(time_ticks),
        PictureSize {
            width_in_pixels: bounded_side(max_width),
            height_in_pixels: bounded_side(max_height),
        },
        None,
        false,
        arrival,
    );
    wait_for(answer).await.map(Response::new)
}

/// The measurement a script asked for (the text of `measure-request.json`), if
/// any. It is taken: the next call answers `null`.
#[tauri::command]
pub async fn take_measurement_request(
    state: State<'_, MobileState>,
) -> CommandResult<Option<String>> {
    let folder = state.trial.clone();
    run_blocking(move || folder.take_measurement_request()).await
}

/// Saves a measurement report (JSON text made by the front end) as
/// `measurements/<report_name>.json`, logs `summary`, and returns the file's
/// path.
#[tauri::command]
pub async fn save_measurement_report(
    state: State<'_, MobileState>,
    report_name: String,
    report: String,
    summary: String,
) -> CommandResult<String> {
    let folder = state.trial.clone();
    run_blocking(move || {
        let path = folder.save_measurement_report(&report_name, &report)?;
        let path_text = path.display().to_string();
        log_measurement_summary(&path_text, &summary);
        Ok(path_text)
    })
    .await
}

/// Says that a measurement failed and why: in the system log, and, when the
/// report's name is known, as `measurements/<report_name>.failed`, whose path
/// it returns (a script waiting for the report stops waiting).
#[tauri::command]
pub async fn save_measurement_failure(
    state: State<'_, MobileState>,
    report_name: Option<String>,
    message: String,
) -> CommandResult<Option<String>> {
    let folder = state.trial.clone();
    run_blocking(move || {
        // Logged first: a name the folder refuses still leaves a trace.
        log_measurement_failure(report_name.as_deref(), &message);
        let Some(report_name) = report_name else {
            return Ok(None);
        };
        let path = folder.save_measurement_failure(&report_name, &message)?;
        Ok(Some(path.display().to_string()))
    })
    .await
}

/// `side_in_pixels` kept between the smallest and the largest preview side.
pub(crate) fn bounded_side(side_in_pixels: u32) -> u32 {
    side_in_pixels.clamp(
        SMALLEST_PREVIEW_SIDE_IN_PIXELS,
        LARGEST_PREVIEW_SIDE_IN_PIXELS,
    )
}

/// Runs file work on a blocking thread.
async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(CommandError::internal)?
}

/// Waits (off the interface's thread) for the preview thread's answer.
pub(crate) async fn wait_for<T: Send + 'static>(
    answer: Receiver<CommandResult<T>>,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(move || answer.recv())
        .await
        .map_err(CommandError::internal)?
        .map_err(|_| CommandError::internal("the preview thread did not answer"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_sizes_stay_between_16_pixels_and_4k() {
        assert_eq!(bounded_side(0), 16);
        assert_eq!(bounded_side(1_080), 1_080);
        assert_eq!(bounded_side(10_000), 3_840);
    }
}

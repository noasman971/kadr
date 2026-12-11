//! # kadr-mobile — the Kadr mobile app
//!
//! A Tauri 2 application for Android (iOS later): this crate is its Rust back
//! end, the Svelte front end lives in `apps/mobile/src/`. Today it is the
//! **phase 9 trial** (`docs/android.md`, "Tauri app (trial)"): it opens a video
//! as a one-clip project and sends the engine's preview frames to a touch
//! interface, with the timings needed to tell whether Tauri's web view is
//! smooth enough for Kadr on a phone.
//!
//! - [`trial_folder`]: the videos the app can open, the measurement a script
//!   asks for, the reports;
//! - [`preview_engine`]: the thread owning the media backend and the preview
//!   renderer;
//! - [`proxy_maker`]: the thread making the open video's proxy, which the
//!   preview reads for quick jumps (decision 0046);
//! - [`timed_frame`]: the byte layout of a preview frame and its timings;
//! - [`frame_protocol`]: the same frames from a URI scheme of the app's own,
//!   how the front end gets them by default (`invoke` stays measurable);
//! - [`report_log`]: measurement summaries in the system log;
//! - [`commands`]: the Tauri commands.
//!
//! The same app runs on the computer (FFmpeg instead of MediaCodec), to
//! compare and to work on the front end.

pub mod command_error;
pub mod commands;
pub mod frame_protocol;
pub mod preview_engine;
pub mod proxy_maker;
pub mod report_log;
pub mod timed_frame;
pub mod trial_folder;

use std::path::PathBuf;

use tauri::{App, Manager};

use crate::commands::TrialState;
use crate::preview_engine::PreviewEngine;
use crate::proxy_maker::ProxyMaker;
use crate::trial_folder::TrialFolder;

/// Names another trial folder on the computer (not used on Android).
pub const TRIAL_FOLDER_VARIABLE: &str = "KADR_MOBILE_TRIAL_FOLDER";
/// The trial folder's name in the app's local data folder on the computer.
const DESKTOP_TRIAL_FOLDER_NAME: &str = "trial";

/// Starts the app and returns when it closes. On Android, the system calls it
/// when the app's activity starts.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Err(error) = start() {
        report_log::log_text(&format!("Kadr could not start: {error}"));
    }
}

fn start() -> Result<(), tauri::Error> {
    tauri::Builder::default()
        .setup(|app| {
            let folder = TrialFolder::create(trial_folder_root(app)?)?;
            let proxies = ProxyMaker::start(folder.proxies_folder())?;
            app.manage(TrialState {
                engine: PreviewEngine::start(proxies.ready_proxies())?,
                folder,
                proxies,
            });
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol(
            frame_protocol::FRAME_PROTOCOL_SCHEME,
            frame_protocol::answer_frame_request,
        )
        .invoke_handler(tauri::generate_handler![
            commands::list_trial_videos,
            commands::open_trial_video,
            commands::render_timed_preview_frame,
            commands::proxy_status,
            commands::set_proxies_enabled,
            commands::take_measurement_request,
            commands::save_measurement_report,
            commands::save_measurement_failure,
        ])
        .run(tauri::generate_context!())
}

/// Where the trial folder is (see [`trial_folder`]).
fn trial_folder_root(app: &App) -> Result<PathBuf, tauri::Error> {
    if cfg!(target_os = "android") {
        return app.path().video_dir();
    }
    match std::env::var_os(TRIAL_FOLDER_VARIABLE) {
        Some(folder) if !folder.is_empty() => Ok(PathBuf::from(folder)),
        _ => Ok(app
            .path()
            .app_local_data_dir()?
            .join(DESKTOP_TRIAL_FOLDER_NAME)),
    }
}

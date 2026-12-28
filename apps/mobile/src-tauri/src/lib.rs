//! # kadr-mobile — the Kadr mobile app
//!
//! A Tauri 2 application for Android (iOS later): this crate is its Rust back
//! end, the Svelte front end lives in `apps/mobile/src/`. It is the **mobile
//! editor's first slice** (decision record 0047, `docs/android.md`, "Mobile
//! editor"): a project started from a phone video, cut on a touch timeline,
//! saved after every change and exported to an MP4 (or its sound to an MP3),
//! with the desktop's editing layer (`kadr_app_backend`), and automatic
//! subtitles recognised on the phone (decision record 0125). The **phase 9 trial** stays as its measurement
//! screen (`docs/android.md`, "Tauri app (trial)"): it opens a video as a
//! one-clip project and measures how the engine's preview frames reach the
//! web view.
//!
//! - [`app_folders`]: the projects, their videos and the exports;
//! - [`editor`] and [`editor_commands`]: the project being edited, through the
//!   shared editing layer, and the editor's Tauri commands, its sound while it
//!   plays included (decision record 0049);
//! - [`speech_commands`]: the automatic subtitles, with the speech models in
//!   the app's own folder, downloaded only once the user agreed;
//! - [`blur_commands`]: the blur tool, following a box drawn on the preview
//!   with a finger (decision record 0140);
//! - [`sound_tool_commands`]: the Sound sheet's silences and beats, and
//!   [`subtitle_file_commands`]: subtitles from an `.srt` file (decision
//!   record 0143);
//! - [`sound_search_commands`]: music and sound effects looked for on the
//!   internet, listened to and added at the playhead (decision record 0156), and
//!   the sound of a YouTube video from its link; [`video_pages`]: the videos'
//!   pages, read by the app itself on a phone (decision record 0162);
//! - [`loudness_commands`]: the Sound sheet's *Even out the loudness*
//!   (decision record 0142);
//! - [`title_commands`]: the title tool's box on the preview (decision record
//!   0150), and [`text_commands`]: what the text sheet offers, its moving
//!   pictures and the looks saved on the phone (decision record 0155);
//! - [`export_choices`]: the export sheet's resolution, frame rate, quality
//!   and codec, GIFs and still pictures (decision record 0152);
//! - [`picture_commands`]: the picture tool's stabilisation and colour looks
//!   from `.cube` files (phase 9n, decision record 0153);
//! - [`project_file_commands`]: projects renamed and deleted from the home
//!   screen (phase 9r, decision record 0144), and their covers there (decision
//!   record 0145);
//! - [`media_picker`]: videos from the phone's photo picker (decision 0048);
//! - [`gallery`]: exports moved into the phone's gallery and shared (decision
//!   0049);
//! - [`export_follow`] and [`page_commands`]: exports that reach the gallery
//!   even when Android makes the page again or closes the app, and what a page
//!   that starts takes up again;
//! - [`app_state`]: what the commands share, and what leaving a project or
//!   starting an export frees;
//! - [`thumbnail_requests`]: the timeline's thumbnails and the covers, waited for
//!   without holding a thread each;
//! - [`trial_folder`]: the videos the trial can open, the measurement a script
//!   asks for, the reports;
//! - [`preview_engine`]: the thread owning the media backend and the preview
//!   renderer;
//! - [`proxy_maker`]: the thread making the open video's proxy, which the
//!   preview reads for quick jumps (decision 0046);
//! - [`timed_frame`]: the byte layout of a preview frame and its timings;
//! - [`frame_protocol`]: the same frames from a URI scheme of the app's own,
//!   how the front end gets them by default (`invoke` stays measurable);
//! - [`report_log`]: measurement summaries in the system log;
//! - [`commands`]: the trial's Tauri commands.
//!
//! The same app runs on the computer (FFmpeg instead of MediaCodec), to
//! compare and to work on the front end.

pub mod app_folders;
pub mod app_state;
pub mod blur_commands;
pub mod command_error;
pub mod commands;
pub mod editor;
pub mod editor_commands;
pub mod export_choices;
pub mod export_follow;
pub mod frame_protocol;
pub mod gallery;
pub mod loudness_commands;
pub mod media_picker;
pub mod page_commands;
pub mod picture_commands;
pub mod preview_engine;
pub mod project_file_commands;
pub mod proxy_maker;
pub mod proxy_queue;
pub mod report_log;
pub mod sound_search_commands;
pub mod sound_tool_commands;
pub mod speech_commands;
pub mod subtitle_file_commands;
pub mod text_commands;
pub mod thumbnail_requests;
pub mod timed_frame;
pub mod title_commands;
pub mod trial_folder;
pub mod video_pages;

use std::path::PathBuf;
use std::sync::Arc;

use kadr_app_backend::sound_search::SoundSearch;
use kadr_engine::{MediaBackend, RendererPreference, create_platform_media_backend};
use tauri::{App, Manager, RunEvent};

use crate::app_folders::AppFolders;
use crate::app_state::MobileState;
use crate::trial_folder::TrialFolder;

/// Names another app folder on the computer (not used on Android).
pub const APP_FOLDER_VARIABLE: &str = "KADR_MOBILE_APP_FOLDER";
/// Names another trial folder on the computer (not used on Android).
pub const TRIAL_FOLDER_VARIABLE: &str = "KADR_MOBILE_TRIAL_FOLDER";
/// Name of the folder, in the app's cache folder, of what the sound sites answer
/// and of the sounds being downloaded: the system may empty it.
const SOUND_SEARCH_FOLDER_NAME: &str = "sound-search";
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
        .plugin(media_picker::plugin())
        .plugin(gallery::plugin())
        .plugin(video_pages::plugin())
        .setup(|app| {
            let folders = AppFolders::create(app_folder_root(app)?)?;
            // Before any command can copy or export: they need the state below.
            let freed_bytes = folders.delete_unfinished_files();
            if freed_bytes > 0 {
                report_log::log_text(&format!(
                    "deleted {freed_bytes} bytes of unfinished copies and exports"
                ));
            }
            let trial = TrialFolder::create(trial_folder_root(app)?)?;
            let backend: Arc<dyn MediaBackend> = Arc::from(create_platform_media_backend()?);
            // One line in the log per opened video: how its colours are read.
            // Before the proxy maker starts, which opens videos too.
            backend.report_opened_videos_to(report_log::log_text);
            let sound_search =
                SoundSearch::new(&app.path().app_cache_dir()?.join(SOUND_SEARCH_FOLDER_NAME));
            #[cfg(target_os = "android")]
            let sound_search = sound_search
                .with_video_pages(Arc::new(video_pages::PhoneVideoPages::new(app.handle())));
            let storage_app = app.handle().clone();
            app.manage(MobileState::start(
                folders,
                trial,
                backend,
                RendererPreference::GpuIfAvailable,
                sound_search,
                move |folder| media_picker::free_space_in(&storage_app, folder),
            )?);
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol(
            frame_protocol::FRAME_PROTOCOL_SCHEME,
            frame_protocol::answer_frame_request,
        )
        .invoke_handler(tauri::generate_handler![
            page_commands::start_page,
            page_commands::forget_export,
            page_commands::publish_waiting_exports,
            editor_commands::app_facts,
            editor_commands::list_projects,
            editor_commands::list_media_videos,
            editor_commands::pick_several,
            editor_commands::pick_media,
            editor_commands::stop_copies,
            editor_commands::add_media_files,
            editor_commands::get_thumbnail,
            editor_commands::get_waveform,
            editor_commands::publish_export,
            editor_commands::share_export,
            editor_commands::create_project,
            editor_commands::open_project,
            editor_commands::close_project,
            editor_commands::apply_edit,
            editor_commands::undo,
            editor_commands::redo,
            editor_commands::start_export,
            editor_commands::cancel_export,
            editor_commands::get_timeline_sound,
            speech_commands::list_speech_models,
            speech_commands::transcribe_speech,
            speech_commands::add_transcribed_subtitles,
            speech_commands::stop_transcription,
            blur_commands::get_clip_overlay,
            blur_commands::start_region_tracking,
            blur_commands::cancel_region_tracking,
            picture_commands::start_clip_stabilization,
            picture_commands::cancel_clip_stabilization,
            picture_commands::choose_clip_lut_file,
            picture_commands::get_look_tiles,
            picture_commands::choose_ready_look,
            picture_commands::pick_look_file,
            picture_commands::replace_clip_video,
            picture_commands::pick_clip_color,
            loudness_commands::normalize_clip_loudness,
            loudness_commands::stop_loudness_measure,
            sound_tool_commands::find_clip_silences,
            sound_tool_commands::stop_silence_search,
            sound_tool_commands::detect_clip_beats,
            sound_tool_commands::stop_beat_detection,
            sound_search_commands::search_sounds,
            sound_search_commands::listen_to_sound,
            sound_search_commands::add_found_sound,
            sound_search_commands::read_video_link,
            sound_search_commands::add_video_sound,
            sound_search_commands::stop_sound_work,
            sound_search_commands::project_sound_credits,
            subtitle_file_commands::import_subtitle_file,
            project_file_commands::rename_project,
            project_file_commands::delete_project,
            project_file_commands::get_project_cover,
            title_commands::get_title_overlay,
            export_choices::get_export_formats,
            export_choices::get_copy_estimate,
            text_commands::get_text_library,
            text_commands::get_text_tiles,
            text_commands::apply_title_style,
            text_commands::save_title_style,
            text_commands::delete_title_style,
            commands::list_trial_videos,
            commands::open_trial_video,
            commands::render_timed_preview_frame,
            commands::proxy_status,
            commands::video_preparation,
            commands::set_proxies_enabled,
            commands::take_measurement_request,
            commands::save_measurement_report,
            commands::save_measurement_failure,
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if may_be_stopped_after(&event) {
                app.state::<MobileState>().finish_saving_open_project();
            }
        });
    Ok(())
}

/// Whether the system may end the app any time after `event`: the last changes
/// must be on the disk as soon as possible (decision record 0076). A phone's app
/// that goes to the background is often ended there without another word.
/// Android does not wait for this answer (its `onPause` has returned already):
/// what it adds to a save started with the last change is another try, should it
/// have failed.
fn may_be_stopped_after(event: &RunEvent) -> bool {
    match event {
        RunEvent::Exit => true,
        #[cfg(mobile)]
        RunEvent::WindowEvent {
            event: tauri::WindowEvent::Suspended,
            ..
        } => true,
        _ => false,
    }
}

/// Where the app's folder is (see [`app_folders`]): the app's own folder on
/// the shared storage on Android (the trial folder's parent), its local data
/// folder on the computer.
fn app_folder_root(app: &App) -> Result<PathBuf, tauri::Error> {
    if cfg!(target_os = "android") {
        let videos = app.path().video_dir()?;
        return Ok(videos.parent().map_or(videos.clone(), PathBuf::from));
    }
    match std::env::var_os(APP_FOLDER_VARIABLE) {
        Some(folder) if !folder.is_empty() => Ok(PathBuf::from(folder)),
        _ => app.path().app_local_data_dir(),
    }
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

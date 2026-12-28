//! # kadr-desktop — the Kadr desktop app
//!
//! A Tauri 2 application: this crate is its Rust back end, the Svelte front end
//! lives in `apps/desktop/src/`. The back end **owns the project** (its edit
//! history and its file) and answers the front end with project views, pictures
//! and sound; the front end draws them and sends user gestures back as edit
//! requests. See `docs/desktop-app.md` and decision record 0022.
//!
//! - [`open_project`]: the project being edited, saved after every change, and
//!   waited for before the app exits;
//! - [`editing`]: the edit requests and the rules each one follows;
//! - [`tracking_job`], [`blur_results`] and [`blur_overlay`]: following a box
//!   drawn on the preview for a new or corrected blur, and what the preview
//!   draws on top of a clip;
//! - [`project_view`]: the description of the project the front end draws;
//! - [`media_workers`]: the threads owning decoders (preview, thumbnails);
//! - [`proxy_jobs`]: proxies of heavy videos, made in the background for the
//!   preview (decision record 0055);
//! - [`speech_jobs`]: automatic subtitles, made on this computer by speech
//!   recognition for the *Automatic subtitles* dialog (decision record 0057);
//! - [`sound_search`]: music and sound effects looked for on the internet
//!   (decision record 0156);
//! - [`binary_messages`]: the byte layouts of pictures and sound;
//! - [`recent_projects`]: the home screen's list;
//! - [`claude_link`]: Claude's tool calls, passed by `kadr-mcp` through a local
//!   pipe and run on the open project, live (decision record 0030);
//! - [`claude_setup`]: the *Connect to Claude* screen: Claude Desktop's
//!   configuration and the folders Claude may use (decision record 0031);
//! - [`window_closing`]: the window that closes once the project is saved;
//! - [`commands`]: the Tauri commands themselves.
//!
//! The engine crates never depend on this one: everything reusable (preview
//! frames, thumbnails, playback sound) lives in `kadr-engine`.

pub mod app_state;
pub mod claude_link;
pub mod claude_setup;
pub mod commands;
pub mod proxy_jobs;
pub mod recent_projects;
pub mod speech_jobs;
pub mod window_closing;

// The editing layer both apps share (decision record 0047), under the names
// the desktop always gave it.
pub use kadr_app_backend::{
    beat_jobs, binary_messages, blur_overlay, blur_results, command_error, editing, export_job,
    loudness_jobs, media_workers, open_project, playback_sound, project_view, silence_search,
    sound_files, sound_search, sound_view, stabilization_job, stabilization_results, text_library,
    tracking_job, video_sounds, waveforms,
};

use tauri::{Emitter, Manager, RunEvent};

use crate::app_state::AppState;
use crate::commands::{
    beat_commands, blur_commands, claude_commands, editing_commands, export_commands,
    loudness_commands, picture_and_sound_commands, placing_commands, project_commands,
    proxy_commands, silence_commands, sound_search_commands, speech_commands,
    stabilization_commands, title_style_commands,
};

/// Name of the folder, in the user's documents, where new projects are created.
const PROJECTS_FOLDER_NAME: &str = "Kadr";
/// Name of the folder, in the app's cache folder, where proxies go.
const PROXIES_FOLDER_NAME: &str = "proxies";
/// Name of the folder, in the app's cache folder, of what the sound sites answer.
const SOUND_SEARCH_FOLDER_NAME: &str = "sound-search";
/// The event carrying a video's proxy state ([`proxy_jobs::ProxyStatus`]).
const PROXY_CHANGED_EVENT: &str = "proxy-changed";

/// Starts the app, which ends the program when its window is closed.
///
/// # Errors
///
/// When the window, FFmpeg or a worker thread cannot be started.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> Result<(), tauri::Error> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let paths = app.path();
            let configuration_folder = paths.app_config_dir()?;
            let projects_folder = paths.document_dir()?.join(PROJECTS_FOLDER_NAME);
            // The cache folder is per computer and outside any project (on
            // Windows, %LOCALAPPDATA%), so proxies never travel with projects.
            let cache_folder = paths.app_cache_dir()?;
            let proxy_cache_folder = cache_folder.join(PROXIES_FOLDER_NAME);
            let handle = app.handle().clone();
            let send_proxy_status = Box::new(move |status: proxy_jobs::ProxyStatus| {
                // The window may have closed meanwhile: nobody is listening then.
                let _ = handle.emit(PROXY_CHANGED_EVENT, status);
            });
            app.manage(AppState::new(
                configuration_folder,
                projects_folder,
                proxy_cache_folder,
                &cache_folder.join(SOUND_SEARCH_FOLDER_NAME),
                send_proxy_status,
            )?);
            // Claude reaches the window through a local pipe; phones have none.
            #[cfg(desktop)]
            claude_link::start(app.handle().clone());
            Ok(())
        })
        .on_window_event(window_closing::handle_window_event)
        .invoke_handler(tauri::generate_handler![
            project_commands::list_recent_projects,
            project_commands::forget_recent,
            project_commands::create_project,
            project_commands::open_project,
            project_commands::get_project_view,
            project_commands::close_project,
            project_commands::rename_project,
            project_commands::save_project_as,
            project_commands::save_project,
            project_commands::wait_until_saved,
            project_commands::finish_saving,
            window_closing::close_window,
            editing_commands::apply_edit,
            editing_commands::undo,
            editing_commands::redo,
            editing_commands::import_media,
            editing_commands::choose_clip_lut_file,
            editing_commands::choose_ready_look,
            editing_commands::import_subtitle_file,
            editing_commands::export_subtitle_file,
            title_style_commands::list_title_styles,
            title_style_commands::apply_title_style,
            title_style_commands::save_title_style,
            title_style_commands::delete_title_style,
            title_style_commands::font_faces,
            title_style_commands::get_text_library,
            title_style_commands::get_text_tiles,
            title_style_commands::list_installed_fonts,
            picture_and_sound_commands::render_preview_frame,
            picture_and_sound_commands::get_thumbnail,
            picture_and_sound_commands::get_look_tiles,
            picture_and_sound_commands::get_waveform,
            picture_and_sound_commands::get_timeline_sound,
            picture_and_sound_commands::prepare_timeline_sound,
            picture_and_sound_commands::pick_clip_color,
            export_commands::get_export_formats,
            export_commands::start_export,
            export_commands::get_copy_estimate,
            export_commands::cancel_export,
            export_commands::reveal_exported_file,
            export_commands::open_exported_file,
            blur_commands::get_clip_overlay,
            placing_commands::get_title_overlay,
            blur_commands::start_region_tracking,
            blur_commands::cancel_region_tracking,
            stabilization_commands::start_clip_stabilization,
            stabilization_commands::cancel_clip_stabilization,
            proxy_commands::get_proxy_overview,
            proxy_commands::stop_proxy,
            proxy_commands::make_proxy_again,
            proxy_commands::set_automatic_proxies,
            proxy_commands::clear_proxy_cache,
            silence_commands::find_clip_silences,
            silence_commands::stop_silence_search,
            loudness_commands::measure_clip_loudness,
            loudness_commands::normalize_clip_loudness,
            loudness_commands::stop_loudness_measure,
            beat_commands::detect_clip_beats,
            beat_commands::stop_beat_detection,
            sound_search_commands::search_sounds,
            sound_search_commands::listen_to_sound,
            sound_search_commands::add_found_sound,
            sound_search_commands::stop_sound_work,
            sound_search_commands::project_sound_credits,
            sound_search_commands::read_video_link,
            sound_search_commands::add_video_sound,
            speech_commands::list_speech_models,
            speech_commands::transcribe_speech,
            speech_commands::add_transcribed_subtitles,
            speech_commands::stop_transcription,
            claude_commands::get_claude_setup,
            claude_commands::add_claude_folder,
            claude_commands::remove_claude_folder,
            claude_commands::connect_claude_desktop,
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            // The last changes may still be on their way to the disk (decision
            // record 0076): made while the window waited for the ones before
            // them, or when something else than the window ends the app. The
            // window is already gone: there is nobody left to tell.
            if matches!(event, RunEvent::Exit) {
                let _ = project_commands::finish_saving_open_project(&app.state::<AppState>());
            }
        });
    Ok(())
}

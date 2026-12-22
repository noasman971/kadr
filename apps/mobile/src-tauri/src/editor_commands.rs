//! The editor's Tauri commands (decision records 0047 and 0049): the projects'
//! list, a new project from videos and photos, opening and closing, edits, undo and redo,
//! the sound while it plays, the timeline's thumbnails, the export, moved into
//! the gallery and shared.
//!
//! Like the desktop's, every command is `async` and heavy work (probing a video,
//! reading a project, picking a video) runs on a blocking task, so the web
//! view's thread never waits. Edits, undo and redo carry the `openingIdentity`
//! of the view they were made on, and are refused on another opening.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::editing::{
    EditRequest, EditResponse, MediaPlacement, apply_edit_request, import_and_place_media_files,
};
use kadr_app_backend::export_job::{ExportEvent, ExportStarted};
use kadr_app_backend::lock_shared;
use kadr_app_backend::media_workers::{
    LARGEST_THUMBNAIL_SIDE_IN_PIXELS, ThumbnailUse, bounded_size,
};
use kadr_app_backend::open_project::OpenProject;
use kadr_app_backend::project_view::ProjectView;
use kadr_core::ids::MediaAssetId;
use kadr_core::media_asset::MediaKind;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use serde::Serialize;
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Manager, Runtime, State};

use crate::app_folders::{MediaVideo, ProjectSummary};
use crate::app_state::MobileState;
use crate::editor::{
    MobileExportFormat, ReadFiles, create_project_from_files, export_settings, media_file_path,
    read_files,
};
use crate::export_choices::ExportChoices;
use crate::gallery::{GalleryVideo, PermissionQuestion, SharedVideo};
use crate::media_picker::{PickProgress, PickedFiles, PickedKind, nothing_once_stopped};
use crate::proxy_maker::ProxyPause;
use crate::report_log::log_text;
use crate::thumbnail_requests::ThumbnailAsked;

/// What the front end needs to know about the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppFacts {
    /// Whether the system's photo picker can be opened (Android): elsewhere the
    /// app offers the videos of its media folder only (decision 0048).
    pub can_pick_videos: bool,
    /// Whether exports are moved into the phone's gallery and can be shared
    /// (Android, decision 0049): elsewhere they stay in the app's folder.
    pub can_share: bool,
    /// Where the media folder is, to tell the user where videos can be put.
    pub media_folder: String,
}

/// What the app is and where its folder is.
#[tauri::command]
pub async fn app_facts(state: State<'_, MobileState>) -> CommandResult<AppFacts> {
    Ok(AppFacts {
        can_pick_videos: cfg!(target_os = "android"),
        can_share: crate::gallery::has_gallery(),
        media_folder: state.folders.media_folder().display().to_string(),
    })
}

/// The projects, the last saved first.
#[tauri::command]
pub async fn list_projects(state: State<'_, MobileState>) -> CommandResult<Vec<ProjectSummary>> {
    let folders = state.folders.clone();
    run_blocking(move || folders.list_projects()).await
}

/// The videos of the app's media folder.
#[tauri::command]
pub async fn list_media_videos(state: State<'_, MobileState>) -> CommandResult<Vec<MediaVideo>> {
    let folders = state.folders.clone();
    run_blocking(move || folders.list_media_videos()).await
}

/// Opens the system's photo picker, where several videos and photos can be
/// chosen, and copies them into the media folder (decisions 0048 and 0146);
/// answers the copies' file names in the order chosen, none when the user
/// cancelled. `on_progress` hears when the picker closes with files chosen,
/// then each copy made.
#[tauri::command]
pub async fn pick_several<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    on_progress: Channel<PickProgress>,
) -> CommandResult<PickedFiles> {
    let media_folder = state.folders.media_folder();
    run_blocking(move || {
        crate::media_picker::pick_several(&app, &media_folder, move |progress| {
            // The page may have reloaded meanwhile: nobody is listening then.
            let _ = on_progress.send(progress);
        })
    })
    .await
}

/// What adding files to the open project answers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaAdded {
    /// The edit's answer: the new view, and the clips made.
    #[serde(flatten)]
    pub response: EditResponse,
    /// The names of the files that could not be read.
    pub left_out: Vec<String>,
}

/// What starting a project answers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectStarted {
    /// The new project.
    pub view: ProjectView,
    /// The names of the files that could not be read.
    pub left_out: Vec<String>,
}

/// Opens the picker for `kind` (a video or photo to add, or music) and copies
/// the chosen file into the media folder (decision 0141), or an `.srt` file
/// into the imports folder (decision 0143); answers the copy's file name,
/// `None` when the user cancelled. Refused with `superseded` when
/// [`stop_copies`] gave the copy up: the page says that the sound was not added.
#[tauri::command]
pub async fn pick_media<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    kind: PickedKind,
) -> CommandResult<Option<String>> {
    let destination = match kind {
        PickedKind::Subtitles => state.folders.imports_folder(),
        _ => state.folders.media_folder(),
    };
    let picked = run_blocking(move || {
        let picked = crate::media_picker::pick_media(&app, &destination, kind);
        match kind {
            // Its page has nothing to say about a file it no longer waits for.
            PickedKind::Subtitles => nothing_once_stopped(picked),
            _ => picked,
        }
    })
    .await?;
    Ok(picked.and_then(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }))
}

/// Stops the copies of the files chosen, whose project the user left: nothing
/// would use them, and they take storage and battery.
#[tauri::command]
pub async fn stop_copies<R: Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    run_blocking(move || crate::media_picker::stop_copies(&app)).await
}

/// Adds the media folder's files `file_names` (videos, photos, or a sound) to
/// the project of `opening_identity`, one after the other from `placement` on,
/// their import and their placement one undo step (decisions 0141 and 0146),
/// and has the videos' proxies made.
#[tauri::command]
pub async fn add_media_files(
    state: State<'_, MobileState>,
    file_names: Vec<String>,
    placement: MediaPlacement,
    opening_identity: Option<u64>,
) -> CommandResult<MediaAdded> {
    let file_paths = file_names
        .iter()
        .map(|file_name| state.folders.media_folder_file_path(file_name))
        .collect::<CommandResult<Vec<_>>>()?;
    let backend = Arc::clone(&state.backend);
    let ReadFiles {
        descriptions,
        left_out,
    } = run_blocking(move || read_files(backend.as_ref(), &file_paths)).await?;
    let videos: Vec<PathBuf> = descriptions
        .iter()
        .filter(|description| description.kind == MediaKind::Video)
        .map(|description| description.file_path.clone())
        .collect();
    let response = state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        let outcome = open_project.edit(|session, adopts_format| {
            import_and_place_media_files(session, adopts_format, descriptions, placement)
        })?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })?;
    state.proxies.make_proxies_of_too(&videos);
    Ok(MediaAdded { response, left_out })
}

/// Starts a project from the media folder's files `media_file_names` (videos
/// and photos, one after the other) and opens it (replacing the open one).
#[tauri::command]
pub async fn create_project(
    state: State<'_, MobileState>,
    media_file_names: Vec<String>,
) -> CommandResult<ProjectStarted> {
    let file_paths = media_file_names
        .iter()
        .map(|file_name| state.folders.media_folder_file_path(file_name))
        .collect::<CommandResult<Vec<_>>>()?;
    let first = file_paths.first().ok_or_else(|| {
        CommandError::new(
            ErrorCode::MediaUnreadable,
            "a project starts from a video or a photo",
        )
    })?;
    let project_path = state.folders.new_project_path_for(first);
    let backend = Arc::clone(&state.backend);
    let (open_project, left_out) = run_blocking(move || {
        create_project_from_files(read_files(backend.as_ref(), &file_paths)?, project_path)
    })
    .await?;
    Ok(ProjectStarted {
        view: show_project(&state, open_project),
        left_out,
    })
}

/// Opens the project file `file_name` of the projects' folder (replacing the
/// open one).
#[tauri::command]
pub async fn open_project(
    state: State<'_, MobileState>,
    file_name: String,
) -> CommandResult<ProjectView> {
    let project_path = state.folders.project_path(&file_name)?;
    let backend = Arc::clone(&state.backend);
    let open_project = run_blocking(move || {
        OpenProject::open(project_path, &|media_path| {
            backend.describe_video_stream(media_path).ok()
        })
    })
    .await?;
    Ok(show_project(&state, open_project))
}

/// Closes the open project (it is already saved). A running export goes on;
/// a transcription and the blur tool's analysis stop, and the timeline's
/// thumbnails give their decoders back.
#[tauri::command]
pub async fn close_project<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
) -> CommandResult<()> {
    state.editor.replace(None);
    // After the replacement: an analysis starting in between would
    // otherwise see the old opening and run on.
    state.stop_analyses_of_project_left();
    state.engine.show_project(None, true);
    // Not waited for: the thread may be busy with a thumbnail, and the home
    // screen comes back at once.
    drop(tauri::async_runtime::spawn_blocking(move || {
        app.state::<MobileState>().thumbnails.close_files();
    }));
    Ok(())
}

/// Applies one edit to the project of `opening_identity` (the view it was made
/// on) and answers the new view.
#[tauri::command]
pub async fn apply_edit(
    state: State<'_, MobileState>,
    request: EditRequest,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        let outcome = open_project
            .edit(|session, adopts_format| apply_edit_request(session, adopts_format, &request))?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })
}

/// Undoes the last step of the project of `opening_identity`.
#[tauri::command]
pub async fn undo(
    state: State<'_, MobileState>,
    opening_identity: Option<u64>,
) -> CommandResult<ProjectView> {
    state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        open_project.undo()?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(open_project.view())
    })
}

/// Redoes the last undone step of the project of `opening_identity`.
#[tauri::command]
pub async fn redo(
    state: State<'_, MobileState>,
    opening_identity: Option<u64>,
) -> CommandResult<ProjectView> {
    state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        open_project.redo()?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(open_project.view())
    })
}

/// Exports the open project, named after it in the exports' folder: its video
/// as an MP4, its sound alone as an MP3, a GIF or the picture at a moment
/// (`format`, MP4 when not given), with the export sheet's `choices` (decision
/// record 0152); `on_event` hears the progress, then the result.
///
/// A phone gives an app a few codecs at a time, and refuses the next one: the
/// thumbnails close theirs first, and the proxies wait for the end of an export
/// that draws the timeline. Once written, the file goes into the gallery by
/// itself, even if the page that asked for it is gone ([`publish_export`]
/// answers the page where it went).
#[tauri::command]
pub async fn start_export<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    opening_identity: Option<u64>,
    format: Option<MobileExportFormat>,
    choices: Option<ExportChoices>,
    on_event: Channel<ExportEvent>,
) -> CommandResult<ExportStarted> {
    let (project, name) = state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        Ok((open_project.snapshot(), open_project.view().name))
    })?;
    let format = format.unwrap_or_default();
    let mut settings = export_settings(format, state.folders.new_export_path_for(&name, format));
    if let Some(choices) = &choices {
        choices.apply_to(&mut settings);
    }
    // The first export starts each encoder once to learn what the phone can
    // write (`MediaBackend::export_capabilities`): off the async threads.
    run_blocking(move || {
        let state = app.state::<MobileState>();
        state
            .export_follower
            .follow(format, &settings.file_path, move |event| {
                // The page may have reloaded meanwhile: nobody is listening then.
                let _ = on_event.send(event);
            })?;
        state.gallery_moves.forget(&settings.file_path);
        state.thumbnails.close_files();
        let proxies_pause = format.draws_the_timeline().then(|| state.proxies.pause());
        let backend = Arc::clone(&state.backend);
        let ending = ExportEnding {
            app: app.clone(),
            file_path: settings.file_path.clone(),
            proxies_pause: Mutex::new(proxies_pause),
        };
        let started = state
            .editor
            .exports()
            .start(&project, backend, &settings, move |event| {
                ending.hear(&event);
            });
        if started.is_err() {
            state.export_follower.forget_refused();
        }
        started
    })
    .await
}

/// What an export does besides telling the page how it goes.
struct ExportEnding<R: Runtime> {
    app: AppHandle<R>,
    file_path: PathBuf,
    /// The proxies wait until the export ends.
    proxies_pause: Mutex<Option<ProxyPause>>,
}

impl<R: Runtime> ExportEnding<R> {
    /// Passes `event` on to the page; at the end, lets the proxies go on and
    /// moves the finished file into the gallery.
    fn hear(&self, event: &ExportEvent) {
        let state = self.app.state::<MobileState>();
        if !matches!(event, ExportEvent::Progress { .. }) {
            lock_shared(&self.proxies_pause).take();
        }
        state.export_follower.hear(event);
        if matches!(event, ExportEvent::Finished { .. })
            && let Err(error) = move_into_gallery(&self.app, &self.file_path)
        {
            // The page asks for the move too, and says why it fails.
            log_text(&format!(
                "the export is not in the gallery: {}",
                error.details
            ));
        }
    }
}

/// Moves the finished export `export_path` into the gallery, or answers where it
/// went when it was moved already.
fn move_into_gallery<R: Runtime>(
    app: &AppHandle<R>,
    export_path: &Path,
) -> CommandResult<Option<GalleryVideo>> {
    let state = app.state::<MobileState>();
    state.gallery_moves.publish_once(export_path, |path| {
        if !path.is_file() {
            return Err(CommandError::new(
                ErrorCode::ExportFailed,
                format!("{} is not in the app's folder", path.display()),
            )
            .about_file(path));
        }
        crate::gallery::publish_video(app, path, PermissionQuestion::Asked)
    })
}

/// `sample_count` samples per channel of the open project's mixed sound from
/// sample `first_sample` (interleaved stereo `f32` at the project's sample
/// rate): what playback plays, a second at a time (decision 0049).
#[tauri::command]
pub async fn get_timeline_sound(
    state: State<'_, MobileState>,
    first_sample: u64,
    sample_count: u32,
) -> CommandResult<Response> {
    let project = state
        .editor
        .with_open_project(|open_project| Ok(open_project.snapshot()))?;
    let backend = Arc::clone(&state.backend);
    let sound = Arc::clone(&state.sound);
    let bytes = run_blocking(move || {
        sound.mix_range(&project, backend.as_ref(), first_sample, sample_count)
    })
    .await?;
    Ok(Response::new(bytes))
}

/// A thumbnail of the open project's media `media_id`, `source_time_ticks`
/// into its file, within `max_width × max_height`, for the touch timeline
/// (decision 0049): its size, then RGBA rows. Refused when the project of
/// `opening_identity` is no longer the open one, whose media numbers name
/// other files, and `superseded` when it is left, or many others are asked for,
/// before its turn: the page asks for it again if it still shows it.
#[tauri::command]
pub async fn get_thumbnail(
    state: State<'_, MobileState>,
    opening_identity: Option<u64>,
    media_id: MediaAssetId,
    source_time_ticks: u64,
    max_width: u32,
    max_height: u32,
) -> CommandResult<Response> {
    let asked = state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        // Asked at once, before the project can be left: leaving it drops the
        // thumbnails asked until then.
        Ok(ThumbnailAsked::of(
            &state.thumbnails,
            ThumbnailUse::Timeline,
            media_file_path(open_project.project(), media_id)?,
            Timestamp::from_ticks(source_time_ticks),
            bounded_size(max_width, max_height, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
        ))
    })?;
    asked.bytes().await.map(Response::new)
}

/// The waveform of media `media_id`'s sound, drawn on the timeline's sound
/// lanes (made once, then kept), in the project of `opening_identity` only.
#[tauri::command]
pub async fn get_waveform(
    state: State<'_, MobileState>,
    opening_identity: Option<u64>,
    media_id: MediaAssetId,
) -> CommandResult<Response> {
    let description = state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        open_project
            .project()
            .media_asset(media_id)
            .map(|media_asset| media_asset.description.clone())
            .ok_or_else(|| CommandError::internal(format!("media {media_id} does not exist")))
    })?;
    let waveforms = Arc::clone(&state.waveforms);
    let backend = Arc::clone(&state.backend);
    let encoded =
        run_blocking(move || waveforms.encoded_waveform_of(backend.as_ref(), &description)).await?;
    Ok(Response::new(encoded.as_ref().clone()))
}

/// Moves the finished export `export_file_name` of the exports' folder into
/// the phone's gallery (decision 0049), unless the export did so when it ended,
/// and answers where it went; `None` when
/// it stays in the app's folder (Android 9, the computer).
#[tauri::command]
pub async fn publish_export<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    export_file_name: String,
) -> CommandResult<Option<GalleryVideo>> {
    let export_path = state.folders.export_path_named(&export_file_name)?;
    run_blocking(move || move_into_gallery(&app, &export_path)).await
}

/// Opens the system's share sheet on an export: the gallery's video
/// `gallery_uri`, or else the exports' folder's `export_file_name`, under the
/// title `chooser_title`.
#[tauri::command]
pub async fn share_export<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    gallery_uri: Option<String>,
    export_file_name: Option<String>,
    chooser_title: String,
) -> CommandResult<()> {
    let export_path = export_file_name
        .map(|name| state.folders.export_path(&name))
        .transpose()?;
    let video = SharedVideo::chosen(gallery_uri, export_path)?;
    run_blocking(move || crate::gallery::share_video(&app, &video, &chooser_title)).await
}

/// Asks the running export to stop.
#[tauri::command]
pub async fn cancel_export(state: State<'_, MobileState>) -> CommandResult<()> {
    state.editor.exports().cancel();
    Ok(())
}

/// Makes `open_project` the one edited, drawn by the preview, and its videos'
/// proxies made; answers its view. The analyses of the project left stop.
fn show_project(state: &MobileState, open_project: OpenProject) -> ProjectView {
    let view = open_project.view();
    state
        .engine
        .show_project(Some(open_project.snapshot()), true);
    state
        .proxies
        .make_only_proxies_of(&videos_in_timeline_order(open_project.project()));
    state.editor.replace(Some(open_project));
    // After the replacement: an analysis starting in between would
    // otherwise see the old opening and run on.
    state.stop_analyses_of_project_left();
    view
}

/// The files of the videos `project` uses, the ones shown first coming first:
/// the order their proxies are made in.
fn videos_in_timeline_order(project: &Project) -> Vec<PathBuf> {
    let mut clips: Vec<_> = project
        .timeline()
        .all_clips()
        .filter_map(|(_, clip)| Some((clip.timeline_start, clip.media_asset_id()?)))
        .collect();
    clips.sort_by_key(|(start, _)| *start);
    let shown = clips
        .into_iter()
        .filter_map(|(_, media_id)| project.media_asset(media_id));
    let mut videos: Vec<PathBuf> = Vec::new();
    // Media no clip shows any more come last: an undo can bring them back.
    for media_asset in shown.chain(project.media_assets()) {
        let description = &media_asset.description;
        if description.kind == MediaKind::Video && !videos.contains(&description.file_path) {
            videos.push(description.file_path.clone());
        }
    }
    videos
}

/// Runs `work` on a blocking task.
pub(crate) async fn run_blocking<Output: Send + 'static>(
    work: impl FnOnce() -> CommandResult<Output> + Send + 'static,
) -> CommandResult<Output> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::new(ErrorCode::Internal, error))?
}

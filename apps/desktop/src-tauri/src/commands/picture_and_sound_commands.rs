//! Commands that produce pictures and sound: preview frames, thumbnails,
//! waveforms, playback sound. They all answer raw bytes (see
//! [`crate::binary_messages`]) and do their work off the interface's thread.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use kadr_app_backend::ready_looks::draw_look_tiles;
use kadr_core::ids::{ClipId, MediaAssetId};
use kadr_core::media_asset::MediaAssetDescription;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::still_frames::clip_color_around;
use tauri::State;
use tauri::ipc::Response;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::commands::placing_commands::project_to_draw;
use crate::editing::EditRequest;
use crate::media_workers::{
    LARGEST_THUMBNAIL_SIDE_IN_PIXELS, PictureReply, PreviewFrameKind, bounded_size,
};
use crate::playback_sound::PlaybackSound;

/// Preview frames are never larger than 4K, whatever the interface asks.
const LARGEST_PREVIEW_SIDE_IN_PIXELS: u32 = 3840;

/// The preview frame of the open project at `time_ticks`, fitting `max_width × max_height`.
/// `kind` says how it waits for its turn: one of the next frames of playback is
/// rendered in the order asked, any other replaces every frame still waiting
/// (decision record 0131), and a quick one may show a video without a proxy a
/// little early (decision record 0077). With `trial`, the frame shows what that edit
/// would make of the project, which it leaves as it is (decision record 0159).
#[tauri::command]
pub async fn render_preview_frame(
    state: State<'_, AppState>,
    trial: Option<Box<EditRequest>>,
    time_ticks: u64,
    max_width: u32,
    max_height: u32,
    kind: PreviewFrameKind,
) -> CommandResult<Response> {
    let project = state.with_open_project(|open_project| Ok(open_project.snapshot()))?;
    let project = project_to_draw(project, trial).await?;
    let timeline_time = Timestamp::from_ticks(time_ticks);
    state
        .proxies
        .prefer_videos_shown_at(&project, timeline_time);
    let answer = state.preview.request_frame(
        project,
        timeline_time,
        bounded_size(max_width, max_height, LARGEST_PREVIEW_SIDE_IN_PIXELS),
        kind,
    );
    wait_for_picture(answer).await
}

/// A thumbnail of an imported file at `source_time_ticks` from its start.
#[tauri::command]
pub async fn get_thumbnail(
    state: State<'_, AppState>,
    media_id: MediaAssetId,
    source_time_ticks: u64,
    max_width: u32,
    max_height: u32,
) -> CommandResult<Response> {
    let description = media_description(&state, media_id)?;
    let answer = state.thumbnails.request_thumbnail(
        description.file_path,
        Timestamp::from_ticks(source_time_ticks),
        bounded_size(max_width, max_height, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
    );
    wait_for_picture(answer).await
}

/// The clip's own frame at `time_ticks`, plain and with each of Kadr's looks, to
/// choose from: one binary message (`kadr_app_backend::ready_looks`). Refused when
/// another project was opened since the view the page shows.
#[tauri::command]
pub async fn get_look_tiles(
    state: State<'_, AppState>,
    clip_id: ClipId,
    time_ticks: u64,
    opening_identity: Option<u64>,
) -> CommandResult<Response> {
    let (project, _) = state.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let backend = Arc::clone(&state.backend);
    let proxies = state.proxies.ready_proxies();
    tauri::async_runtime::spawn_blocking(move || {
        draw_look_tiles(&project, backend.as_ref(), &proxies, clip_id, time_ticks)
    })
    .await
    .map_err(CommandError::internal)?
    .map(Response::new)
}

/// The colour clip `clip_id` shows at `time_ticks` around source point
/// (`source_x`, `source_y`), as `#RRGGBB`: the chroma key's eyedropper
/// (decision record 0107). The point is in the source picture's pixels, as the
/// blur overlay gives them.
#[tauri::command]
pub async fn pick_clip_color(
    state: State<'_, AppState>,
    clip_id: ClipId,
    time_ticks: u64,
    source_x: f32,
    source_y: f32,
) -> CommandResult<String> {
    let project = state.with_open_project(|open_project| Ok(open_project.snapshot()))?;
    let backend = Arc::clone(&state.backend);
    tauri::async_runtime::spawn_blocking(move || {
        clip_color_around(
            &project,
            backend.as_ref(),
            clip_id,
            Timestamp::from_ticks(time_ticks),
            (source_x, source_y),
        )
        .map(|color| format!("#{:02X}{:02X}{:02X}", color.red, color.green, color.blue))
        .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error))
    })
    .await
    .map_err(CommandError::internal)?
}

/// The waveform of an imported file with sound (computed once, then kept).
#[tauri::command]
pub async fn get_waveform(
    state: State<'_, AppState>,
    media_id: MediaAssetId,
) -> CommandResult<Response> {
    let description = media_description(&state, media_id)?;
    let waveforms = Arc::clone(&state.waveforms);
    let backend = Arc::clone(&state.backend);
    let encoded = tauri::async_runtime::spawn_blocking(move || {
        waveforms.encoded_waveform_of(backend.as_ref(), &description)
    })
    .await
    .map_err(CommandError::internal)??;
    Ok(Response::new(encoded.as_ref().clone()))
}

/// `sample_count` samples of the open project's mixed sound from `first_sample`
/// (`kadr_app_backend::playback_sound`). What comes next is prepared once it is
/// answered.
#[tauri::command]
pub async fn get_timeline_sound(
    state: State<'_, AppState>,
    first_sample: u64,
    sample_count: u32,
) -> CommandResult<Response> {
    let (project, sound) = open_project_and_its_sound(&state)?;
    let backend = Arc::clone(&state.backend);
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        let bytes = sound.mix_range(&project, backend.as_ref(), first_sample, sample_count)?;
        // Not waited for.
        drop(tauri::async_runtime::spawn_blocking(move || {
            sound.prepare_after(&project, backend.as_ref(), first_sample, sample_count);
        }));
        Ok::<_, CommandError>(bytes)
    })
    .await
    .map_err(CommandError::internal)??;
    Ok(Response::new(bytes))
}

/// The playhead rests where Play would ask for `sample_count` samples from
/// `first_sample`: their sound is made ready, and nobody waits for it (decision
/// record 0077). It stops when another sound is asked for, prepared or played, and
/// when the project is left.
#[tauri::command]
pub async fn prepare_timeline_sound(
    state: State<'_, AppState>,
    first_sample: u64,
    sample_count: u32,
) -> CommandResult<()> {
    let (project, sound) = open_project_and_its_sound(&state)?;
    let backend = Arc::clone(&state.backend);
    drop(tauri::async_runtime::spawn_blocking(move || {
        sound.prepare_where_playhead_rests(&project, backend.as_ref(), first_sample, sample_count);
    }));
    Ok(())
}

/// The open project as it is now, and its sound: taken together, or a project opened
/// meanwhile would get the sounds of this one.
fn open_project_and_its_sound(
    state: &AppState,
) -> CommandResult<(Arc<Project>, Arc<PlaybackSound>)> {
    state.with_open_project(|open_project| {
        Ok((open_project.snapshot(), state.timeline_sound.current()))
    })
}

/// The description of an imported file of the open project.
fn media_description(
    state: &AppState,
    media_id: MediaAssetId,
) -> CommandResult<MediaAssetDescription> {
    state.with_open_project(|open_project| {
        open_project
            .project()
            .media_asset(media_id)
            .map(|media_asset| media_asset.description.clone())
            .ok_or_else(|| {
                CommandError::new(
                    ErrorCode::PreviewFailed,
                    format!("media {media_id} does not exist"),
                )
            })
    })
}

/// Waits (off the interface's thread) for a worker's answer.
async fn wait_for_picture(answer: Receiver<PictureReply>) -> CommandResult<Response> {
    let reply = tauri::async_runtime::spawn_blocking(move || answer.recv())
        .await
        .map_err(CommandError::internal)?
        .map_err(|_| CommandError::internal("the picture thread did not answer"))?;
    reply.map(Response::new)
}

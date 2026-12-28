//! The *Music and sounds* sheet's commands (decision record 0156): look for
//! music and sound effects on the internet, listen to one, add it at the
//! playhead, and write the credits of those the project plays. The link of a
//! YouTube video is the other way in: its sound is turned into MP3 and added the
//! same way (decision record 0162).
//!
//! The work is the desktop's (`kadr_app_backend::sound_search`), and so are the
//! commands' names and answers: both front ends share the rest
//! (`apps/desktop/src/lib/sounds/`). A sound goes to the app's media folder, as
//! the files picked on the phone do, once it is whole: until then it is in the
//! app's cache folder.

use std::sync::Arc;

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::editing::EditResponse;
use kadr_app_backend::sound_search::{
    self, AddFoundSoundRequest, FetchedSound, ProjectSoundCredits, SoundAddition,
    SoundAdditionProgress, SoundLanding, SoundSearchEvent, SoundSearchRequest, SoundWork,
};
use kadr_app_backend::video_sounds::{
    AddVideoSoundRequest, VideoLinkView, VideoSoundAddition, VideoSoundProgress,
};
use tauri::State;
use tauri::ipc::{Channel, Response};

use crate::app_state::MobileState;
use crate::report_log::log_text;

/// Looks for sounds, sending them through `on_event` as the sites answer. A
/// newer search stops this one. Answers once every site has answered or
/// failed: the event `done` comes before.
#[tauri::command]
pub async fn search_sounds(
    state: State<'_, MobileState>,
    request: SoundSearchRequest,
    on_event: Channel<SoundSearchEvent>,
) -> CommandResult<()> {
    let sounds = Arc::clone(&state.sound_search);
    tauri::async_runtime::spawn_blocking(move || {
        sounds.search(&request, |event| {
            // The page may be gone meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        });
    })
    .await
    .map_err(CommandError::internal)
}

/// The MP3 bytes to listen to a sound: the start of a piece of music, or a whole
/// effect. A newer listening ends this one with a `superseded` error.
#[tauri::command]
pub async fn listen_to_sound(
    state: State<'_, MobileState>,
    sound_id: String,
) -> CommandResult<Response> {
    let sounds = Arc::clone(&state.sound_search);
    let heard = tauri::async_runtime::spawn_blocking(move || sounds.listen(&sound_id))
        .await
        .map_err(CommandError::internal)??;
    Ok(Response::new(heard.bytes.clone()))
}

/// Fetches a sound into the media folder, then puts it on the timeline in one
/// undo step. Refused when another project was opened meanwhile. `on_progress`
/// receives how much of the file is there.
#[tauri::command]
pub async fn add_found_sound(
    state: State<'_, MobileState>,
    request: AddFoundSoundRequest,
    on_progress: Channel<SoundAdditionProgress>,
) -> CommandResult<EditResponse> {
    let addition = start_adding_sound(&state, &request)?;
    let sounds = Arc::clone(&state.sound_search);
    let backend = Arc::clone(&state.backend);
    let (addition, fetched) = tauri::async_runtime::spawn_blocking(move || {
        let fetched = sounds.fetch_file(&addition, backend.as_ref(), |progress| {
            // The page may be gone meanwhile: nobody is listening then.
            let _ = on_progress.send(progress);
        });
        (addition, fetched)
    })
    .await
    .map_err(CommandError::internal)?;
    land_sound(&state, fetched?, addition.landing())
}

/// What the link in `text` leads to, `None` when it is not a YouTube video's.
/// Asks nothing on the internet.
#[tauri::command]
pub async fn read_video_link(
    state: State<'_, MobileState>,
    text: String,
) -> CommandResult<Option<VideoLinkView>> {
    Ok(state.sound_search.read_video_link(&text))
}

/// Fetches the sound of a YouTube video, turns it into an MP3 file of the media
/// folder, then puts it on the timeline in one undo step. Refused when another
/// project was opened meanwhile. `on_progress` receives what is being done.
#[tauri::command]
pub async fn add_video_sound(
    state: State<'_, MobileState>,
    request: AddVideoSoundRequest,
    on_progress: Channel<VideoSoundProgress>,
) -> CommandResult<EditResponse> {
    let addition = start_adding_video(&state, &request)?;
    let sounds = Arc::clone(&state.sound_search);
    let backend = Arc::clone(&state.backend);
    let (addition, fetched) = tauri::async_runtime::spawn_blocking(move || {
        let fetched = sounds.fetch_video_sound(&addition, backend.as_ref(), |progress| {
            // The page may be gone meanwhile: nobody is listening then.
            let _ = on_progress.send(progress);
        });
        if let Err(error) = &fetched
            && error.code != ErrorCode::Superseded
        {
            log_text(&format!(
                "a video's sound could not be added ({:?}): {}",
                error.code, error.details
            ));
        }
        (addition, fetched)
    })
    .await
    .map_err(CommandError::internal)?;
    land_sound(&state, fetched?, addition.landing())
}

/// Stops a search, a listening, a sound being added, or all of them.
#[tauri::command]
pub async fn stop_sound_work(state: State<'_, MobileState>, work: SoundWork) -> CommandResult<()> {
    state.sound_search.stop(&work);
    Ok(())
}

/// The credits owed for the sounds the project of `opening_identity` plays.
#[tauri::command]
pub async fn project_sound_credits(
    state: State<'_, MobileState>,
    opening_identity: u64,
) -> CommandResult<ProjectSoundCredits> {
    let (project, _) = state.editor.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(Some(opening_identity))
    })?;
    tauri::async_runtime::spawn_blocking(move || sound_search::project_sound_credits(&project))
        .await
        .map_err(CommandError::internal)
}

/// Starts adding a sound to the open project, held meanwhile: whatever replaces
/// it then stops this addition ([`MobileState::replace_project`]).
///
/// # Errors
///
/// When no project is open, or [`sound_search::SoundSearch::start_adding`]'s.
pub fn start_adding_sound(
    state: &MobileState,
    request: &AddFoundSoundRequest,
) -> CommandResult<SoundAddition> {
    state.editor.with_open_project(|open_project| {
        state
            .sound_search
            .start_adding(open_project, request, state.folders.media_folder())
    })
}

/// Starts adding the sound of a video, as [`start_adding_sound`] does for a sound
/// that was found.
///
/// # Errors
///
/// When no project is open, or
/// [`sound_search::SoundSearch::start_adding_video`]'s.
pub fn start_adding_video(
    state: &MobileState,
    request: &AddVideoSoundRequest,
) -> CommandResult<VideoSoundAddition> {
    state.editor.with_open_project(|open_project| {
        state
            .sound_search
            .start_adding_video(open_project, request, state.folders.media_folder())
    })
}

/// Puts a sound whose file is on the phone on the timeline, and in the preview.
///
/// # Errors
///
/// When no project is open, or [`FetchedSound::add_to`]'s: its file is removed
/// then.
pub fn land_sound(
    state: &MobileState,
    fetched: FetchedSound,
    landing: &SoundLanding,
) -> CommandResult<EditResponse> {
    state.editor.with_open_project(|open_project| {
        let response = fetched.add_to(open_project, landing)?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(response)
    })
}

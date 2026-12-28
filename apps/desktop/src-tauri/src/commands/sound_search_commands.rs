//! Commands of the library's *Sounds* tab (decision record 0156): look for music
//! and sound effects on the internet, listen to one, add it to the project, and
//! write the credits of those it plays. Also the sound of a YouTube video whose
//! link was pasted there (decision record 0161).
//!
//! The mobile app has the same commands, with the same names and answers, so
//! that both front ends share one file (`src/lib/sounds/soundSearch.ts`); it has
//! none for the links, which need yt-dlp.

use std::sync::Arc;

use tauri::State;
use tauri::ipc::{Channel, Response};

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::editing::EditResponse;
use crate::sound_files::sounds_folder_beside;
use crate::sound_search::{
    self, AddFoundSoundRequest, ProjectSoundCredits, SoundAdditionProgress, SoundSearchEvent,
    SoundSearchRequest, SoundWork,
};
use crate::video_sounds::{AddVideoSoundRequest, VideoLinkView, VideoSoundProgress};

/// Looks for sounds, sending them through `on_event` as the sites answer. A
/// newer search stops this one. Answers once every site has answered or
/// failed: the event `done` comes before.
#[tauri::command]
pub async fn search_sounds(
    state: State<'_, AppState>,
    request: SoundSearchRequest,
    on_event: Channel<SoundSearchEvent>,
) -> CommandResult<()> {
    let sounds = Arc::clone(&state.sound_search);
    tauri::async_runtime::spawn_blocking(move || {
        sounds.search(&request, |event| {
            // The page may have closed meanwhile: nobody is listening then.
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
    state: State<'_, AppState>,
    sound_id: String,
) -> CommandResult<Response> {
    let sounds = Arc::clone(&state.sound_search);
    let heard = tauri::async_runtime::spawn_blocking(move || sounds.listen(&sound_id))
        .await
        .map_err(CommandError::internal)??;
    Ok(Response::new(heard.bytes.clone()))
}

/// Fetches a sound into the folder beside the project's file, then puts it on
/// the timeline in one undo step. Refused when another project was opened
/// meanwhile. `on_progress` receives how much of the file is there.
#[tauri::command]
pub async fn add_found_sound(
    state: State<'_, AppState>,
    request: AddFoundSoundRequest,
    on_progress: Channel<SoundAdditionProgress>,
) -> CommandResult<EditResponse> {
    // Started with the project held: see `SoundSearch::start_adding`.
    let addition = state.with_open_project(|open_project| {
        let sounds_folder = sounds_folder_beside(open_project.file_path());
        state
            .sound_search
            .start_adding(open_project, &request, sounds_folder)
    })?;
    let sounds = Arc::clone(&state.sound_search);
    let backend = Arc::clone(&state.backend);
    let (addition, fetched) = tauri::async_runtime::spawn_blocking(move || {
        let fetched = sounds.fetch_file(&addition, backend.as_ref(), |progress| {
            // The page may have closed meanwhile: nobody is listening then.
            let _ = on_progress.send(progress);
        });
        (addition, fetched)
    })
    .await
    .map_err(CommandError::internal)?;
    let fetched = fetched?;
    state.with_open_project(|open_project| fetched.add_to(open_project, addition.landing()))
}

/// Stops a search, a listening, a sound being added, or all of them.
#[tauri::command]
pub async fn stop_sound_work(state: State<'_, AppState>, work: SoundWork) -> CommandResult<()> {
    state.sound_search.stop(&work);
    Ok(())
}

/// The credits owed for the sounds the project of `opening_identity` plays.
#[tauri::command]
pub async fn project_sound_credits(
    state: State<'_, AppState>,
    opening_identity: u64,
) -> CommandResult<ProjectSoundCredits> {
    let (project, _) = state.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(Some(opening_identity))
    })?;
    tauri::async_runtime::spawn_blocking(move || sound_search::project_sound_credits(&project))
        .await
        .map_err(CommandError::internal)
}

/// What the link in `text` leads to; `None` when it is not a YouTube video's.
/// Asks nothing on the internet.
#[tauri::command]
pub async fn read_video_link(
    state: State<'_, AppState>,
    text: String,
) -> CommandResult<Option<VideoLinkView>> {
    Ok(state.sound_search.read_video_link(&text))
}

/// Fetches a video's sound, turns it into an MP3 file in the folder beside the
/// project's, then puts it on the timeline in one undo step. Refused when
/// another project was opened meanwhile. `on_progress` receives each step.
#[tauri::command]
pub async fn add_video_sound(
    state: State<'_, AppState>,
    request: AddVideoSoundRequest,
    on_progress: Channel<VideoSoundProgress>,
) -> CommandResult<EditResponse> {
    // Started with the project held: see `SoundSearch::start_adding`.
    let addition = state.with_open_project(|open_project| {
        let sounds_folder = sounds_folder_beside(open_project.file_path());
        state
            .sound_search
            .start_adding_video(open_project, &request, sounds_folder)
    })?;
    let sounds = Arc::clone(&state.sound_search);
    let backend = Arc::clone(&state.backend);
    let (addition, fetched) = tauri::async_runtime::spawn_blocking(move || {
        let fetched = sounds.fetch_video_sound(&addition, backend.as_ref(), |progress| {
            // The page may have closed meanwhile: nobody is listening then.
            let _ = on_progress.send(progress);
        });
        (addition, fetched)
    })
    .await
    .map_err(CommandError::internal)?;
    let fetched = fetched?;
    state.with_open_project(|open_project| fetched.add_to(open_project, addition.landing()))
}

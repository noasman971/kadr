//! Closing the window: at once when the project is on the disk, else as soon as
//! it is (decision record 0076).
//!
//! An edit is answered before the project is written. A window closed just after
//! one stays until the last save has ended, without freezing: the wait is on
//! another thread. When the last changes cannot be saved, the window stays open
//! and the front end asks the user what to do ([`CLOSE_REFUSED_EVENT`]), who may
//! save the project elsewhere or leave without them ([`close_window`]).

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{Emitter, Manager, State, Window, WindowEvent};

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::project_commands::finish_saving_open_project;

/// The event telling the front end that the window was asked to close and stays
/// open: the last changes could not be saved. It carries the [`CommandError`].
pub const CLOSE_REFUSED_EVENT: &str = "window-close-refused";

/// Whether the window waits for a save to close.
#[derive(Debug, Default)]
pub struct WindowClosing {
    is_waiting: AtomicBool,
}

/// Holds back the closing of `window` while the project is not on the disk.
pub fn handle_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if can_close_at_once(&window.state::<AppState>()) {
        return;
    }
    api.prevent_close();
    let app = window.app_handle().clone();
    let window = window.clone();
    tauri::async_runtime::spawn_blocking(move || {
        close_once_saved(
            &app.state::<AppState>(),
            // `close` would ask again: a change made meanwhile is waited for
            // when the app exits.
            || {
                let _ = window.destroy();
            },
            |error| {
                let _ = window.emit(CLOSE_REFUSED_EVENT, error);
            },
        );
    });
}

/// Whether nothing waits to be written. Never waits: it runs on the window's own
/// thread, and a project held by a change under way answers "no".
fn can_close_at_once(state: &AppState) -> bool {
    match state.open_project.try_lock() {
        Ok(slot) => slot
            .as_ref()
            .is_none_or(|open_project| !open_project.saving().has_unsaved_changes()),
        Err(_) => false,
    }
}

/// Waits until the open project is on the disk, then closes the window, or says
/// why it stays open. A second request made meanwhile (the user clicks again)
/// adds nothing to the first.
fn close_once_saved(
    state: &AppState,
    close: impl FnOnce(),
    say_it_stays_open: impl FnOnce(CommandError),
) {
    if state.window_closing.is_waiting.swap(true, Ordering::SeqCst) {
        return;
    }
    let saved = finish_saving_open_project(state);
    // Before the answer: the next request is another one.
    state
        .window_closing
        .is_waiting
        .store(false, Ordering::SeqCst);
    match saved {
        Ok(()) => close(),
        Err(error) => say_it_stays_open(error),
    }
}

/// Closes the window, as its close button does, for the front end that asked the
/// user what to do with changes that could not be saved: with `leaves_unsaved`,
/// they are lost.
///
/// # Errors
///
/// When the window cannot be closed.
#[tauri::command]
pub async fn close_window(
    window: Window,
    state: State<'_, AppState>,
    leaves_unsaved: bool,
) -> CommandResult<()> {
    if leaves_unsaved {
        give_up_saving(&state);
    }
    window.close().map_err(CommandError::internal)
}

/// Leaves the open project's file as it is on the disk.
fn give_up_saving(state: &AppState) {
    if let Some(open_project) = state.lock_open_project().as_mut() {
        open_project.give_up_saving();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;

    use kadr_core::commands::{AddTrack, TrackPosition};
    use kadr_core::project::ProjectSettings;
    use kadr_core::timeline::TrackKind;
    use kadr_engine::project_files::load_project_file;

    use super::*;
    use crate::command_error::ErrorCode;
    use crate::open_project::OpenProject;

    /// The app's state, with a new project, `Interview.kadr`, open.
    fn app_state_with_a_project(folder: &Path) -> AppState {
        let state = AppState::for_tests(folder);
        *state.lock_open_project() = Some(
            OpenProject::create(
                folder.join("Interview.kadr"),
                ProjectSettings::landscape_1080p(),
                false,
            )
            .unwrap(),
        );
        state
    }

    fn add_a_track(state: &AppState) {
        state
            .with_open_project(|open_project| {
                open_project.edit(|session, _| {
                    session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                })
            })
            .unwrap();
    }

    fn tracks_saved_in(folder: &Path) -> usize {
        let project = load_project_file(&folder.join("Interview.kadr")).unwrap();
        project.timeline().tracks().len()
    }

    /// Asks to close: `Ok` when the window closes, the error told otherwise.
    fn ask_to_close(state: &AppState) -> Result<(), CommandError> {
        let answer = Mutex::new(None);
        close_once_saved(
            state,
            || *answer.lock().unwrap() = Some(Ok(())),
            |error| *answer.lock().unwrap() = Some(Err(error)),
        );
        answer.into_inner().unwrap().unwrap()
    }

    #[test]
    fn the_window_closes_at_once_only_when_everything_is_on_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let state = AppState::for_tests(folder.path());
        assert!(can_close_at_once(&state), "no project is open");
        let state = app_state_with_a_project(folder.path());
        assert!(can_close_at_once(&state));

        // A change under way holds the project: the window must not freeze.
        let held = state.lock_open_project();
        assert!(!can_close_at_once(&state));
        drop(held);

        std::fs::create_dir(folder.path().join("Interview.kadr.saving")).unwrap();
        add_a_track(&state);
        assert!(!can_close_at_once(&state), "waiting, or not saved");
    }

    #[test]
    fn a_window_closed_just_after_a_change_closes_once_it_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        for count in 1..=20 {
            add_a_track(&state);
            ask_to_close(&state).unwrap();
            assert_eq!(tracks_saved_in(folder.path()), count);
            assert!(can_close_at_once(&state));
        }
    }

    #[test]
    fn a_window_whose_project_cannot_be_saved_stays_open_and_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let obstacle = folder.path().join("Interview.kadr.saving");
        std::fs::create_dir(&obstacle).unwrap();
        add_a_track(&state);
        for _ in 0..2 {
            let error = ask_to_close(&state).unwrap_err();
            assert_eq!(error.code, ErrorCode::ProjectFileNotSaved);
        }

        // The user leaves without the last change: it is not written after all.
        give_up_saving(&state);
        assert!(can_close_at_once(&state));
        std::fs::remove_dir(&obstacle).unwrap();
        finish_saving_open_project(&state).unwrap();
        assert_eq!(tracks_saved_in(folder.path()), 0);
    }

    #[test]
    fn a_second_request_while_the_first_one_waits_adds_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        std::thread::scope(|scope| {
            // The project is held: the first request waits for it.
            let held = state.lock_open_project();
            let first = scope.spawn(|| ask_to_close(&state));
            while !state.window_closing.is_waiting.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            close_once_saved(
                &state,
                || panic!("closed by the second request"),
                |_| panic!("asked by the second request"),
            );
            drop(held);
            assert_eq!(first.join().unwrap(), Ok(()));
        });
        assert_eq!(ask_to_close(&state), Ok(()), "the next request is heard");
    }
}

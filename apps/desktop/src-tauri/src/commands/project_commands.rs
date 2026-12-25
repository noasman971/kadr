//! Commands that create, open, rename and close projects.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kadr_app_backend::known_files::MissingFileMarks;
use kadr_app_backend::project_writer::ProjectSaving;
use kadr_core::project::ProjectSettings;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::open_project::{OpenProject, PROJECT_FILE_EXTENSION};
use crate::project_view::ProjectView;
use crate::recent_projects::{
    RecentProject, forget_recent_project, load_recent_projects, remember_recent_project,
};

/// The format chosen on the home screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectFormatChoice {
    /// Like the first video placed (1920 × 1080 until then).
    Automatic,
    /// 1920 × 1080.
    Landscape,
    /// 1080 × 1920.
    Vertical,
    /// 1080 × 1080.
    Square,
}

impl ProjectFormatChoice {
    fn settings(self) -> ProjectSettings {
        match self {
            Self::Automatic | Self::Landscape => ProjectSettings::landscape_1080p(),
            Self::Vertical => ProjectSettings::vertical_1080x1920(),
            Self::Square => ProjectSettings::square_1080(),
        }
    }
}

/// The recently opened projects, most recent first.
#[tauri::command]
pub async fn list_recent_projects(state: State<'_, AppState>) -> CommandResult<Vec<RecentProject>> {
    Ok(load_recent_projects(&state.configuration_folder))
}

/// Removes a project from the recent list (the file is not touched).
#[tauri::command]
pub async fn forget_recent(state: State<'_, AppState>, file_path: String) -> CommandResult<()> {
    forget_recent_project(&state.configuration_folder, Path::new(&file_path))
        .map_err(CommandError::internal)
}

/// Creates a project named `name` (or `name 2`, `name 3`… if taken) in the
/// projects folder, and opens it.
#[tauri::command]
pub async fn create_project(
    state: State<'_, AppState>,
    name: String,
    format: ProjectFormatChoice,
) -> CommandResult<ProjectView> {
    let file_path = free_project_path(&state.projects_folder, &name);
    let open_project = OpenProject::create(
        file_path,
        format.settings(),
        format == ProjectFormatChoice::Automatic,
    )?;
    make_current(&state, open_project, None)
}

/// Opens the project saved in `file_path`.
#[tauri::command]
pub async fn open_project(
    state: State<'_, AppState>,
    file_path: String,
) -> CommandResult<ProjectView> {
    let open_project = OpenProject::open(PathBuf::from(file_path), &|media_path| {
        state.backend.describe_video_stream(media_path).ok()
    })?;
    make_current(&state, open_project, None)
}

/// The open project's view, or `None` when no project is open.
#[tauri::command]
pub async fn get_project_view(state: State<'_, AppState>) -> CommandResult<Option<ProjectView>> {
    Ok(state.lock_open_project().as_ref().map(OpenProject::view))
}

/// Closes the open project once it is saved, stopping its analyses. A project
/// whose last changes cannot be saved is refused and stays open, unless the user
/// chose to lose them (`leaves_unsaved`).
#[tauri::command]
pub async fn close_project(state: State<'_, AppState>, leaves_unsaved: bool) -> CommandResult<()> {
    close_open_project(&state, leaves_unsaved)
}

/// Closes the open project, then stops its analyses, in that order (as
/// `claude_link.rs` does): a start that takes the project before it is closed
/// has its analysis stopped, one that takes it after finds no project.
fn close_open_project(state: &AppState, leaves_unsaved: bool) -> CommandResult<()> {
    {
        // Held until the project is on the disk: an app that exits meanwhile
        // waits here for it (`finish_saving_open_project`).
        let mut slot = state.lock_open_project();
        if let Some(open_project) = slot.as_mut() {
            if leaves_unsaved {
                open_project.give_up_saving();
            } else {
                save_before_leaving(open_project)?;
            }
        }
        *slot = None;
    }
    state.stop_analyses_of_open_project();
    Ok(())
}

/// Saves a project about to be closed or replaced
/// ([`OpenProject::save_before_leaving`]).
fn save_before_leaving(open_project: &mut OpenProject) -> CommandResult<()> {
    open_project
        .save_before_leaving()
        .map_err(|reason| not_saved(reason, open_project.file_path()))
}

/// The error telling that the project of `file_path` could not be saved.
fn not_saved(reason: String, file_path: &Path) -> CommandError {
    CommandError::new(ErrorCode::ProjectFileNotSaved, reason).about_file(file_path)
}

/// Renames the open project (and its file).
#[tauri::command]
pub async fn rename_project(
    state: State<'_, AppState>,
    new_name: String,
) -> CommandResult<ProjectView> {
    state.with_open_project(|open_project| {
        let previous_path = open_project.file_path().to_path_buf();
        open_project.rename(&new_name)?;
        let _ = remember_recent_project(
            &state.configuration_folder,
            open_project.file_path(),
            Some(&previous_path),
        );
        Ok(open_project.view())
    })
}

/// Saves the open project to `file_path`, which becomes its file.
#[tauri::command]
pub async fn save_project_as(
    state: State<'_, AppState>,
    file_path: String,
) -> CommandResult<ProjectView> {
    let mut file_path = PathBuf::from(file_path);
    if file_path.extension().is_none() {
        file_path.set_extension(PROJECT_FILE_EXTENSION);
    }
    state.with_open_project(|open_project| {
        open_project.save_as(file_path)?;
        let _ =
            remember_recent_project(&state.configuration_folder, open_project.file_path(), None);
        Ok(open_project.view())
    })
}

/// Saves the open project now (it is saved after every change anyway; this
/// retries after a failure).
#[tauri::command]
pub async fn save_project(state: State<'_, AppState>) -> CommandResult<ProjectView> {
    state.with_open_project(|open_project| {
        open_project
            .save()
            .map_err(|reason| not_saved(reason, open_project.file_path()))?;
        Ok(open_project.view())
    })
}

/// Waits until the open project is on the disk, trying a failed save once more,
/// before the front end leaves the project: it says so, and stays, when the last
/// changes cannot be saved. Does not hold the project meanwhile.
#[tauri::command]
pub async fn finish_saving(app: AppHandle) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        finish_saving_open_project(&app.state::<AppState>())
    })
    .await
    .map_err(CommandError::internal)?
}

/// The longest the front end waits to know whether its view is right about the
/// missing files. A disk slower than that is asked again by a later view; a save
/// that fails must be told soon.
const LONGEST_WAIT_FOR_MISSING_FILES: Duration = Duration::from_secs(1);

/// How the saving of the changes made so far ended, once it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOutcome {
    /// The opening saved (`ProjectView::opening_identity`).
    pub opening_identity: u64,
    /// Why the project could not be saved, if it could not.
    pub save_failure: Option<String>,
    /// Whether a file the last view shows was lost or found since: the front end
    /// asks for a new view.
    pub missing_files_changed: bool,
}

/// Waits until the changes made so far are saved, and until the disk says which
/// files are missing, without holding the project:
/// an edit is answered before its file is written (decision record 0076), and
/// the window must not say *Saved* when it was not. `None` when no project is
/// open.
#[tauri::command]
pub async fn wait_until_saved(state: State<'_, AppState>) -> CommandResult<Option<SaveOutcome>> {
    let Some((opening_identity, saving, marks)) = to_wait_for_in_open_project(&state) else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || {
        Some(outcome_of(opening_identity, &saving, &marks))
    })
    .await
    .map_err(CommandError::internal)
}

/// Waits for `saving` to end, then for the disk to say whether `marks` are right.
fn outcome_of(
    opening_identity: u64,
    saving: &ProjectSaving,
    marks: &MissingFileMarks,
) -> SaveOutcome {
    SaveOutcome {
        opening_identity,
        save_failure: saving.outcome(),
        missing_files_changed: marks.changed_since_the_last_view(LONGEST_WAIT_FOR_MISSING_FILES),
    }
}

/// The open project's opening, its saving and its missing files, with the project
/// let go.
fn to_wait_for_in_open_project(state: &AppState) -> Option<(u64, ProjectSaving, MissingFileMarks)> {
    let open_project = state.lock_open_project();
    let open_project = open_project.as_ref()?;
    Some((
        open_project.identity(),
        open_project.saving(),
        open_project.missing_file_marks(),
    ))
}

/// Waits until the open project is on the disk, trying a failed save once more:
/// for the window or the app about to close. A project being closed or replaced
/// is waited for too: it is held until it is saved.
///
/// # Errors
///
/// When the last changes cannot be saved.
pub fn finish_saving_open_project(state: &AppState) -> CommandResult<()> {
    let open = state.lock_open_project().as_ref().map(|open_project| {
        (
            open_project.saving(),
            open_project.file_path().to_path_buf(),
        )
    });
    match open {
        Some((saving, file_path)) => saving
            .finish()
            .map_err(|reason| not_saved(reason, &file_path)),
        None => Ok(()),
    }
}

/// Makes `open_project` the current project and adds it to the recent list.
/// The previous project's analyses stop: their results could not be added to
/// it any more. A previous project whose last changes cannot be saved stays the
/// current one, and `open_project` is refused.
fn make_current(
    state: &AppState,
    open_project: OpenProject,
    previous_path: Option<&Path>,
) -> CommandResult<ProjectView> {
    let file_path = open_project.file_path().to_path_buf();
    let view = open_project.view();
    {
        let mut slot = state.lock_open_project();
        if let Some(previous) = slot.as_mut() {
            save_before_leaving(previous)?;
        }
        *slot = Some(open_project);
    }
    // Replace, then stop (as `claude_link.rs` does): a start that takes the
    // project before it is replaced has its analysis stopped, and one that
    // takes it after finds another opening and is refused.
    state.stop_analyses_of_open_project();
    state.notice_media_of_open_project();
    let _ = remember_recent_project(&state.configuration_folder, &file_path, previous_path);
    Ok(view)
}

/// `folder/name.kadr`, or `folder/name 2.kadr`… for the first name not taken.
fn free_project_path(folder: &Path, name: &str) -> PathBuf {
    let base_name = sanitized_file_name(name);
    let mut candidate = folder.join(format!("{base_name}.{PROJECT_FILE_EXTENSION}"));
    let mut number = 2;
    while candidate.exists() {
        candidate = folder.join(format!("{base_name} {number}.{PROJECT_FILE_EXTENSION}"));
        number += 1;
    }
    candidate
}

/// `name` without the characters file names cannot hold; "Kadr" if nothing is left.
fn sanitized_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|character| {
            !matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            )
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Kadr".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use kadr_core::commands::{AddTrack, ImportMedia, TrackPosition};
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::time::TimeSpan;
    use kadr_core::timeline::TrackKind;
    use kadr_engine::project_files::load_project_file;

    use super::*;

    #[test]
    fn taken_names_get_a_number() {
        let folder = tempfile::tempdir().unwrap();
        let first = free_project_path(folder.path(), "Untitled project");
        assert_eq!(first, folder.path().join("Untitled project.kadr"));
        std::fs::write(&first, "{}").unwrap();
        assert_eq!(
            free_project_path(folder.path(), "Untitled project"),
            folder.path().join("Untitled project 2.kadr")
        );
    }

    /// The app's state, with a new project, `Interview.kadr`, open.
    fn app_state_with_a_project(folder: &Path) -> AppState {
        let state = AppState::for_tests(folder);
        *state.lock_open_project() = Some(new_project(folder, "Interview.kadr"));
        state
    }

    fn new_project(folder: &Path, file_name: &str) -> OpenProject {
        OpenProject::create(
            folder.join(file_name),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap()
    }

    /// Runs `change` on another thread while this one holds the project, and
    /// meanwhile takes a transcription ticket, as a start holding the project
    /// does. The wait gives `change` time to do whatever it does before it
    /// needs the project. Returns whether that ticket is still wanted.
    fn ticket_taken_during(state: &AppState, change: impl FnOnce() + Send) -> bool {
        std::thread::scope(|scope| {
            let slot = state.lock_open_project();
            let changing = scope.spawn(change);
            std::thread::sleep(std::time::Duration::from_millis(200));
            let ticket = state.transcriptions.start_new();
            drop(slot);
            changing.join().unwrap();
            ticket.is_still_wanted()
        })
    }

    /// Adds tracks to the open project of `state`, as edits do.
    fn add_tracks(state: &AppState, count: usize) {
        for _ in 0..count {
            state
                .with_open_project(|open_project| {
                    open_project.edit(|session, _| {
                        session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                    })
                })
                .unwrap();
        }
    }

    fn tracks_saved_in(file_path: &Path) -> usize {
        let project = load_project_file(file_path).unwrap();
        project.timeline().tracks().len()
    }

    #[test]
    fn the_end_of_a_save_says_that_a_file_was_lost_since_the_view() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let song = MediaAssetDescription {
            file_path: folder.path().join("deleted just after its import.mp3"),
            display_name: "song".to_string(),
            kind: MediaKind::Audio,
            duration: Some(TimeSpan::from_whole_seconds(4)),
            picture_size: None,
            frame_rate: None,
            audio_format: Some(AudioFormat {
                sample_rate_in_hertz: 48_000,
                channel_count: 2,
            }),
        };
        let shows_it_missing = || {
            state
                .with_open_project(|open_project| Ok(open_project.view().media[0].is_missing))
                .unwrap()
        };
        let says_a_file_changed = || {
            let (opening, saving, marks) = to_wait_for_in_open_project(&state).unwrap();
            let outcome = outcome_of(opening, &saving, &marks);
            assert_eq!(outcome.save_failure, None);
            outcome.missing_files_changed
        };
        state
            .with_open_project(|open_project| {
                open_project.edit(|session, _| session.execute(ImportMedia::new(song.clone())))
            })
            .unwrap();
        // The first view does not wait for the disk: it may say either.
        shows_it_missing();
        // Several times: a very busy computer may take more than one wait.
        assert!((0..30).any(|_| says_a_file_changed()));
        assert!(shows_it_missing());
        assert!(!says_a_file_changed());
    }

    #[test]
    fn closing_a_project_waits_until_its_last_change_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        add_tracks(&state, 12);
        close_open_project(&state, false).unwrap();
        assert_eq!(tracks_saved_in(&folder.path().join("Interview.kadr")), 12);
    }

    #[test]
    fn an_app_that_exits_while_its_project_closes_waits_until_it_is_saved() {
        // The user goes home, then closes the window at once: ten times, for the
        // exit to come at any moment of the closing.
        for _ in 0..10 {
            let folder = tempfile::tempdir().unwrap();
            let state = app_state_with_a_project(folder.path());
            add_tracks(&state, 40);
            std::thread::scope(|scope| {
                let closing = scope.spawn(|| close_open_project(&state, false));
                while state.lock_open_project().is_some() {
                    std::thread::yield_now();
                }
                finish_saving_open_project(&state).unwrap();
                // The program ends here: what is not written now never is.
                assert_eq!(tracks_saved_in(&folder.path().join("Interview.kadr")), 40);
                closing.join().unwrap().unwrap();
            });
        }
    }

    /// Makes `Interview.kadr` impossible to write until the folder answered is
    /// removed: it stands where the temporary file goes.
    fn keep_from_saving(folder: &Path) -> PathBuf {
        let obstacle = folder.join("Interview.kadr.saving");
        std::fs::create_dir(&obstacle).unwrap();
        obstacle
    }

    fn is_open(state: &AppState, file_name: &str) -> bool {
        let slot = state.lock_open_project();
        slot.as_ref()
            .is_some_and(|open_project| open_project.file_path().ends_with(file_name))
    }

    #[test]
    fn a_project_that_cannot_be_saved_stays_open_unless_the_user_gives_it_up() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let obstacle = keep_from_saving(folder.path());
        add_tracks(&state, 1);

        for refused in [
            finish_saving_open_project(&state),
            close_open_project(&state, false),
            make_current(&state, new_project(folder.path(), "Trip.kadr"), None).map(drop),
        ] {
            let error = refused.unwrap_err();
            assert_eq!(error.code, ErrorCode::ProjectFileNotSaved);
            assert_eq!(error.file_name.as_deref(), Some("Interview.kadr"));
            assert!(is_open(&state, "Interview.kadr"));
        }

        close_open_project(&state, true).unwrap();
        assert!(state.lock_open_project().is_none());
        std::fs::remove_dir(&obstacle).unwrap();
        assert_eq!(tracks_saved_in(&folder.path().join("Interview.kadr")), 0);
    }

    #[test]
    fn a_project_that_can_be_saved_again_closes_with_its_changes() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let obstacle = keep_from_saving(folder.path());
        add_tracks(&state, 2);
        assert!(close_open_project(&state, false).is_err());
        std::fs::remove_dir(&obstacle).unwrap();
        close_open_project(&state, false).unwrap();
        assert_eq!(tracks_saved_in(&folder.path().join("Interview.kadr")), 2);
    }

    #[test]
    fn a_project_without_changes_closes_even_when_its_disk_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        keep_from_saving(folder.path());
        close_open_project(&state, false).unwrap();
        assert!(state.lock_open_project().is_none());
    }

    #[test]
    fn opening_another_project_waits_until_the_last_change_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let trip = new_project(folder.path(), "Trip.kadr");
        add_tracks(&state, 12);
        make_current(&state, trip, None).unwrap();
        assert!(is_open(&state, "Trip.kadr"));
        assert_eq!(tracks_saved_in(&folder.path().join("Interview.kadr")), 12);
    }

    #[test]
    fn leaving_the_app_waits_until_the_last_change_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        add_tracks(&state, 12);
        finish_saving_open_project(&state).unwrap();
        assert_eq!(tracks_saved_in(&folder.path().join("Interview.kadr")), 12);

        close_open_project(&state, false).unwrap();
        finish_saving_open_project(&state).unwrap();
    }

    #[test]
    fn an_analysis_started_while_another_project_opens_is_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let trip = new_project(folder.path(), "Trip.kadr");
        let still_wanted = ticket_taken_during(&state, || {
            make_current(&state, trip, None).unwrap();
        });
        assert!(!still_wanted, "the interview's transcription goes on");
    }

    #[test]
    fn an_analysis_started_while_the_project_closes_is_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let still_wanted = ticket_taken_during(&state, || {
            close_open_project(&state, false).unwrap();
        });
        assert!(!still_wanted, "the closed project's transcription goes on");
        assert!(state.lock_open_project().is_none());
    }

    #[test]
    fn file_names_lose_forbidden_characters() {
        assert_eq!(sanitized_file_name("a/b:c?"), "abc");
        assert_eq!(sanitized_file_name("  ?? "), "Kadr");
    }
}

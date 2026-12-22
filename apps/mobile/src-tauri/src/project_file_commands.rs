//! Renaming and deleting projects from the home screen (decision record 0144),
//! and the picture each one shows there (decision record 0145).
//!
//! Renaming and deleting work on the project files of the app's folder, by plain file name, and
//! refuse the project being edited: the home screen closes it first. The
//! videos, photos and sounds a project uses stay in the media folder, where
//! other projects may use them, and its exports stay where they are.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::media_workers::{LARGEST_THUMBNAIL_SIDE_IN_PIXELS, bounded_size};
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_core::timeline::TrackKind;
use kadr_engine::project_files::load_project_file;
use tauri::State;
use tauri::ipc::Response;

use crate::app_state::MobileState;
use crate::editor::Editor;
use crate::editor_commands::run_blocking;

/// Renames the project file `file_name` of the projects' folder to
/// `new_name` and answers its new file name.
///
/// # Errors
///
/// When the project is open or does not exist, when another project has that
/// name, or when no file can be called that.
#[tauri::command]
pub async fn rename_project(
    state: State<'_, MobileState>,
    file_name: String,
    new_name: String,
) -> CommandResult<String> {
    let folders = state.folders.clone();
    let editor = Arc::clone(&state.editor);
    run_blocking(move || {
        with_project_closed(&editor, &folders.project_path(&file_name)?, || {
            folders.rename_project(&file_name, &new_name)
        })
    })
    .await
}

/// Deletes the project file `file_name` of the projects' folder, for good. The
/// front end asks the user first.
///
/// # Errors
///
/// When the project is open or does not exist, or cannot be deleted.
#[tauri::command]
pub async fn delete_project(state: State<'_, MobileState>, file_name: String) -> CommandResult<()> {
    let folders = state.folders.clone();
    let editor = Arc::clone(&state.editor);
    run_blocking(move || {
        with_project_closed(&editor, &folders.project_path(&file_name)?, || {
            folders.delete_project(&file_name)
        })
    })
    .await
}

/// The picture the home screen shows for the project file `file_name`: the
/// start of its first clip, within `max_width` × `max_height` pixels, as
/// `get_thumbnail` answers it. The project is only read, never opened. The home
/// screen asks for every cover at once, the ones in sight first: they are made
/// in that order, whichever project is read first.
///
/// # Errors
///
/// When the project does not exist or cannot be read, when it shows no video
/// nor photo, or when its first clip's file cannot be read.
#[tauri::command]
pub async fn get_project_cover(
    state: State<'_, MobileState>,
    file_name: String,
    max_width: u32,
    max_height: u32,
) -> CommandResult<Response> {
    let turn = state.thumbnails.take_cover_turn();
    let project_path = state.folders.project_path(&file_name)?;
    let (media_path, source_time) = run_blocking(move || {
        let project = load_project_file(&project_path).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileUnreadable, error).about_file(&project_path)
        })?;
        cover_of(&project).ok_or_else(|| {
            CommandError::new(
                ErrorCode::PreviewFailed,
                format!("{} shows no picture", project_path.display()),
            )
        })
    })
    .await?;
    let answer = state.thumbnails.request_cover(
        turn,
        media_path,
        source_time,
        bounded_size(max_width, max_height, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
    );
    let bytes = run_blocking(move || {
        answer
            .recv()
            .map_err(|_| CommandError::internal("the thumbnail thread did not answer"))?
    })
    .await?;
    Ok(Response::new(bytes))
}

/// The file, and the moment of it, that `project` shows first: its earliest
/// video, photo or freeze frame, on the lowest track when two start together.
fn cover_of(project: &Project) -> Option<(PathBuf, Timestamp)> {
    let clip = project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| track.clips())
        .filter(|clip| clip.media_asset_id().is_some())
        .min_by_key(|clip| clip.timeline_start)?;
    let media_asset = project.media_asset(clip.media_asset_id()?)?;
    Some((
        media_asset.description.file_path.clone(),
        clip.source_time_at(clip.timeline_start)?,
    ))
}

/// Runs `change` on the project file `project_path` while no project can be
/// opened or saved, refusing the open one: its next save would bring a renamed
/// or deleted file back.
fn with_project_closed<Output>(
    editor: &Editor,
    project_path: &Path,
    change: impl FnOnce() -> CommandResult<Output>,
) -> CommandResult<Output> {
    let open_project = editor.lock();
    if open_project
        .as_ref()
        .is_some_and(|open_project| open_project.file_path() == project_path)
    {
        return Err(CommandError::internal(format!(
            "{} is being edited: close it first",
            project_path.display()
        )));
    }
    change()
}

#[cfg(test)]
mod tests {
    use kadr_app_backend::open_project::OpenProject;
    use kadr_core::project::ProjectSettings;

    use super::*;

    #[test]
    fn a_projects_cover_is_the_start_of_its_first_clip() {
        // Its first clip plays the interview backwards from 8 s to 2 s, so it
        // starts on the last moment before 8 s; a title starts with it.
        let interview = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../crates/kadr-core/tests/fixtures/vertical_interview_format_12.kadr");
        let project = load_project_file(&interview).unwrap();
        assert_eq!(
            cover_of(&project),
            Some((
                PathBuf::from("footage/interview.mp4"),
                Timestamp::from_ticks(8 * 705_600_000 - 1)
            ))
        );

        let empty = Project::new(ProjectSettings::landscape_1080p());
        assert_eq!(cover_of(&empty), None);
    }

    #[test]
    fn the_project_being_edited_is_neither_renamed_nor_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Holidays.kadr");
        let project = Project::new(ProjectSettings::landscape_1080p());
        let editor = Editor::default();
        editor.replace(Some(
            OpenProject::create_with_project(path.clone(), project, false).unwrap(),
        ));

        assert!(with_project_closed(&editor, &path, || Ok(())).is_err());
        assert!(with_project_closed(&editor, &folder.path().join("Other.kadr"), || Ok(())).is_ok());

        editor.replace(None);
        assert!(with_project_closed(&editor, &path, || Ok(())).is_ok());
    }
}

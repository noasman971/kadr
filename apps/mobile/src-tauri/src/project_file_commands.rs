//! Renaming and deleting projects from the home screen (decision record 0144).
//!
//! Both work on the project files of the app's folder, by plain file name, and
//! refuse the project being edited: the home screen closes it first. The
//! videos, photos and sounds a project uses stay in the media folder, where
//! other projects may use them, and its exports stay where they are.

use std::path::Path;
use std::sync::Arc;

use kadr_app_backend::command_error::{CommandError, CommandResult};
use tauri::State;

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
pub async fn delete_project(
    state: State<'_, MobileState>,
    file_name: String,
) -> CommandResult<()> {
    let folders = state.folders.clone();
    let editor = Arc::clone(&state.editor);
    run_blocking(move || {
        with_project_closed(&editor, &folders.project_path(&file_name)?, || {
            folders.delete_project(&file_name)
        })
    })
    .await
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
    use kadr_core::project::{Project, ProjectSettings};

    use super::*;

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
        assert!(
            with_project_closed(&editor, &folder.path().join("Other.kadr"), || Ok(())).is_ok()
        );

        editor.replace(None);
        assert!(with_project_closed(&editor, &path, || Ok(())).is_ok());
    }
}

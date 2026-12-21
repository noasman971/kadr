//! Subtitles from an `.srt` file (phase 9q, decision record 0143): the file
//! picker copies the chosen file into the app's imports folder (`pick_media`
//! with the `subtitles` kind), then [`import_subtitle_file`] reads it, adds
//! its cues on a new subtitle track as one undo step, and deletes the copy:
//! the project keeps the cues, not the file.

use std::path::Path;

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::editing::{EditResponse, import_subtitles};
use kadr_engine::subtitle_files::{read_subtitle_file, subtitle_track_name_for};
use tauri::State;

use crate::app_state::MobileState;

/// The extension of the subtitle files the phone imports.
const SUBTITLE_FILE_EXTENSION: &str = "srt";

/// Reads the imports folder's `.srt` file `file_name` (in the background),
/// deletes it, and adds its cues on a new subtitle track on top of the project
/// of `opening_identity` as one undo step ("importSubtitles"). A file of
/// another kind is deleted too, and refused.
#[tauri::command]
pub async fn import_subtitle_file(
    state: State<'_, MobileState>,
    file_name: String,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    let file_path = state.folders.imports_folder_file_path(&file_name)?;
    if !has_subtitle_file_extension(&file_path) {
        // The imports folder holds only copies made to be read once.
        let _ = std::fs::remove_file(&file_path);
        return Err(CommandError::new(
            ErrorCode::SubtitlesUnreadable,
            format!("{file_name} is not an .srt subtitle file"),
        )
        .about_file(&file_path));
    }
    let path_to_read = file_path.clone();
    let parsed = tauri::async_runtime::spawn_blocking(move || read_subtitle_file(&path_to_read))
        .await
        .map_err(CommandError::internal)?;
    // The copy served its purpose, read or not: the picker makes a new one
    // each time.
    let _ = std::fs::remove_file(&file_path);
    let parsed = parsed.map_err(|error| {
        CommandError::new(ErrorCode::SubtitlesUnreadable, error).about_file(&file_path)
    })?;
    let track_name = subtitle_track_name_for(&file_path);
    state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        let outcome = open_project.edit(|session, _| {
            import_subtitles(session, &track_name, &parsed.cues, parsed.warnings.clone())
        })?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })
}

/// Whether `path` ends with `.srt`, in any case.
fn has_subtitle_file_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(SUBTITLE_FILE_EXTENSION))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_srt_files_are_subtitle_files() {
        assert!(has_subtitle_file_extension(Path::new("talk.srt")));
        assert!(has_subtitle_file_extension(Path::new("TALK.SRT")));
        assert!(!has_subtitle_file_extension(Path::new("talk.mp4")));
        assert!(!has_subtitle_file_extension(Path::new("srt")));
    }
}

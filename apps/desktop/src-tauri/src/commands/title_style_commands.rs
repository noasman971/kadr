//! Commands for a title's look: the named styles (Kadr's built-in ones and
//! those the user saved, decision record 0091) and what the computer's fonts
//! offer (docs/ux.md, "Style a title").
//!
//! Saved styles live in `title-style-presets.json` in the app's configuration
//! folder, where `kadr-mcp` finds them too. Every command reads the file again:
//! Claude may have changed nothing there, but another Kadr window may have.

use std::path::{Path, PathBuf};

use kadr_core::clip::ClipContent;
use kadr_core::ids::ClipId;
use kadr_core::text_style::{TitleStylePreset, built_in_title_style_presets};
use kadr_engine::fonts::font_face_support;
use kadr_engine::title_style_presets::{
    PresetSaving, TITLE_STYLE_PRESETS_FILE_NAME, TitleStylePresetError,
    delete_saved_title_style_preset, find_title_style_preset, load_saved_title_style_presets,
    save_title_style_preset,
};
use serde::Serialize;
use tauri::State;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::commands::editing_commands::EditResponse;
use crate::editing::apply_title_style_preset;

/// One named style, for the picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleStyleEntry {
    /// A built-in style's id (`boldOutline`'s is `bold_outline`, which the
    /// front end translates), or the name the user gave.
    pub name: String,
    /// Whether it is one of Kadr's (it cannot be deleted).
    pub is_built_in: bool,
}

/// The styles on offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleStylesView {
    /// The built-in styles, then the saved ones.
    pub styles: Vec<TitleStyleEntry>,
    /// Saved styles this version cannot read (written by a newer Kadr).
    pub unreadable_count: usize,
    /// Why the saved styles are left out, when the file cannot be read.
    pub problem: Option<String>,
}

/// The answer to saving a style.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTitleStyleResponse {
    /// The styles on offer now.
    pub styles: TitleStylesView,
    /// Whether a saved style of that name was replaced.
    pub replaced: bool,
}

/// Which faces a font has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontFacesView {
    /// Whether the family is on this computer (another font is drawn instead).
    pub is_installed: bool,
    /// Whether bold is the font's own face (else Kadr thickens the letters).
    pub has_bold_face: bool,
    /// Whether italic is the font's own face (else Kadr slants the letters).
    pub has_italic_face: bool,
}

fn presets_file(state: &AppState) -> PathBuf {
    state
        .configuration_folder
        .join(TITLE_STYLE_PRESETS_FILE_NAME)
}

fn command_error(error: TitleStylePresetError) -> CommandError {
    let code = match error {
        TitleStylePresetError::InvalidName(_) | TitleStylePresetError::InvalidStyle(_) => {
            ErrorCode::TitleStyleRefused
        }
        TitleStylePresetError::NotFound(_) => ErrorCode::TitleStyleNotFound,
        TitleStylePresetError::File { .. } | TitleStylePresetError::Unreadable { .. } => {
            ErrorCode::TitleStylesUnusable
        }
    };
    CommandError::new(code, error)
}

/// The built-in styles, then those saved in `file_path`.
fn title_styles_in(file_path: &Path) -> TitleStylesView {
    let entry = |preset: TitleStylePreset, is_built_in| TitleStyleEntry {
        name: preset.name,
        is_built_in,
    };
    let mut styles: Vec<TitleStyleEntry> = built_in_title_style_presets()
        .into_iter()
        .map(|preset| entry(preset, true))
        .collect();
    match load_saved_title_style_presets(file_path) {
        Ok(saved) => {
            styles.extend(saved.presets.into_iter().map(|preset| entry(preset, false)));
            TitleStylesView {
                styles,
                unreadable_count: saved.unreadable_count,
                problem: None,
            }
        }
        Err(error) => TitleStylesView {
            styles,
            unreadable_count: 0,
            problem: Some(error.to_string()),
        },
    }
}

/// The named styles on offer.
#[tauri::command]
pub async fn list_title_styles(state: State<'_, AppState>) -> CommandResult<TitleStylesView> {
    Ok(title_styles_in(&presets_file(&state)))
}

/// Gives the title `clip_id` the look of the style `name` (keeping its words,
/// size and alignment), as one undo step, in the project of
/// `opening_identity` only.
#[tauri::command]
pub async fn apply_title_style(
    state: State<'_, AppState>,
    clip_id: ClipId,
    name: String,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    let preset = find_title_style_preset(&name, Some(&presets_file(&state)))
        .map_err(command_error)?
        .ok_or_else(|| command_error(TitleStylePresetError::NotFound(name.trim().to_string())))?;
    state.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        let outcome =
            open_project.edit(|session, _| apply_title_style_preset(session, clip_id, &preset))?;
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })
}

/// Saves the look of the title `clip_id` (as the project has it now) under
/// `name`, replacing the saved style of that name.
#[tauri::command]
pub async fn save_title_style(
    state: State<'_, AppState>,
    clip_id: ClipId,
    name: String,
    opening_identity: Option<u64>,
) -> CommandResult<SavedTitleStyleResponse> {
    let style = state.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        let (_, clip) = open_project
            .project()
            .require_clip(clip_id)
            .map_err(CommandError::from)?;
        match &clip.content {
            ClipContent::Text(text) => Ok(text.style.clone()),
            ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => {
                Err(CommandError::new(
                    ErrorCode::TitleStyleRefused,
                    format!("clip {clip_id} is not a title"),
                ))
            }
        }
    })?;
    let file_path = presets_file(&state);
    let saving = save_title_style_preset(&file_path, &name, &style).map_err(command_error)?;
    Ok(SavedTitleStyleResponse {
        styles: title_styles_in(&file_path),
        replaced: saving == PresetSaving::Replaced,
    })
}

/// Deletes the saved style `name`.
#[tauri::command]
pub async fn delete_title_style(
    state: State<'_, AppState>,
    name: String,
) -> CommandResult<TitleStylesView> {
    let file_path = presets_file(&state);
    delete_saved_title_style_preset(&file_path, &name).map_err(command_error)?;
    Ok(title_styles_in(&file_path))
}

/// Which faces the font `family` has. The first question reads the
/// computer's fonts, so it runs in the background.
#[tauri::command]
pub async fn font_faces(family: String) -> CommandResult<FontFacesView> {
    let support = tauri::async_runtime::spawn_blocking(move || font_face_support(&family))
        .await
        .map_err(CommandError::internal)?;
    Ok(FontFacesView {
        is_installed: support.is_installed,
        has_bold_face: support.has_bold_face,
        has_italic_face: support.has_italic_face,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::clip::TextStyle;

    #[test]
    fn saved_styles_follow_the_built_in_ones_and_a_broken_file_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join(TITLE_STYLE_PRESETS_FILE_NAME);
        let built_in_count = built_in_title_style_presets().len();

        let empty = title_styles_in(&file_path);
        assert_eq!(empty.styles.len(), built_in_count);
        assert!(empty.styles.iter().all(|style| style.is_built_in));

        save_title_style_preset(&file_path, "Mine", &TextStyle::default()).unwrap();
        let listed = title_styles_in(&file_path);
        assert_eq!(
            listed.styles.last(),
            Some(&TitleStyleEntry {
                name: "Mine".to_string(),
                is_built_in: false
            })
        );

        std::fs::write(&file_path, "not json").unwrap();
        let broken = title_styles_in(&file_path);
        assert_eq!(broken.styles.len(), built_in_count);
        assert!(broken.problem.is_some());
    }

    #[test]
    fn preset_errors_get_codes_the_interface_explains() {
        let code = |error| command_error(error).code;
        assert_eq!(
            code(TitleStylePresetError::InvalidName("x".into())),
            ErrorCode::TitleStyleRefused
        );
        assert_eq!(
            code(TitleStylePresetError::NotFound("x".into())),
            ErrorCode::TitleStyleNotFound
        );
        assert_eq!(
            code(TitleStylePresetError::Unreadable {
                path: PathBuf::from("a.json"),
                reason: "bad".into()
            }),
            ErrorCode::TitleStylesUnusable
        );
    }
}

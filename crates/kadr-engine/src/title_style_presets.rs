//! Title style presets: Kadr's built-in looks and the ones the user saved
//! (decision record 0091).
//!
//! Saved presets live in `title-style-presets.json`, in the desktop app's
//! configuration folder next to `claude-access.json`, never in projects: a
//! look saved while editing one video is offered in the next. `kadr-mcp` finds
//! the file next to the settings file it is given (`--kadr-settings`), so
//! Claude sees the same presets as the app.
//!
//! Every change reads the file again and writes it whole, through a temporary
//! file: the app and Claude may both save presets, and a crash never leaves
//! half a file. Entries this version cannot read (written by a newer Kadr) are
//! kept as they are when the file is written back.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kadr_core::clip::TextStyle;
use kadr_core::text_animation::TextAnimationSet;
use kadr_core::text_style::{
    TitleStylePreset, built_in_preset_named, built_in_title_style_presets, find_preset_name_problem,
};
use kadr_core::validation::{find_text_animations_problem, find_title_style_problem};
use serde::{Deserialize, Serialize};

/// The name of the saved presets file, in the app's configuration folder.
pub const TITLE_STYLE_PRESETS_FILE_NAME: &str = "title-style-presets.json";

/// The version of the presets file this Kadr writes.
const PRESETS_FILE_FORMAT_VERSION: u32 = 1;

/// Why the saved presets could not be read or changed.
#[derive(Debug, thiserror::Error)]
pub enum TitleStylePresetError {
    /// The file exists but could not be read or written.
    #[error("the saved title styles ({path}) could not be used: {source}")]
    File {
        /// The presets file.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
    /// The file is not a presets file this Kadr understands.
    #[error("the saved title styles ({path}) cannot be read: {reason}")]
    Unreadable {
        /// The presets file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// The name cannot be given to a saved preset.
    #[error("this name cannot be used for a title style: {0}")]
    InvalidName(String),
    /// The style breaks a rule.
    #[error("this title style cannot be saved: {0}")]
    InvalidStyle(String),
    /// No saved preset has this name.
    #[error("no saved title style is called \"{0}\"")]
    NotFound(String),
}

/// The presets the user saved, as read from the file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedTitleStylePresets {
    /// The presets, in the order they were first saved.
    pub presets: Vec<TitleStylePreset>,
    /// How many entries could not be read (written by a newer Kadr, or edited
    /// by hand); they are kept in the file.
    pub unreadable_count: usize,
}

/// Whether saving a preset added it or replaced one of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetSaving {
    /// No preset had this name.
    Added,
    /// The preset of this name (in any case) now has the new look.
    Replaced,
}

/// What the file holds.
#[derive(Debug, Serialize, Deserialize)]
struct PresetsDocument {
    format_version: u32,
    #[serde(default)]
    presets: Vec<serde_json::Value>,
}

/// The file's entries: those this version reads, and the others, kept as is.
struct PresetsFileContents {
    readable: Vec<TitleStylePreset>,
    unreadable: Vec<serde_json::Value>,
}

/// The presets saved in `file_path`; none when the file does not exist yet.
///
/// # Errors
///
/// When the file exists but cannot be read, or is not a presets file.
pub fn load_saved_title_style_presets(
    file_path: &Path,
) -> Result<SavedTitleStylePresets, TitleStylePresetError> {
    let contents = read_presets_file(file_path)?;
    Ok(SavedTitleStylePresets {
        presets: contents.readable,
        unreadable_count: contents.unreadable.len(),
    })
}

/// Saves `style` and `animations` under `name` in `file_path`, replacing the
/// saved preset of that name (in any case), and creating the file and its folder
/// if needed. The name is trimmed. A preset saved from a title that does not
/// move is a look alone: applied, it leaves the other title's animations.
///
/// # Errors
///
/// When the name or the style breaks a rule (a built-in preset's name, too
/// long, a style a title could not have), or the file cannot be read or
/// written.
pub fn save_title_style_preset(
    file_path: &Path,
    name: &str,
    style: &TextStyle,
    animations: &TextAnimationSet,
) -> Result<PresetSaving, TitleStylePresetError> {
    if let Some(reason) = find_preset_name_problem(name) {
        return Err(TitleStylePresetError::InvalidName(reason));
    }
    if let Some(reason) =
        find_title_style_problem(style).or_else(|| find_text_animations_problem(animations))
    {
        return Err(TitleStylePresetError::InvalidStyle(reason));
    }
    let mut contents = read_presets_file(file_path)?;
    let preset = TitleStylePreset {
        name: name.trim().to_string(),
        style: style.clone(),
        animations: (!animations.is_empty()).then_some(*animations),
    };
    let saving = match position_of_named(&contents.readable, name) {
        Some(index) => {
            contents.readable[index] = preset;
            PresetSaving::Replaced
        }
        None => {
            contents.readable.push(preset);
            PresetSaving::Added
        }
    };
    write_presets_file(file_path, &contents)?;
    Ok(saving)
}

/// Deletes the saved preset called `name` (in any case) from `file_path`.
///
/// # Errors
///
/// When no saved preset has this name (built-in presets cannot be deleted),
/// or the file cannot be read or written.
pub fn delete_saved_title_style_preset(
    file_path: &Path,
    name: &str,
) -> Result<(), TitleStylePresetError> {
    let mut contents = read_presets_file(file_path)?;
    let Some(index) = position_of_named(&contents.readable, name) else {
        return Err(TitleStylePresetError::NotFound(name.trim().to_string()));
    };
    contents.readable.remove(index);
    write_presets_file(file_path, &contents)
}

/// Every preset on offer: the built-in ones first, then those saved in
/// `file_path` (none without a file).
///
/// # Errors
///
/// When the presets file exists but cannot be read.
pub fn all_title_style_presets(
    file_path: Option<&Path>,
) -> Result<Vec<TitleStylePreset>, TitleStylePresetError> {
    let mut presets = built_in_title_style_presets();
    if let Some(path) = file_path {
        presets.extend(load_saved_title_style_presets(path)?.presets);
    }
    Ok(presets)
}

/// The preset called `name`: a built-in one's id, or a saved one's name (in
/// any case). `None` when there is none.
///
/// # Errors
///
/// When the name is not a built-in preset's and the presets file exists but
/// cannot be read.
pub fn find_title_style_preset(
    name: &str,
    file_path: Option<&Path>,
) -> Result<Option<TitleStylePreset>, TitleStylePresetError> {
    if let Some(preset) = built_in_preset_named(name) {
        return Ok(Some(preset));
    }
    let Some(path) = file_path else {
        return Ok(None);
    };
    let mut saved = load_saved_title_style_presets(path)?.presets;
    Ok(position_of_named(&saved, name).map(|index| saved.swap_remove(index)))
}

/// Where the preset called `name` (trimmed, in any case) is in `presets`.
fn position_of_named(presets: &[TitleStylePreset], name: &str) -> Option<usize> {
    let wanted = name.trim().to_lowercase();
    presets
        .iter()
        .position(|preset| preset.name.trim().to_lowercase() == wanted)
}

fn read_presets_file(file_path: &Path) -> Result<PresetsFileContents, TitleStylePresetError> {
    let text = match fs::read_to_string(file_path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(PresetsFileContents {
                readable: Vec::new(),
                unreadable: Vec::new(),
            });
        }
        Err(source) => {
            return Err(TitleStylePresetError::File {
                path: file_path.to_path_buf(),
                source,
            });
        }
    };
    let unreadable = |reason: String| TitleStylePresetError::Unreadable {
        path: file_path.to_path_buf(),
        reason,
    };
    let document: PresetsDocument =
        serde_json::from_str(&text).map_err(|error| unreadable(error.to_string()))?;
    if document.format_version > PRESETS_FILE_FORMAT_VERSION {
        return Err(unreadable(format!(
            "it was written by a newer version of Kadr (format {}, this version reads up to {PRESETS_FILE_FORMAT_VERSION})",
            document.format_version
        )));
    }
    let mut contents = PresetsFileContents {
        readable: Vec::new(),
        unreadable: Vec::new(),
    };
    for entry in document.presets {
        match serde_json::from_value::<TitleStylePreset>(entry.clone()) {
            Ok(preset) if is_usable(&preset) => contents.readable.push(preset),
            _ => contents.unreadable.push(entry),
        }
    }
    Ok(contents)
}

/// Whether a preset read from the file may be offered: a name the app could
/// have saved, a style and animations a title may have.
fn is_usable(preset: &TitleStylePreset) -> bool {
    find_preset_name_problem(&preset.name).is_none()
        && find_title_style_problem(&preset.style).is_none()
        && preset
            .animations
            .as_ref()
            .and_then(find_text_animations_problem)
            .is_none()
}

fn write_presets_file(
    file_path: &Path,
    contents: &PresetsFileContents,
) -> Result<(), TitleStylePresetError> {
    let file_error = |source: io::Error| TitleStylePresetError::File {
        path: file_path.to_path_buf(),
        source,
    };
    let mut entries = Vec::with_capacity(contents.readable.len() + contents.unreadable.len());
    for preset in &contents.readable {
        entries.push(serde_json::to_value(preset).map_err(|error| file_error(error.into()))?);
    }
    entries.extend(contents.unreadable.iter().cloned());
    let document = PresetsDocument {
        format_version: PRESETS_FILE_FORMAT_VERSION,
        presets: entries,
    };
    let text = serde_json::to_string_pretty(&document).map_err(|error| file_error(error.into()))?;
    if let Some(folder) = file_path.parent() {
        fs::create_dir_all(folder).map_err(file_error)?;
    }
    let temporary_path = file_path.with_extension("json.saving");
    fs::write(&temporary_path, text).map_err(file_error)?;
    fs::rename(&temporary_path, file_path).map_err(file_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::color::Color;
    use kadr_core::text_animation::{
        TextAnimation, TextAnimationStyle, TextLoopAnimation, TextLoopStyle,
    };
    use kadr_core::text_style::{LetterCase, TextOutline};
    use kadr_core::time::TimeSpan;

    fn presets_file() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder
            .path()
            .join("settings")
            .join(TITLE_STYLE_PRESETS_FILE_NAME);
        (folder, path)
    }

    fn outlined_style() -> TextStyle {
        TextStyle {
            font_size_in_pixels: 72.0,
            is_bold: true,
            letter_case: LetterCase::Uppercase,
            outline: Some(TextOutline {
                color: Color::from_rgb(10, 20, 30),
                width_in_pixels: 4.0,
            }),
            ..TextStyle::default()
        }
    }

    /// Saves a look without animations.
    fn save_look(
        file_path: &Path,
        name: &str,
        style: &TextStyle,
    ) -> Result<PresetSaving, TitleStylePresetError> {
        save_title_style_preset(file_path, name, style, &TextAnimationSet::default())
    }

    #[test]
    fn animations_are_saved_with_the_look_and_checked() {
        let (_folder, path) = presets_file();
        let mut animations = TextAnimationSet {
            entry: Some(TextAnimation {
                style: TextAnimationStyle::RiseByLetter,
                duration: TimeSpan::from_milliseconds(900),
            }),
            looping: Some(TextLoopAnimation {
                style: TextLoopStyle::Wave,
                period: TimeSpan::from_milliseconds(1600),
            }),
            exit: None,
        };
        save_title_style_preset(&path, "Moving", &outlined_style(), &animations).unwrap();
        save_look(&path, "Still", &outlined_style()).unwrap();
        let saved = load_saved_title_style_presets(&path).unwrap().presets;
        assert_eq!(saved[0].animations, Some(animations));
        assert_eq!(saved[1].animations, None);
        // A look saved before animations were kept is written the same way.
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("animations").count(), 1);

        if let Some(looping) = &mut animations.looping {
            looping.period = TimeSpan::from_milliseconds(10);
        }
        let refused = save_title_style_preset(&path, "Flash", &outlined_style(), &animations);
        assert!(matches!(
            refused,
            Err(TitleStylePresetError::InvalidStyle(_))
        ));
    }

    #[test]
    fn without_a_file_only_the_built_in_presets_are_offered() {
        let (_folder, path) = presets_file();
        assert_eq!(
            load_saved_title_style_presets(&path).unwrap(),
            SavedTitleStylePresets::default()
        );
        assert_eq!(
            all_title_style_presets(Some(&path)).unwrap(),
            built_in_title_style_presets()
        );
        assert_eq!(
            all_title_style_presets(None).unwrap(),
            built_in_title_style_presets()
        );
    }

    #[test]
    fn a_saved_preset_is_offered_after_the_built_in_ones_and_found_in_any_case() {
        let (_folder, path) = presets_file();
        let saving = save_look(&path, "  Channel title ", &outlined_style());
        assert_eq!(saving.unwrap(), PresetSaving::Added);

        let all = all_title_style_presets(Some(&path)).unwrap();
        let built_in_count = built_in_title_style_presets().len();
        assert_eq!(all.len(), built_in_count + 1);
        assert_eq!(all[built_in_count].name, "Channel title");
        assert_eq!(all[built_in_count].style, outlined_style());

        let found = find_title_style_preset("CHANNEL TITLE", Some(&path)).unwrap();
        assert_eq!(found.unwrap().style, outlined_style());
        let built_in = find_title_style_preset("Neon", Some(&path)).unwrap();
        assert!(built_in.unwrap().is_built_in());
        assert_eq!(
            find_title_style_preset("nothing", Some(&path)).unwrap(),
            None
        );
        assert_eq!(
            find_title_style_preset("Channel title", None).unwrap(),
            None
        );
    }

    #[test]
    fn saving_under_a_used_name_replaces_that_preset() {
        let (_folder, path) = presets_file();
        save_look(&path, "Lower third", &TextStyle::default()).unwrap();
        save_look(&path, "Other", &TextStyle::default()).unwrap();
        let saving = save_look(&path, "lower THIRD", &outlined_style()).unwrap();

        assert_eq!(saving, PresetSaving::Replaced);
        let saved = load_saved_title_style_presets(&path).unwrap().presets;
        let names: Vec<&str> = saved.iter().map(|preset| preset.name.as_str()).collect();
        assert_eq!(names, ["lower THIRD", "Other"]);
        assert_eq!(saved[0].style, outlined_style());
    }

    #[test]
    fn built_in_names_long_names_and_invalid_styles_are_refused() {
        let (_folder, path) = presets_file();
        let style = TextStyle::default();
        assert!(matches!(
            save_look(&path, "bold_outline", &style),
            Err(TitleStylePresetError::InvalidName(_))
        ));
        assert!(matches!(
            save_look(&path, " ", &style),
            Err(TitleStylePresetError::InvalidName(_))
        ));
        assert!(matches!(
            save_look(&path, &"x".repeat(61), &style),
            Err(TitleStylePresetError::InvalidName(_))
        ));
        let cramped = TextStyle {
            line_spacing: 0.1,
            ..TextStyle::default()
        };
        assert!(matches!(
            save_look(&path, "Cramped", &cramped),
            Err(TitleStylePresetError::InvalidStyle(_))
        ));
        assert!(!path.exists(), "nothing refused is written");
    }

    #[test]
    fn deleting_removes_only_that_preset() {
        let (_folder, path) = presets_file();
        save_look(&path, "One", &TextStyle::default()).unwrap();
        save_look(&path, "Two", &outlined_style()).unwrap();

        delete_saved_title_style_preset(&path, "one").unwrap();
        let saved = load_saved_title_style_presets(&path).unwrap().presets;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "Two");
        assert!(matches!(
            delete_saved_title_style_preset(&path, "One"),
            Err(TitleStylePresetError::NotFound(_))
        ));
        assert!(matches!(
            delete_saved_title_style_preset(&path, "neon"),
            Err(TitleStylePresetError::NotFound(_))
        ));
    }

    #[test]
    fn entries_a_newer_kadr_wrote_are_kept_when_the_file_is_written_back() {
        let (_folder, path) = presets_file();
        save_look(&path, "Mine", &TextStyle::default()).unwrap();
        let mut document: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let future_entry = serde_json::json!({ "name": "Future", "style": { "sparkles": true } });
        document["presets"]
            .as_array_mut()
            .unwrap()
            .push(future_entry.clone());
        fs::write(&path, document.to_string()).unwrap();

        let loaded = load_saved_title_style_presets(&path).unwrap();
        assert_eq!(loaded.presets.len(), 1);
        assert_eq!(loaded.unreadable_count, 1);

        save_look(&path, "Another", &outlined_style()).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            written["presets"]
                .as_array()
                .unwrap()
                .contains(&future_entry)
        );
        assert_eq!(
            load_saved_title_style_presets(&path).unwrap().presets.len(),
            2
        );
    }

    #[test]
    fn a_file_from_a_newer_format_or_not_json_is_reported_not_overwritten() {
        let (_folder, path) = presets_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, r#"{ "format_version": 99, "presets": [] }"#).unwrap();
        assert!(matches!(
            load_saved_title_style_presets(&path),
            Err(TitleStylePresetError::Unreadable { .. })
        ));
        assert!(save_look(&path, "Mine", &TextStyle::default()).is_err());
        assert!(fs::read_to_string(&path).unwrap().contains("99"));

        fs::write(&path, "not json").unwrap();
        assert!(matches!(
            all_title_style_presets(Some(&path)),
            Err(TitleStylePresetError::Unreadable { .. })
        ));
        assert!(
            find_title_style_preset("neon", Some(&path))
                .unwrap()
                .is_some(),
            "built-in presets are still found"
        );
    }
}

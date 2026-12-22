//! The `.kadr` project file: JSON with a format version.
//!
//! ```json
//! {
//!   "format_version": 1,
//!   "project": { "settings": { … }, "media_assets": [ … ], "timeline": { … }, … }
//! }
//! ```
//!
//! When the format changes, [`CURRENT_FORMAT_VERSION`] goes up and a migration
//! is added to [`MIGRATIONS`]. Loading an older file runs every migration from
//! its version to the current one; loading a file from a **newer** Kadr is
//! refused with a clear message instead of losing data.
//!
//! Every loaded project is checked with [`validate_project`], so a damaged file
//! cannot put the editor in an invalid state.
//!
//! This module only converts between text and projects; reading and writing
//! files on disk is done by `kadr-engine`.

use serde::Serialize;
use serde_json::Value;

use crate::project::Project;
use crate::validation::{ValidationError, validate_project};

/// The format version written by this version of Kadr.
///
/// | Version | Change |
/// |---|---|
/// | 1 | First format (phase 1) |
/// | 2 | Transitions on clips, animations on texts (phase 8) |
/// | 3 | Colour LUT effects on clips (phase 8c) |
/// | 4 | Keyframe curves: ease in, ease out and cubic Bézier (phase 8e) |
/// | 5 | Subtitle tracks, with their style, and subtitle cues (phase 8g) |
/// | 6 | Stabilisation effects on clips (phase 8d) |
/// | 7 | Title styling: bold, italic, underline, case, spacing, outline, shadow, glow and box; shadow, glow, italics, case and spacing on subtitle tracks (phase 8l) |
/// | 8 | Sound fades on clips (phase 8k) |
/// | 9 | Mirrored pictures (`is_flipped_horizontally`, `is_flipped_vertically` in every clip's transform) and freeze frames (phase 8m) |
/// | 10 | Blend modes and background fills on clips; tint, hue, highlights and shadows in colour adjustments; chroma key, sharpening and vignette effects (phase 8o) |
/// | 11 | Media clips played backwards and speed curves (phase 8q) |
/// | 12 | Sound effects (equaliser, echo, reverb, pitch shift), the pitch choice of a speed change, and beat markers on clips (phase 8p) |
/// | 13 | Boxes placed by hand and stretches without blur in tracked blurs (decision record 0130) |
/// | 14 | Thirty more transition styles, and pictures lent to the next clip's transition (decision record 0154) |
/// | 15 | Letter by letter text animations, and looping ones (decision record 0155) |
pub const CURRENT_FORMAT_VERSION: u32 = 15;

/// The recommended file extension, without the dot.
pub const PROJECT_FILE_EXTENSION: &str = "kadr";

/// Name of the version field at the top of the file.
const FORMAT_VERSION_FIELD: &str = "format_version";
/// Name of the field holding the project.
const PROJECT_FIELD: &str = "project";

/// Why a project file could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum ProjectFileError {
    /// The text is not valid JSON, or does not have the expected structure.
    #[error("the project file is damaged or is not a Kadr project: {0}")]
    MalformedFile(#[from] serde_json::Error),

    /// The file has no format version.
    #[error("the project file has no \"{FORMAT_VERSION_FIELD}\": it is not a Kadr project")]
    MissingFormatVersion,

    /// The file was written by a newer Kadr.
    #[error(
        "this project was saved by a newer version of Kadr (file format {file_version}, this version reads up to {CURRENT_FORMAT_VERSION}); please update Kadr"
    )]
    FormatTooNew {
        /// The version found in the file.
        file_version: u32,
    },

    /// The file's version is unknown (for example 0).
    #[error("project file format {file_version} is unknown")]
    UnknownFormatVersion {
        /// The version found in the file.
        file_version: u32,
    },

    /// A migration from an older format failed.
    #[error("could not upgrade the project from file format {from_version}: {reason}")]
    MigrationFailed {
        /// The version being upgraded.
        from_version: u32,
        /// What went wrong.
        reason: String,
    },

    /// The file was read but the project breaks a rule.
    #[error("the project file contains an invalid project: {0}")]
    InvalidProject(#[from] ValidationError),
}

/// Upgrades a project file from `from_version` to `from_version + 1`, by
/// rewriting its JSON.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// The format version this migration upgrades.
    pub from_version: u32,
    /// Rewrites the whole document (including `format_version`, which the
    /// loader updates afterwards).
    pub upgrade_document: fn(&mut Value) -> Result<(), String>,
}

/// Every migration, in increasing `from_version` order.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        from_version: 1,
        upgrade_document: add_transitions_and_text_animations,
    },
    Migration {
        from_version: 2,
        upgrade_document: allow_color_luts,
    },
    Migration {
        from_version: 3,
        upgrade_document: allow_more_keyframe_curves,
    },
    Migration {
        from_version: 4,
        upgrade_document: add_subtitle_styles_to_tracks,
    },
    Migration {
        from_version: 5,
        upgrade_document: allow_stabilization,
    },
    Migration {
        from_version: 6,
        upgrade_document: add_text_styling,
    },
    Migration {
        from_version: 7,
        upgrade_document: add_sound_fades_to_clips,
    },
    Migration {
        from_version: 8,
        upgrade_document: add_flips_to_clip_transforms,
    },
    Migration {
        from_version: 9,
        upgrade_document: add_picture_compositing,
    },
    Migration {
        from_version: 10,
        upgrade_document: add_direction_and_speed_ramp_to_media_clips,
    },
    Migration {
        from_version: 11,
        upgrade_document: add_pitch_choice_and_beat_markers,
    },
    Migration {
        from_version: 12,
        upgrade_document: allow_hand_placed_blur_boxes_and_off_stretches,
    },
    Migration {
        from_version: 13,
        upgrade_document: allow_more_transitions_and_lent_pictures,
    },
    Migration {
        from_version: 14,
        upgrade_document: add_loop_animation_to_texts,
    },
];

/// Version 1 → 2: every clip gets `entry_transition` and `exit_transition`, and
/// every text gets `entry_animation` and `exit_animation`, all empty (`null`).
fn add_transitions_and_text_animations(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let clips = track
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            let clip_fields = clip.as_object_mut().ok_or("a clip is not an object")?;
            clip_fields.insert("entry_transition".to_string(), Value::Null);
            clip_fields.insert("exit_transition".to_string(), Value::Null);
            let content = clip_fields
                .get_mut("content")
                .and_then(Value::as_object_mut)
                .ok_or("a clip has no content")?;
            if content.get("type").and_then(Value::as_str) == Some("text") {
                content.insert("entry_animation".to_string(), Value::Null);
                content.insert("exit_animation".to_string(), Value::Null);
            }
        }
    }
    Ok(())
}

/// Version 2 → 3: a new effect, the colour LUT. A version 2 file has none, so
/// nothing changes; the version goes up so that an older Kadr opening a file
/// with a LUT says "please update Kadr" instead of "the file is damaged".
fn allow_color_luts(_document: &mut Value) -> Result<(), String> {
    Ok(())
}

/// Version 3 → 4: new keyframe curves (`ease_in`, `ease_out`, `cubic_bezier`). A
/// version 3 file uses only `linear`, `ease_in_out` and `hold`, which keep their
/// names and shapes, so nothing changes; the version goes up so that an older
/// Kadr opening a file with a new curve says "please update Kadr" instead of
/// "the file is damaged".
fn allow_more_keyframe_curves(_document: &mut Value) -> Result<(), String> {
    Ok(())
}

/// Version 4 → 5: subtitle tracks and cues. Every track gets
/// `"subtitle_style": null`: a version 4 file has no subtitle track.
fn add_subtitle_styles_to_tracks(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        track
            .as_object_mut()
            .ok_or("a track is not an object")?
            .insert("subtitle_style".to_string(), Value::Null);
    }
    Ok(())
}

/// Version 5 → 6: a new effect, the stabilisation. A version 5 file has none, so
/// nothing changes; the version goes up so that an older Kadr opening a file
/// with a stabilisation says "please update Kadr" instead of "the file is
/// damaged".
fn allow_stabilization(_document: &mut Value) -> Result<(), String> {
    Ok(())
}

/// Version 6 → 7: title styling (decision record 0090). Every text style gets
/// its new settings, all off (`is_bold`, `is_italic` and `is_underlined` false,
/// `letter_case` `"as_typed"`, no letter spacing, a line spacing of 1, and no
/// outline, shadow, glow or background); every subtitle style gets
/// `is_italic` false, `letter_case` `"as_typed"`, no letter spacing, and no
/// shadow or glow. Every project looks exactly as before.
fn add_text_styling(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let track_fields = track.as_object_mut().ok_or("a track is not an object")?;
        if let Some(subtitle_style) = track_fields
            .get_mut("subtitle_style")
            .and_then(Value::as_object_mut)
        {
            add_shared_text_settings(subtitle_style);
        }
        let clips = track_fields
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            let content = clip
                .get_mut("content")
                .and_then(Value::as_object_mut)
                .ok_or("a clip has no content")?;
            if content.get("type").and_then(Value::as_str) != Some("text") {
                continue;
            }
            let style = content
                .get_mut("style")
                .and_then(Value::as_object_mut)
                .ok_or("a text has no style")?;
            add_shared_text_settings(style);
            for (name, value) in [
                ("is_bold", Value::Bool(false)),
                ("is_underlined", Value::Bool(false)),
                ("line_spacing", Value::from(1.0)),
                ("outline", Value::Null),
                ("background", Value::Null),
            ] {
                style.insert(name.to_string(), value);
            }
        }
    }
    Ok(())
}

/// Version 9 → 10: picture compositing and more colour settings (phase 8o,
/// decision records 0105 to 0108). Every clip gets `"blend_mode": "normal"`
/// and `"background_fill": null`; every colour adjustment gets its tint, hue,
/// highlights and shadows at 0. The new effects (chroma key, sharpening,
/// vignette) need nothing: a version 9 file has none. Every project looks
/// exactly as before.
fn add_picture_compositing(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let clips = track
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            let clip_fields = clip.as_object_mut().ok_or("a clip is not an object")?;
            clip_fields.insert("blend_mode".to_string(), Value::from("normal"));
            clip_fields.insert("background_fill".to_string(), Value::Null);
            let effects = clip_fields
                .get_mut("effects")
                .and_then(Value::as_array_mut)
                .ok_or("a clip has no list of effects")?;
            for effect in effects {
                let kind = effect
                    .get_mut("kind")
                    .and_then(Value::as_object_mut)
                    .ok_or("an effect has no kind")?;
                if kind.get("type").and_then(Value::as_str) != Some("color_adjustment") {
                    continue;
                }
                for name in [
                    "tint_shift",
                    "hue_shift_in_degrees",
                    "highlights_shift",
                    "shadows_shift",
                ] {
                    kind.insert(name.to_string(), Value::from(0.0));
                }
            }
        }
    }
    Ok(())
}

/// Version 10 → 11: media clips played backwards and speed curves (decision
/// records 0115 and 0116). Every media clip gets `"direction": "forward"` and
/// `"speed_ramp": null`: every project plays exactly as before.
fn add_direction_and_speed_ramp_to_media_clips(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let clips = track
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            let content = clip
                .get_mut("content")
                .and_then(Value::as_object_mut)
                .ok_or("a clip has no content")?;
            if content.get("type").and_then(Value::as_str) != Some("media") {
                continue;
            }
            content.insert("direction".to_string(), Value::from("forward"));
            content.insert("speed_ramp".to_string(), Value::Null);
        }
    }
    Ok(())
}

/// The settings titles and subtitle tracks share, all off.
fn add_shared_text_settings(style: &mut serde_json::Map<String, Value>) {
    for (name, value) in [
        ("is_italic", Value::Bool(false)),
        ("letter_case", Value::from("as_typed")),
        ("letter_spacing_in_pixels", Value::from(0.0)),
        ("shadow", Value::Null),
        ("glow", Value::Null),
    ] {
        style.insert(name.to_string(), value);
    }
}

/// Version 7 → 8: every clip gets `sound_fades` with no fade at either edge
/// (`{"fade_in": 0, "fade_out": 0}`).
fn add_sound_fades_to_clips(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let clips = track
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            clip.as_object_mut()
                .ok_or("a clip is not an object")?
                .insert(
                    "sound_fades".to_string(),
                    serde_json::json!({ "fade_in": 0, "fade_out": 0 }),
                );
        }
    }
    Ok(())
}

/// Version 8 → 9: every clip's transform gets `is_flipped_horizontally` and
/// `is_flipped_vertically`, both `false`: a version 8 file mirrors nothing. The
/// new content, the freeze frame (`"type": "frozen_frame"`), needs no
/// conversion: a version 8 file has none.
fn add_flips_to_clip_transforms(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let clips = track
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            let transform = clip
                .get_mut("transform")
                .and_then(Value::as_object_mut)
                .ok_or("a clip has no transform")?;
            transform.insert("is_flipped_horizontally".to_string(), Value::Bool(false));
            transform.insert("is_flipped_vertically".to_string(), Value::Bool(false));
        }
    }
    Ok(())
}

/// Version 11 → 12: every media clip keeps its pitch at any speed, as before
/// (`keeps_pitch`), and no clip has beat markers yet. The new sound effect kinds
/// need nothing: older files have none.
fn add_pitch_choice_and_beat_markers(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let clips = track
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            let clip = clip.as_object_mut().ok_or("a clip is not an object")?;
            clip.insert("beat_markers".to_string(), Value::Null);
            let content = clip
                .get_mut("content")
                .and_then(Value::as_object_mut)
                .ok_or("a clip has no content")?;
            if content.get("type").and_then(Value::as_str) == Some("media") {
                content.insert("keeps_pitch".to_string(), Value::Bool(true));
            }
        }
    }
    Ok(())
}

/// Version 12 → 13: tracked blurs may have boxes placed by hand and stretches
/// without blur (decision record 0130). Both are left out of the file when
/// empty, as every blur of an older file is: nothing to rewrite. The version
/// still goes up, so an older Kadr says "newer version" rather than "damaged
/// file" on a blur that has them.
fn allow_hand_placed_blur_boxes_and_off_stretches(_document: &mut Value) -> Result<(), String> {
    Ok(())
}

/// Version 13 → 14: thirty more transition styles, and clips that lent their
/// last pictures to the transition of the clip after them (decision record
/// 0154). The three older styles keep their names, and a clip that lent
/// nothing leaves the field out, as every clip of an older file does: nothing
/// to rewrite. The version still goes up, so an older Kadr says "newer version"
/// rather than "damaged file" on a style it does not know.
fn allow_more_transitions_and_lent_pictures(_document: &mut Value) -> Result<(), String> {
    Ok(())
}

/// Version 14 → 15: every text gets `loop_animation`, empty (`null`). The new
/// entry and exit styles need nothing: older files have none.
fn add_loop_animation_to_texts(document: &mut Value) -> Result<(), String> {
    let tracks = document
        .pointer_mut("/project/timeline/tracks")
        .and_then(Value::as_array_mut)
        .ok_or("the project has no list of tracks")?;
    for track in tracks {
        let clips = track
            .get_mut("clips")
            .and_then(Value::as_array_mut)
            .ok_or("a track has no list of clips")?;
        for clip in clips {
            let content = clip
                .get_mut("content")
                .and_then(Value::as_object_mut)
                .ok_or("a clip has no content")?;
            if content.get("type").and_then(Value::as_str) == Some("text") {
                content.insert("loop_animation".to_string(), Value::Null);
            }
        }
    }
    Ok(())
}

/// The top of the file, as written.
#[derive(Serialize)]
struct ProjectFileContents<'project> {
    format_version: u32,
    project: &'project Project,
}

/// Writes a project as indented JSON, ready to save in a `.kadr` file.
///
/// # Errors
///
/// Only fails if a value cannot be represented in JSON (should never happen).
pub fn save_project_to_json(project: &Project) -> Result<String, ProjectFileError> {
    let contents = ProjectFileContents {
        format_version: CURRENT_FORMAT_VERSION,
        project,
    };
    Ok(serde_json::to_string_pretty(&contents)?)
}

/// Reads a project from the text of a `.kadr` file, upgrading older formats
/// and checking every rule.
///
/// # Errors
///
/// See [`ProjectFileError`]: damaged file, newer format, failed migration, or
/// invalid project.
pub fn load_project_from_json(json_text: &str) -> Result<Project, ProjectFileError> {
    let mut document: Value = serde_json::from_str(json_text)?;
    upgrade_document_format(&mut document, MIGRATIONS, CURRENT_FORMAT_VERSION)?;
    let project_value = document
        .get_mut(PROJECT_FIELD)
        .map(Value::take)
        .unwrap_or(Value::Null);
    let project: Project = serde_json::from_value(project_value)?;
    validate_project(&project)?;
    Ok(project)
}

/// Reads the format version and runs the migrations needed to reach
/// `target_version` (always [`CURRENT_FORMAT_VERSION`] outside tests).
fn upgrade_document_format(
    document: &mut Value,
    migrations: &[Migration],
    target_version: u32,
) -> Result<(), ProjectFileError> {
    let mut file_version = read_format_version(document)?;
    if file_version > target_version {
        return Err(ProjectFileError::FormatTooNew { file_version });
    }
    if file_version == 0 {
        return Err(ProjectFileError::UnknownFormatVersion { file_version });
    }
    while file_version < target_version {
        let migration = migrations
            .iter()
            .find(|migration| migration.from_version == file_version)
            .ok_or_else(|| ProjectFileError::MigrationFailed {
                from_version: file_version,
                reason: "no migration is defined for this version".to_string(),
            })?;
        (migration.upgrade_document)(document).map_err(|reason| {
            ProjectFileError::MigrationFailed {
                from_version: file_version,
                reason,
            }
        })?;
        file_version += 1;
        document[FORMAT_VERSION_FIELD] = Value::from(file_version);
    }
    Ok(())
}

fn read_format_version(document: &Value) -> Result<u32, ProjectFileError> {
    document
        .get(FORMAT_VERSION_FIELD)
        .and_then(Value::as_u64)
        .and_then(|version| u32::try_from(version).ok())
        .ok_or(ProjectFileError::MissingFormatVersion)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ProjectSettings;

    #[test]
    fn an_empty_project_round_trips() {
        let project = Project::new(ProjectSettings::vertical_1080x1920());
        let json_text = save_project_to_json(&project).unwrap();
        assert!(json_text.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert_eq!(load_project_from_json(&json_text).unwrap(), project);
    }

    /// A version 1 file (phases 1 to 7), kept from the editing scenario's
    /// snapshot before the format changed.
    const VERSION_1_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_1.kadr");

    #[test]
    fn version_1_files_are_upgraded_without_transitions_or_animations() {
        use crate::clip::ClipContent;

        let project = load_project_from_json(VERSION_1_FILE).unwrap();
        let clips: Vec<_> = project
            .timeline()
            .all_clips()
            .map(|(_, clip)| clip)
            .collect();
        assert_eq!(clips.len(), 4);
        assert!(
            clips
                .iter()
                .all(|clip| clip.entry_transition.is_none() && clip.exit_transition.is_none())
        );
        let texts: Vec<_> = clips
            .iter()
            .filter_map(|clip| match &clip.content {
                ClipContent::Text(text_content) => Some(text_content),
                ClipContent::Media(_) | ClipContent::Subtitle(_) | ClipContent::FrozenFrame(_) => {
                    None
                }
            })
            .collect();
        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].entry_animation, None);
        assert_eq!(texts[0].exit_animation, None);
        // Saved again, it is a current-version file that reads back identically.
        let saved_again = save_project_to_json(&project).unwrap();
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 2 file (phase 8a and 8b), kept from the editing scenario's
    /// snapshot before colour LUTs changed the format.
    const VERSION_2_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_2.kadr");

    #[test]
    fn version_2_files_are_upgraded_unchanged() {
        let project = load_project_from_json(VERSION_2_FILE).unwrap();
        let has_a_lut = project.timeline().all_clips().any(|(_, clip)| {
            clip.effects
                .iter()
                .any(|effect| matches!(effect.kind, crate::effect::EffectKind::ColorLut(_)))
        });
        assert!(!has_a_lut);
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 3 file (phase 8c), kept from the editing scenario's snapshot
    /// before the new keyframe curves changed the format.
    const VERSION_3_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_3.kadr");

    #[test]
    fn version_3_files_are_upgraded_with_the_same_curves() {
        use crate::animation::Interpolation;

        let project = load_project_from_json(VERSION_3_FILE).unwrap();
        let curves: Vec<Interpolation> = project
            .timeline()
            .all_clips()
            .flat_map(|(_, clip)| clip.opacity.keyframes().to_vec())
            .map(|keyframe| keyframe.interpolation_to_next)
            .collect();
        assert_eq!(curves, [Interpolation::EaseInOut, Interpolation::EaseInOut]);
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 4 file (phase 8e), kept from the editing scenario's snapshot
    /// before subtitle tracks changed the format.
    const VERSION_4_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_4.kadr");

    #[test]
    fn version_4_files_are_upgraded_without_subtitles() {
        let project = load_project_from_json(VERSION_4_FILE).unwrap();
        assert!(
            project
                .timeline()
                .tracks()
                .iter()
                .all(|track| track.subtitle_style.is_none())
        );
        assert_eq!(project.timeline().subtitle_tracks().count(), 0);
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains("\"subtitle_style\": null"));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 5 file (phase 8g), kept from the editing scenario's snapshot
    /// before stabilisation changed the format.
    const VERSION_5_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_5.kadr");

    #[test]
    fn version_5_files_are_upgraded_without_stabilization() {
        let project = load_project_from_json(VERSION_5_FILE).unwrap();
        let effect_kinds: Vec<&str> = project
            .timeline()
            .all_clips()
            .flat_map(|(_, clip)| clip.effects.iter())
            .map(|effect| effect.kind.display_name())
            .collect();
        assert_eq!(
            effect_kinds,
            ["tracked blur", "colour adjustment", "colour LUT"]
        );
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 6 file (phase 8d), kept from the editing scenario's snapshot
    /// before title styling changed the format.
    const VERSION_6_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_6.kadr");

    #[test]
    fn version_6_files_are_upgraded_with_plain_titles_and_subtitles() {
        use crate::clip::{ClipContent, TextStyle};
        use crate::text_style::LetterCase;

        let project = load_project_from_json(VERSION_6_FILE).unwrap();
        let styles: Vec<&TextStyle> = project
            .timeline()
            .all_clips()
            .filter_map(|(_, clip)| match &clip.content {
                ClipContent::Text(text) => Some(&text.style),
                ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => {
                    None
                }
            })
            .collect();
        assert!(!styles.is_empty());
        for style in styles {
            let plain = TextStyle {
                font_family: style.font_family.clone(),
                font_size_in_pixels: style.font_size_in_pixels,
                color: style.color,
                alignment: style.alignment,
                ..TextStyle::default()
            };
            assert_eq!(*style, plain);
        }
        let subtitle_styles: Vec<_> = project
            .timeline()
            .tracks()
            .iter()
            .filter_map(|track| track.subtitle_style.as_ref())
            .collect();
        assert_eq!(subtitle_styles.len(), 1);
        let subtitle_style = subtitle_styles[0];
        assert!(!subtitle_style.is_italic);
        assert_eq!(subtitle_style.letter_case, LetterCase::AsTyped);
        assert_eq!(subtitle_style.letter_spacing_in_pixels, 0.0);
        assert_eq!((subtitle_style.shadow, subtitle_style.glow), (None, None));
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains("\"letter_case\": \"as_typed\""));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 7 file (phase 8l), kept from the editing scenario's snapshot
    /// before sound fades changed the format.
    const VERSION_7_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_7.kadr");

    /// A version 13 file, kept from the editing scenario's snapshot before
    /// looping text animations changed the format.
    const VERSION_13_FILE: &str =
        include_str!("../tests/fixtures/vertical_interview_format_13.kadr");

    #[test]
    fn version_13_files_are_upgraded_with_texts_that_do_not_loop() {
        let project = load_project_from_json(VERSION_13_FILE).unwrap();
        let mut text_count = 0;
        for (_, clip) in project.timeline().all_clips() {
            if let crate::clip::ClipContent::Text(text) = &clip.content {
                assert_eq!(text.loop_animation, None);
                assert!(text.exit_animation.is_some());
                text_count += 1;
            }
        }
        assert!(text_count > 0);
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 12 file (phase 8p), kept from the editing scenario's snapshot
    /// before boxes placed by hand and stretches without blur changed the format.
    const VERSION_12_FILE: &str =
        include_str!("../tests/fixtures/vertical_interview_format_12.kadr");

    /// A version 13 file, kept from the editing scenario's snapshot before the
    /// new transition styles and lent pictures changed the format.
    const VERSION_13_FILE: &str =
        include_str!("../tests/fixtures/vertical_interview_format_13.kadr");

    #[test]
    fn version_13_files_are_upgraded_with_the_same_transitions_and_nothing_lent() {
        use crate::transition::{TransitionKind, TransitionStyle};
        let project = load_project_from_json(VERSION_13_FILE).unwrap();
        let clips: Vec<_> = project.timeline().all_clips().collect();
        assert!(
            clips
                .iter()
                .all(|(_, clip)| clip.lent_to_transition.is_zero())
        );
        let styles: Vec<TransitionStyle> = clips
            .iter()
            .flat_map(|(_, clip)| [clip.entry_transition, clip.exit_transition])
            .flatten()
            .map(|transition| transition.style)
            .collect();
        assert!(!styles.is_empty());
        assert!(styles.iter().all(|style| matches!(
            style.kind(),
            TransitionKind::Fade | TransitionKind::Slide | TransitionKind::Zoom
        )));
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(!saved_again.contains("lent_to_transition"));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    #[test]
    fn version_12_files_are_upgraded_with_blurs_as_they_were() {
        let project = load_project_from_json(VERSION_12_FILE).unwrap();
        let mut blur_count = 0;
        for (_, clip) in project.timeline().all_clips() {
            for effect in &clip.effects {
                if let crate::effect::EffectKind::TrackedBlur(blur) = &effect.kind {
                    assert!(blur.hand_placed_boxes.is_empty());
                    assert!(blur.off_stretches.is_empty());
                    blur_count += 1;
                }
            }
        }
        assert!(blur_count > 0);
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 11 file (phase 8q), kept from the editing scenario's snapshot
    /// before sound effects, the pitch choice and beat markers changed the format.
    const VERSION_11_FILE: &str =
        include_str!("../tests/fixtures/vertical_interview_format_11.kadr");

    #[test]
    fn version_11_files_are_upgraded_keeping_the_pitch_without_beats() {
        assert!(!VERSION_11_FILE.contains("keeps_pitch"));
        let project = load_project_from_json(VERSION_11_FILE).unwrap();
        let mut media_clip_count = 0;
        for (_, clip) in project.timeline().all_clips() {
            assert_eq!(clip.beat_markers, None);
            if let crate::clip::ClipContent::Media(segment) = &clip.content {
                assert!(segment.keeps_pitch);
                media_clip_count += 1;
            }
        }
        assert!(media_clip_count > 0);
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert!(saved_again.contains("\"keeps_pitch\": true"));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    #[test]
    fn version_7_files_are_upgraded_without_sound_fades() {
        let project = load_project_from_json(VERSION_7_FILE).unwrap();
        assert!(
            project
                .timeline()
                .all_clips()
                .all(|(_, clip)| clip.sound_fades.is_none())
        );
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert!(saved_again.contains("\"sound_fades\""));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 8 file (phase 8k), kept from the editing scenario's snapshot
    /// before mirrored pictures and freeze frames changed the format.
    const VERSION_8_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_8.kadr");

    #[test]
    fn version_8_files_are_upgraded_without_flips() {
        assert!(!VERSION_8_FILE.contains("is_flipped"));
        let project = load_project_from_json(VERSION_8_FILE).unwrap();
        assert!(
            project
                .timeline()
                .all_clips()
                .all(|(_, clip)| !clip.transform.is_flipped())
        );
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert!(saved_again.contains("\"is_flipped_horizontally\": false"));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 9 file (phase 8m), kept from the editing scenario's snapshot
    /// before picture compositing changed the format.
    const VERSION_9_FILE: &str = include_str!("../tests/fixtures/vertical_interview_format_9.kadr");

    #[test]
    fn version_9_files_are_upgraded_with_normal_blending_and_neutral_new_colours() {
        use crate::compositing::BlendMode;
        use crate::effect::{ColorAdjustment, EffectKind};

        let project = load_project_from_json(VERSION_9_FILE).unwrap();
        let clips: Vec<_> = project
            .timeline()
            .all_clips()
            .map(|(_, clip)| clip)
            .collect();
        assert!(!clips.is_empty());
        for clip in &clips {
            assert_eq!(clip.blend_mode, BlendMode::Normal);
            assert_eq!(clip.background_fill, None);
        }
        let adjustments: Vec<ColorAdjustment> = clips
            .iter()
            .flat_map(|clip| clip.effects.iter())
            .filter_map(|effect| match effect.kind {
                EffectKind::ColorAdjustment(adjustment) => Some(adjustment),
                _ => None,
            })
            .collect();
        assert_eq!(
            adjustments,
            [ColorAdjustment {
                saturation_multiplier: 1.2,
                ..ColorAdjustment::NEUTRAL
            }]
        );
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains("\"blend_mode\": \"normal\""));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    /// A version 10 file (phase 8o), kept from the editing scenario's snapshot
    /// before playing backwards and speed curves changed the format.
    const VERSION_10_FILE: &str =
        include_str!("../tests/fixtures/vertical_interview_format_10.kadr");

    #[test]
    fn version_10_files_are_upgraded_playing_forwards_at_one_speed() {
        use crate::clip::{ClipContent, PlaybackDirection};

        let project = load_project_from_json(VERSION_10_FILE).unwrap();
        let media_segments: Vec<_> = project
            .timeline()
            .all_clips()
            .filter_map(|(_, clip)| match &clip.content {
                ClipContent::Media(segment) => Some(segment),
                _ => None,
            })
            .collect();
        assert!(!media_segments.is_empty());
        assert!(media_segments.iter().all(|segment| {
            segment.direction == PlaybackDirection::Forward && segment.speed_ramp.is_none()
        }));
        let saved_again = save_project_to_json(&project).unwrap();
        assert!(saved_again.contains(&format!("\"format_version\": {CURRENT_FORMAT_VERSION}")));
        assert!(saved_again.contains("\"direction\": \"forward\""));
        assert_eq!(load_project_from_json(&saved_again).unwrap(), project);
    }

    #[test]
    fn a_project_with_subtitles_round_trips() {
        use crate::commands::{AddSubtitleCues, AddTrack, CreatedObjectsExt, TrackPosition};
        use crate::history::EditSession;
        use crate::subtitle::TimedSubtitleCue;
        use crate::time::Timestamp;
        use crate::timeline::TrackKind;

        let mut session =
            EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Subtitle, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        session
            .execute(AddSubtitleCues::new(
                track_id,
                vec![TimedSubtitleCue {
                    start: Timestamp::from_milliseconds(1_000),
                    end: Timestamp::from_milliseconds(2_500),
                    text: "Hello <i>there</i>".to_string(),
                }],
            ))
            .unwrap();
        let json_text = save_project_to_json(session.project()).unwrap();
        assert!(json_text.contains("\"kind\": \"subtitle\""));
        assert!(json_text.contains("\"type\": \"subtitle\""));
        assert!(json_text.contains("\"backdrop\""));
        assert_eq!(
            &load_project_from_json(&json_text).unwrap(),
            session.project()
        );
    }

    #[test]
    fn files_that_are_not_projects_are_refused() {
        assert!(matches!(
            load_project_from_json("not json"),
            Err(ProjectFileError::MalformedFile(_))
        ));
        assert!(matches!(
            load_project_from_json("{}"),
            Err(ProjectFileError::MissingFormatVersion)
        ));
        assert!(matches!(
            load_project_from_json(&format!(
                r#"{{ "format_version": {CURRENT_FORMAT_VERSION} }}"#
            )),
            Err(ProjectFileError::MalformedFile(_))
        ));
        assert!(matches!(
            load_project_from_json(r#"{ "format_version": 1 }"#),
            Err(ProjectFileError::MigrationFailed {
                from_version: 1,
                ..
            })
        ));
        assert!(matches!(
            load_project_from_json(r#"{ "format_version": 0, "project": {} }"#),
            Err(ProjectFileError::UnknownFormatVersion { file_version: 0 })
        ));
    }

    #[test]
    fn files_from_a_newer_kadr_are_refused_with_a_clear_message() {
        let error =
            load_project_from_json(r#"{ "format_version": 99, "project": {} }"#).unwrap_err();
        assert!(error.to_string().contains("newer version of Kadr"));
    }

    /// Simulates a format where version 1 files must be upgraded twice, with
    /// migrations other than the real ones.
    #[test]
    fn migrations_run_in_order_up_to_the_target_version() {
        fn rename_field(document: &mut Value) -> Result<(), String> {
            let old_value = document["old_field"].take();
            document["renamed_field"] = old_value;
            Ok(())
        }
        fn double_field(document: &mut Value) -> Result<(), String> {
            let value = document["renamed_field"].as_u64().ok_or("missing field")?;
            document["renamed_field"] = Value::from(value * 2);
            Ok(())
        }
        let migrations = [
            Migration {
                from_version: 1,
                upgrade_document: rename_field,
            },
            Migration {
                from_version: 2,
                upgrade_document: double_field,
            },
        ];
        let mut document = serde_json::json!({ "format_version": 1, "old_field": 21 });
        upgrade_document_format(&mut document, &migrations, 3).unwrap();
        assert_eq!(document["renamed_field"], 42);
        assert_eq!(document["format_version"], 3);

        let mut document_needing_missing_migration = serde_json::json!({ "format_version": 1 });
        assert!(matches!(
            upgrade_document_format(&mut document_needing_missing_migration, &[], 2),
            Err(ProjectFileError::MigrationFailed {
                from_version: 1,
                ..
            })
        ));
    }

    #[test]
    fn a_failing_migration_is_reported() {
        fn always_fail(_: &mut Value) -> Result<(), String> {
            Err("field missing".to_string())
        }
        let migrations = [Migration {
            from_version: 1,
            upgrade_document: always_fail,
        }];
        let mut document = serde_json::json!({ "format_version": 1 });
        let error = upgrade_document_format(&mut document, &migrations, 2).unwrap_err();
        assert_eq!(
            error.to_string(),
            "could not upgrade the project from file format 1: field missing"
        );
    }
}

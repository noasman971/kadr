//! What the title tools of both apps offer (decision record 0155): Kadr's text
//! templates, its letterings and the looks the user saved, the animations for
//! the start, the end and the stay of a title, and the fonts; and the small
//! moving pictures ("tiles") that show each of them.
//!
//! A front end asks for the list once ([`text_library`]) and translates the
//! ids (`textTemplate.name.…`, `titleStyle.preset.…`, `textAnimation.kind.…`,
//! `textLoop.kind.…`, `font.category.…`). It then asks for the tiles it shows,
//! all in one message ([`draw_text_tiles`]), as often as it wants them to
//! move: a tile plays again and again, so its time may just grow.
//!
//! Saved looks live in a file of the app's settings (decision record 0091);
//! each app says where.

use std::path::Path;

use kadr_core::clip::{ClipContent, TextStyle};
use kadr_core::color::Color;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::text_animation::{
    TextAnimation, TextAnimationSet, TextAnimationStyle, TextLoopAnimation, TextLoopStyle,
};
use kadr_core::text_style::{TitleStylePreset, built_in_title_style_presets};
use kadr_core::time::TimeSpan;
use kadr_engine::fonts::{BUNDLED_FONT_FAMILY, FontCategory, bundled_fonts};
use kadr_engine::text_templates::{TextTemplateCategory, text_template_named, text_templates};
use kadr_engine::text_tiles::{TextTile, TileCycle, cycle_of};
use kadr_engine::title_style_presets::{
    PresetSaving, TitleStylePresetError, delete_saved_title_style_preset, find_title_style_preset,
    load_saved_title_style_presets, save_title_style_preset,
};
use serde::{Deserialize, Serialize};

use crate::binary_messages::encode_rgba_picture;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::{TextAnimationKindChoice, TextLoopKindChoice, TextSlideDirectionChoice};

/// How long an entry or exit shown on a tile lasts.
const TILE_ANIMATION_DURATION: TimeSpan = TimeSpan::from_milliseconds(1000);
/// The size a template's look is asked at for its tile: the tile fits it.
const TEMPLATE_CANVAS: PictureSize = PictureSize {
    width_in_pixels: 1080,
    height_in_pixels: 1920,
};
/// The largest tile drawn, in pixels on each side.
const LARGEST_TILE_SIDE: u32 = 1024;
/// The most tiles drawn in one message.
const MOST_TILES: usize = 64;
/// The most characters drawn on a tile.
const MOST_CHARACTERS: usize = 60;

// ----- What is on offer -----

/// How long a tile takes to play once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TileCycleView {
    /// The time from one start to the next.
    pub duration_ticks: u64,
    /// A moment when all the words show: the one to draw for a still picture.
    pub whole_at_ticks: u64,
}

impl From<TileCycle> for TileCycleView {
    fn from(cycle: TileCycle) -> Self {
        Self {
            duration_ticks: cycle.duration.ticks(),
            whole_at_ticks: cycle.whole_at.ticks(),
        }
    }
}

/// One text template, for the picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextTemplateEntry {
    /// Its id (`"big_headline"`).
    pub id: &'static str,
    /// The id of its category (`"titles"`).
    pub category: &'static str,
    /// How its tile plays.
    pub cycle: Option<TileCycleView>,
}

/// One named look, for the picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleStyleEntry {
    /// A built-in lettering's id (`"bold_outline"`), which the front end
    /// translates, or the name the user gave.
    pub name: String,
    /// Whether it is one of Kadr's (it cannot be deleted).
    pub is_built_in: bool,
    /// How its tile plays; `None` for a look without animations.
    pub cycle: Option<TileCycleView>,
}

/// The named looks on offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleStylesView {
    /// Kadr's letterings, then the saved looks.
    pub styles: Vec<TitleStyleEntry>,
    /// Saved looks this version cannot read (written by a newer Kadr).
    pub unreadable_count: usize,
    /// Why the saved looks are left out, when the file cannot be read.
    pub problem: Option<String>,
}

/// The answer to saving a look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTitleStyleResponse {
    /// The looks on offer now.
    pub styles: TitleStylesView,
    /// Whether a saved look of that name was replaced.
    pub replaced: bool,
}

/// One way for a title to appear or disappear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextAnimationEntry {
    /// What the title does.
    pub kind: TextAnimationKindChoice,
}

/// One thing a title can do while it stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextLoopEntry {
    /// What the title does.
    pub kind: TextLoopKindChoice,
    /// The period it starts with.
    pub default_period_ticks: u64,
}

/// One font family that is part of Kadr.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontEntry {
    /// Its name, as titles store it.
    pub family: &'static str,
    /// The ids of its categories, the main one first.
    pub categories: Vec<&'static str>,
}

/// Everything a title tool offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextLibraryView {
    /// The ids of the templates' categories, in order.
    pub template_categories: Vec<&'static str>,
    /// The templates, category by category.
    pub templates: Vec<TextTemplateEntry>,
    /// Kadr's letterings ("effects"), then the looks the user saved.
    pub title_styles: TitleStylesView,
    /// The ways to appear or disappear, in order; both edges take them all.
    pub animations: Vec<TextAnimationEntry>,
    /// What a title can do while it stays, in order.
    pub loops: Vec<TextLoopEntry>,
    /// The ids of the fonts' categories, in order.
    pub font_categories: Vec<&'static str>,
    /// The fonts that are part of Kadr, Inter first. The computer's own come
    /// from [`kadr_engine::fonts::installed_font_families`].
    pub fonts: Vec<FontEntry>,
}

/// Everything a title tool offers, with the looks saved in `presets_file`.
pub fn text_library(presets_file: Option<&Path>) -> TextLibraryView {
    TextLibraryView {
        template_categories: TextTemplateCategory::ALL
            .map(TextTemplateCategory::id)
            .into(),
        templates: text_templates()
            .iter()
            .map(|template| TextTemplateEntry {
                id: template.id,
                category: template.category.id(),
                cycle: cycle_of(&template.animations).map(TileCycleView::from),
            })
            .collect(),
        title_styles: title_styles(presets_file),
        animations: TextAnimationStyle::ALL
            .into_iter()
            .map(|style| TextAnimationEntry { kind: style.into() })
            .collect(),
        loops: TextLoopStyle::ALL
            .into_iter()
            .map(|style| TextLoopEntry {
                kind: style.into(),
                default_period_ticks: style.default_period().ticks(),
            })
            .collect(),
        font_categories: FontCategory::ALL.map(FontCategory::id).into(),
        fonts: bundled_fonts()
            .map(|font| FontEntry {
                family: font.family,
                categories: font
                    .categories
                    .iter()
                    .map(|category| category.id())
                    .collect(),
            })
            .collect(),
    }
}

// ----- The looks the user saved -----

/// Kadr's letterings, then the looks saved in `presets_file`.
pub fn title_styles(presets_file: Option<&Path>) -> TitleStylesView {
    let entry = |preset: TitleStylePreset, is_built_in| TitleStyleEntry {
        cycle: preset
            .animations
            .as_ref()
            .and_then(cycle_of)
            .map(TileCycleView::from),
        name: preset.name,
        is_built_in,
    };
    let mut styles: Vec<TitleStyleEntry> = built_in_title_style_presets()
        .into_iter()
        .map(|preset| entry(preset, true))
        .collect();
    let saved = presets_file.map_or(Ok(Default::default()), load_saved_title_style_presets);
    match saved {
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

/// The look `name`: one of Kadr's letterings, or one saved in `presets_file`.
///
/// # Errors
///
/// When there is none, or the file cannot be read.
pub fn title_style_named(
    name: &str,
    presets_file: Option<&Path>,
) -> CommandResult<TitleStylePreset> {
    find_title_style_preset(name, presets_file)
        .map_err(preset_error)?
        .ok_or_else(|| preset_error(TitleStylePresetError::NotFound(name.trim().to_string())))
}

/// Saves the look and the animations of title `clip_id` of `project` under
/// `name` in `presets_file`, replacing the saved look of that name.
///
/// # Errors
///
/// When the clip is gone or is not a title, the name cannot be used, or the
/// file cannot be read or written.
pub fn save_look_of_title(
    presets_file: &Path,
    project: &Project,
    clip_id: ClipId,
    name: &str,
) -> CommandResult<SavedTitleStyleResponse> {
    let (_, clip) = project.require_clip(clip_id).map_err(CommandError::from)?;
    let ClipContent::Text(text) = &clip.content else {
        return Err(CommandError::new(
            ErrorCode::TitleStyleRefused,
            format!("clip {clip_id} is not a title"),
        ));
    };
    let saving = save_title_style_preset(presets_file, name, &text.style, &text.animations())
        .map_err(preset_error)?;
    Ok(SavedTitleStyleResponse {
        styles: title_styles(Some(presets_file)),
        replaced: saving == PresetSaving::Replaced,
    })
}

/// Deletes the saved look `name` from `presets_file`.
///
/// # Errors
///
/// When no saved look has this name, or the file cannot be read or written.
pub fn delete_saved_look(presets_file: &Path, name: &str) -> CommandResult<TitleStylesView> {
    delete_saved_title_style_preset(presets_file, name).map_err(preset_error)?;
    Ok(title_styles(Some(presets_file)))
}

fn preset_error(error: TitleStylePresetError) -> CommandError {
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

// ----- The tiles -----

/// What a tile shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TextTileSubject {
    /// A text template, moving.
    Template {
        /// Its id.
        id: String,
    },
    /// One of Kadr's letterings, or a look the user saved (which may move).
    TitleStyle {
        /// Its name.
        name: String,
    },
    /// A way to appear.
    Entry {
        /// Which one.
        animation: TextAnimationKindChoice,
        /// Which way a slide goes (up when left out).
        #[serde(default)]
        direction: Option<TextSlideDirectionChoice>,
    },
    /// A way to disappear.
    Exit {
        /// Which one.
        animation: TextAnimationKindChoice,
        /// Which way a slide goes (up when left out).
        #[serde(default)]
        direction: Option<TextSlideDirectionChoice>,
    },
    /// What a title does while it stays, at its own speed.
    Loop {
        /// Which one.
        animation: TextLoopKindChoice,
    },
    /// A font, still.
    Font {
        /// Its family.
        family: String,
    },
}

/// One tile to draw.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextTileRequest {
    /// What it shows.
    pub subject: TextTileSubject,
    /// The words on it.
    pub text: String,
    /// Its width, in pixels.
    pub width: u32,
    /// Its height, in pixels.
    pub height: u32,
    /// The moment, from when the tile started playing. It may just grow: the
    /// tile starts again by itself.
    pub time_ticks: u64,
}

/// Draws tiles, on a transparent ground: one message with the pictures one
/// after another, each as [`encode_rgba_picture`] writes it, in the order asked.
///
/// # Errors
///
/// When a template or a look does not exist, or a size cannot be drawn.
pub fn draw_text_tiles(
    requests: &[TextTileRequest],
    presets_file: Option<&Path>,
) -> CommandResult<Vec<u8>> {
    if requests.len() > MOST_TILES {
        return Err(CommandError::internal(format!(
            "{} tiles were asked at once; at most {MOST_TILES} are drawn",
            requests.len()
        )));
    }
    let mut message = Vec::new();
    for request in requests {
        let picture = draw_text_tile(request, presets_file)?;
        message.extend(encode_rgba_picture(
            picture.width,
            picture.height,
            &picture.rgba_pixels,
        ));
    }
    Ok(message)
}

/// A drawn tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawnTile {
    /// Its width, in pixels.
    pub width: u32,
    /// Its height, in pixels.
    pub height: u32,
    /// Its pixels, row by row: red, green, blue, alpha (straight).
    pub rgba_pixels: Vec<u8>,
}

/// Draws one tile.
///
/// # Errors
///
/// When the template or the look does not exist, or the size cannot be drawn.
pub fn draw_text_tile(
    request: &TextTileRequest,
    presets_file: Option<&Path>,
) -> CommandResult<DrawnTile> {
    let sides = 1..=LARGEST_TILE_SIDE;
    if !sides.contains(&request.width) || !sides.contains(&request.height) {
        return Err(CommandError::internal(format!(
            "a tile is from 1 to {LARGEST_TILE_SIDE} pixels on each side, not {} × {}",
            request.width, request.height
        )));
    }
    let text: String = request.text.chars().take(MOST_CHARACTERS).collect();
    let (look, animations) = look_of(&request.subject, &text, presets_file)?;
    let size = PictureSize {
        width_in_pixels: request.width,
        height_in_pixels: request.height,
    };
    let picture = TextTile::new(&text, &look, &animations, size)
        .draw_at(TimeSpan::from_ticks(request.time_ticks));
    Ok(DrawnTile {
        width: picture.width(),
        height: picture.height(),
        rgba_pixels: picture.into_raw(),
    })
}

/// The look and the animations a tile shows.
fn look_of(
    subject: &TextTileSubject,
    text: &str,
    presets_file: Option<&Path>,
) -> CommandResult<(TextStyle, TextAnimationSet)> {
    let edge = |animation: TextAnimationKindChoice, direction: Option<_>| {
        Some(TextAnimation {
            style: animation.style(direction.unwrap_or(TextSlideDirectionChoice::Up)),
            duration: TILE_ANIMATION_DURATION,
        })
    };
    let plain = || TextStyle::written_in(BUNDLED_FONT_FAMILY, Color::WHITE, 100.0);
    let still = TextAnimationSet::default();
    Ok(match subject {
        TextTileSubject::Template { id } => {
            let template = text_template_named(id).ok_or_else(|| {
                CommandError::new(
                    ErrorCode::TitleStyleNotFound,
                    format!("Kadr has no text template named \"{}\"", id.trim()),
                )
            })?;
            (
                template.style_for(text, TEMPLATE_CANVAS),
                template.animations,
            )
        }
        TextTileSubject::TitleStyle { name } => {
            let preset = title_style_named(name, presets_file)?;
            (preset.style, preset.animations.unwrap_or(still))
        }
        TextTileSubject::Entry {
            animation,
            direction,
        } => (
            plain().in_bold(),
            TextAnimationSet {
                entry: edge(*animation, *direction),
                ..still
            },
        ),
        TextTileSubject::Exit {
            animation,
            direction,
        } => (
            plain().in_bold(),
            TextAnimationSet {
                exit: edge(*animation, *direction),
                ..still
            },
        ),
        TextTileSubject::Loop { animation } => {
            let style = animation.style();
            (
                plain().in_bold(),
                TextAnimationSet {
                    looping: Some(TextLoopAnimation {
                        style,
                        period: style.default_period(),
                    }),
                    ..still
                },
            )
        }
        TextTileSubject::Font { family } => (
            TextStyle {
                font_family: family.clone(),
                ..plain()
            },
            still,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::{EditRequest, apply_edit_request};
    use kadr_core::history::EditSession;
    use kadr_core::project::ProjectSettings;
    use kadr_engine::title_style_presets::TITLE_STYLE_PRESETS_FILE_NAME;

    fn session_with_a_template(template: &str) -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
        let request: EditRequest = serde_json::from_value(serde_json::json!({
            "type": "addTextTemplate",
            "startTicks": 0,
            "text": "Lisbonne",
            "templateId": template,
        }))
        .unwrap();
        let outcome = apply_edit_request(&mut session, &mut false, &request).unwrap();
        (session, outcome.created_clip_ids[0])
    }

    #[test]
    fn the_library_lists_everything_under_the_names_requests_take() {
        let library = serde_json::to_value(text_library(None)).unwrap();
        assert_eq!(library["templateCategories"][0], "trending");
        assert!(library["templates"].as_array().unwrap().len() >= 30);
        assert_eq!(library["templates"][0]["category"], "trending");
        assert!(library["templates"][0]["cycle"]["durationTicks"].is_u64());
        assert_eq!(library["titleStyles"]["styles"][0]["name"], "soft_shadow");
        assert_eq!(library["animations"][0]["kind"], "fade");
        assert_eq!(library["animations"].as_array().unwrap().len(), 28);
        assert_eq!(library["loops"].as_array().unwrap().len(), 12);
        assert_eq!(library["fonts"][0]["family"], "Inter");
        assert_eq!(
            library["fontCategories"],
            serde_json::json!(["bold", "elegant", "handwritten", "retro", "mono"])
        );
    }

    /// The front ends translate the ids listed here: each needs its words in
    /// both languages (`apps/desktop/src/lib/i18n`, which the phone reads too).
    #[cfg(not(target_os = "android"))]
    #[test]
    fn everything_listed_has_its_words_in_both_languages() {
        let library = serde_json::to_value(text_library(None)).unwrap();
        let ids = |list: &serde_json::Value, field: Option<&str>| -> Vec<String> {
            let items = list.as_array().unwrap().iter();
            items
                .map(|item| field.map_or(item, |field| &item[field]))
                .map(|id| id.as_str().unwrap().to_string())
                .collect()
        };
        let keys: Vec<String> = [
            (
                "textTemplate.category",
                ids(&library["templateCategories"], None),
            ),
            ("textTemplate.name", ids(&library["templates"], Some("id"))),
            (
                "titleStyle.preset",
                ids(&library["titleStyles"]["styles"], Some("name")),
            ),
            (
                "textAnimation.kind",
                ids(&library["animations"], Some("kind")),
            ),
            ("textLoop.kind", ids(&library["loops"], Some("kind"))),
            ("font.category", ids(&library["fontCategories"], None)),
        ]
        .into_iter()
        .flat_map(|(prefix, ids)| ids.into_iter().map(move |id| format!("\"{prefix}.{id}\":")))
        .collect();
        assert!(keys.len() > 100);
        for language in ["en", "fr"] {
            let file_path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../apps/desktop/src/lib/i18n")
                .join(format!("messages.{language}.ts"));
            let messages = std::fs::read_to_string(file_path).unwrap();
            for key in &keys {
                assert!(messages.contains(key.as_str()), "{key} in {language}");
            }
        }
    }

    #[test]
    fn saved_looks_follow_the_letterings_and_a_broken_file_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join(TITLE_STYLE_PRESETS_FILE_NAME);
        let built_in_count = built_in_title_style_presets().len();

        let empty = title_styles(Some(&file_path));
        assert_eq!(empty.styles.len(), built_in_count);
        assert!(empty.styles.iter().all(|style| style.is_built_in));

        let (session, title) = session_with_a_template("night_neon");
        let saved = save_look_of_title(&file_path, session.project(), title, "Mine").unwrap();
        assert!(!saved.replaced);
        let mine = saved.styles.styles.last().unwrap();
        assert_eq!((mine.name.as_str(), mine.is_built_in), ("Mine", false));
        assert!(mine.cycle.is_some(), "its animations were kept");
        let preset = title_style_named("mine", Some(&file_path)).unwrap();
        assert!(preset.animations.unwrap().looping.is_some());

        let left = delete_saved_look(&file_path, "Mine").unwrap();
        assert_eq!(left.styles.len(), built_in_count);
        std::fs::write(&file_path, "not json").unwrap();
        let broken = title_styles(Some(&file_path));
        assert_eq!(broken.styles.len(), built_in_count);
        assert!(broken.problem.is_some());
    }

    #[test]
    fn preset_errors_get_codes_the_interface_explains() {
        let code = |error| preset_error(error).code;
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
                path: "a.json".into(),
                reason: "bad".into()
            }),
            ErrorCode::TitleStylesUnusable
        );
    }

    #[test]
    fn tiles_of_every_kind_come_in_one_message() {
        let requests: Vec<TextTileRequest> = [
            serde_json::json!({ "kind": "template", "id": "big_headline" }),
            serde_json::json!({ "kind": "titleStyle", "name": "sticker" }),
            serde_json::json!({ "kind": "entry", "animation": "riseByLetter" }),
            serde_json::json!({ "kind": "exit", "animation": "slide", "direction": "left" }),
            serde_json::json!({ "kind": "loop", "animation": "glowPulse" }),
            serde_json::json!({ "kind": "font", "family": "Pacifico" }),
        ]
        .into_iter()
        .map(|subject| {
            serde_json::from_value(serde_json::json!({
                "subject": subject,
                "text": "Été",
                "width": 120,
                "height": 60,
                "timeTicks": TimeSpan::from_milliseconds(900).ticks(),
            }))
            .unwrap()
        })
        .collect();
        let message = draw_text_tiles(&requests, None).unwrap();
        let tile_length = 8 + 120 * 60 * 4;
        assert_eq!(message.len(), requests.len() * tile_length);
        for tile in message.chunks_exact(tile_length) {
            assert_eq!(&tile[..8], &[120, 0, 0, 0, 60, 0, 0, 0]);
            let has_ink = tile[8..]
                .iter()
                .skip(3)
                .step_by(4)
                .any(|alpha| *alpha > 100);
            assert!(has_ink);
        }
    }

    #[test]
    fn unknown_subjects_and_sizes_are_refused() {
        let tile = |subject, width| TextTileRequest {
            subject,
            text: "Été".to_string(),
            width,
            height: 60,
            time_ticks: 0,
        };
        let unknown = TextTileSubject::Template {
            id: "nothing".to_string(),
        };
        let error = draw_text_tile(&tile(unknown, 100), None).unwrap_err();
        assert_eq!(error.code, ErrorCode::TitleStyleNotFound);
        let font = TextTileSubject::Font {
            family: "Inter".to_string(),
        };
        assert!(draw_text_tile(&tile(font.clone(), 0), None).is_err());
        assert!(draw_text_tile(&tile(font, 5000), None).is_err());
    }
}

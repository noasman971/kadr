//! Adding titles (docs/ux.md, "Add a title"): at the playhead, on a *Titles*
//! track above the videos, 3 seconds long, in one of a few ready-made styles,
//! from a text template or in a strong lettering (decision record 0155). A
//! template or a lettering can also be given to a title that is already there.

use kadr_core::clip::{AnimatableProperty, TextAlignment, TextStyle};
use kadr_core::commands::{
    AddClip, AddTrack, CreatedObjectsExt, SetClipPropertyValue, SetClipText, TrackPosition,
};
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::text_style::built_in_preset_named;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::text_templates::{
    SUBTITLE_PLACE, TextTemplate, apply_text_template, text_template_named,
};
use serde::Deserialize;

use super::title_style_settings::apply_title_style_preset;
use super::{EditOutcome, missing_created_object};

/// The name of the tracks titles go on (the front end translates it).
pub const TITLES_TRACK_NAME: &str = "Titles";
/// How long a new title lasts.
pub const TITLE_DURATION: TimeSpan = TimeSpan::from_whole_seconds(3);

/// A ready-made title style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TitleStyle {
    /// A title in the middle of the picture.
    Title,
    /// A line of text at the bottom, like a subtitle.
    Subtitle,
    /// One big word in the middle.
    BigWord,
}

impl TitleStyle {
    /// Font size as a fraction of the canvas height.
    fn font_size_fraction(self) -> f32 {
        match self {
            Self::Title => 0.09,
            Self::Subtitle => 0.05,
            Self::BigWord => 0.2,
        }
    }

    /// Vertical position as a fraction of the canvas height, from the centre (down is positive).
    fn vertical_position_fraction(self) -> f32 {
        match self {
            Self::Title | Self::BigWord => 0.0,
            Self::Subtitle => SUBTITLE_PLACE,
        }
    }
}

/// Adds a title at `start` with `text`, selected afterwards (its id is returned).
/// It goes on the first *Titles* track free at that time, or on a new one on top.
///
/// # Errors
///
/// The engine's refusal (an empty text, for example).
pub fn add_title(
    session: &mut EditSession,
    start: Timestamp,
    text: &str,
    style: TitleStyle,
) -> Result<EditOutcome, EditError> {
    let canvas_height = session.project().settings().canvas_size.height_in_pixels as f32;
    session.transaction("addTitle", |transaction| {
        let clip_id = place_title(transaction, start, text)?;
        let text_style = plain_style(style, canvas_height);
        transaction.execute(SetClipText::new(clip_id, text).with_style(text_style))?;
        let position_y = (canvas_height * style.vertical_position_fraction()).round();
        if position_y != 0.0 {
            transaction.execute(SetClipPropertyValue::new(
                clip_id,
                AnimatableProperty::PositionY,
                position_y,
            ))?;
        }
        Ok(EditOutcome {
            created_clip_ids: vec![clip_id],
            notices: Vec::new(),
        })
    })
}

/// The plain look of a ready-made style on a canvas.
fn plain_style(style: TitleStyle, canvas_height: f32) -> TextStyle {
    TextStyle {
        font_size_in_pixels: (canvas_height * style.font_size_fraction()).round(),
        alignment: TextAlignment::Center,
        ..TextStyle::default()
    }
}

/// Puts a title of `text` at `start`, in the middle of the canvas, on a
/// *Titles* track free then.
fn place_title(
    transaction: &mut Transaction<'_>,
    start: Timestamp,
    text: &str,
) -> Result<ClipId, EditError> {
    let track_id = free_titles_track_at(transaction, start)?;
    transaction
        .execute(AddClip::text(track_id, text, TITLE_DURATION, start))?
        .first_clip_id()
        .ok_or_else(missing_created_object)
}

// ----- Templates and letterings -----

/// One of Kadr's text templates, by its id (`"big_headline"`). Reading a
/// request with a name no template has fails.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct TextTemplateChoice(&'static TextTemplate);

impl TryFrom<String> for TextTemplateChoice {
    type Error = String;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        text_template_named(&id)
            .map(Self)
            .ok_or_else(|| format!("Kadr has no text template named \"{}\"", id.trim()))
    }
}

impl TextTemplateChoice {
    /// The template itself.
    pub fn template(self) -> &'static TextTemplate {
        self.0
    }
}

/// One of Kadr's strong letterings (the built-in title looks), by its id
/// (`"sticker"`). Reading a request with a name none has fails.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct TextEffectChoice(String);

impl TryFrom<String> for TextEffectChoice {
    type Error = String;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        built_in_preset_named(&id)
            .map(|preset| Self(preset.name))
            .ok_or_else(|| format!("Kadr has no text effect named \"{}\"", id.trim()))
    }
}

/// Gives a title a template: its look, size, animations and, unless the title
/// was moved, its place. The words and the timing stay (`applyTextTemplate`).
///
/// # Errors
///
/// The clip is gone or is not a title.
pub fn give_text_template(
    session: &mut EditSession,
    clip_id: ClipId,
    template: TextTemplateChoice,
) -> Result<EditOutcome, EditError> {
    session.transaction("applyTextTemplate", |transaction| {
        apply_text_template(transaction, clip_id, template.template())?;
        Ok(EditOutcome::default())
    })
}

/// Adds a title made from a template at `start` (`addTitle`).
///
/// # Errors
///
/// The engine's refusal (an empty text, for example).
pub fn add_text_template(
    session: &mut EditSession,
    start: Timestamp,
    text: &str,
    template: TextTemplateChoice,
) -> Result<EditOutcome, EditError> {
    session.transaction("addTitle", |transaction| {
        let clip_id = place_title(transaction, start, text)?;
        apply_text_template(transaction, clip_id, template.template())?;
        Ok(EditOutcome {
            created_clip_ids: vec![clip_id],
            notices: Vec::new(),
        })
    })
}

/// Gives a title one of Kadr's letterings; its words, size, place, timing and
/// animations stay (`applyTitleStyle`).
///
/// # Errors
///
/// The clip is gone or is not a title.
pub fn give_text_effect(
    session: &mut EditSession,
    clip_id: ClipId,
    effect: &TextEffectChoice,
) -> Result<EditOutcome, EditError> {
    match built_in_preset_named(&effect.0) {
        Some(preset) => apply_title_style_preset(session, clip_id, &preset),
        None => Ok(EditOutcome::default()),
    }
}

/// Adds a title in one of Kadr's letterings at `start`, in the middle of the
/// canvas (`addTitle`).
///
/// # Errors
///
/// The engine's refusal (an empty text, for example).
pub fn add_text_effect(
    session: &mut EditSession,
    start: Timestamp,
    text: &str,
    effect: &TextEffectChoice,
) -> Result<EditOutcome, EditError> {
    let canvas_height = session.project().settings().canvas_size.height_in_pixels as f32;
    session.transaction("addTitle", |transaction| {
        let clip_id = place_title(transaction, start, text)?;
        let plain = plain_style(TitleStyle::Title, canvas_height);
        let style = match built_in_preset_named(&effect.0) {
            Some(preset) => preset.applied_to(&plain),
            None => plain,
        };
        transaction.execute(SetClipText::new(clip_id, text).with_style(style))?;
        Ok(EditOutcome {
            created_clip_ids: vec![clip_id],
            notices: Vec::new(),
        })
    })
}

/// The first *Titles* track with room for a title at `start`, or a new one on top.
fn free_titles_track_at(
    transaction: &mut Transaction<'_>,
    start: Timestamp,
) -> Result<TrackId, EditError> {
    let end = start + TITLE_DURATION;
    let free_track = transaction
        .project()
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Video && track.name == TITLES_TRACK_NAME)
        .find(|track| {
            track
                .clips()
                .iter()
                .all(|clip| clip.timeline_end() <= start || end <= clip.timeline_start)
        })
        .map(|track| track.id);
    match free_track {
        Some(track_id) => Ok(track_id),
        None => transaction
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top).named(TITLES_TRACK_NAME))?
            .first_track_id()
            .ok_or_else(missing_created_object),
    }
}

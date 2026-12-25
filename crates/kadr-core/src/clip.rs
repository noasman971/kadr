//! Clips: pieces of media or text placed on a track of the timeline.
//!
//! A clip shows a range of a media file ([`MediaSegment`]), a text
//! ([`TextContent`]) or a subtitle cue ([`SubtitleCue`]). It also carries its volume, opacity, position, scale,
//! rotation and crop (most of them animatable by keyframes) and its effects.
//!
//! The pure operations on a clip (splitting it, trimming its start or end) live
//! here so they can be tested without a project; the commands call them.
//!
//! A media clip's **time mapping** (which moment of its file it shows at each
//! moment of the timeline) lives here too: a constant [`PlaybackSpeed`] or a
//! speed curve ([`SpeedRamp`], decision record 0115), forwards or backwards
//! ([`PlaybackDirection`], decision record 0116). Every other crate goes
//! through [`Clip::source_time_continued_at`] and
//! [`Clip::timeline_range_showing_source`].

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::animation::AnimatedValue;
use crate::beat_markers::{BeatMarker, BeatMarkers};
use crate::color::Color;
use crate::compositing::{BackgroundFill, BlendMode};
use crate::effect::{Effect, EffectKind};
use crate::error::EditError;
use crate::ids::{ClipId, EffectId, IdAllocator, MediaAssetId};
use crate::sound_fades::SoundFades;
use crate::speed_ramp::{SpeedRamp, span_of_signed_ticks};
use crate::subtitle::{SubtitleCue, split_cue_text_at_fraction};
use crate::text_animation::{
    TextAnimation, TextAnimationMoment, TextAnimationSet, TextLoopAnimation, loop_moment,
};
use crate::text_style::{LetterCase, TextBackground, TextGlow, TextOutline, TextShadow};
use crate::time::{TimeRange, TimeSpan, Timestamp};
use crate::transition::{
    EdgePhase, Transition, TransitionStyle, active_edge_style, fitted_edge_durations,
};

/// Error raised when a playback speed is out of range.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error(
    "{requested_multiplier} is not a valid speed: it must be between {} and {} (1 is normal speed)",
    PlaybackSpeed::SLOWEST_MULTIPLIER,
    PlaybackSpeed::FASTEST_MULTIPLIER
)]
pub struct PlaybackSpeedError {
    /// The rejected speed, as a multiplier.
    pub requested_multiplier: f64,
}

/// How fast a media clip plays, as an exact fraction: 2/1 plays twice as fast
/// (the clip lasts half as long), 1/2 plays at half speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "PlaybackSpeedFields", into = "PlaybackSpeedFields")]
pub struct PlaybackSpeed {
    numerator: u32,
    denominator: u32,
}

/// The serialized form of [`PlaybackSpeed`], checked on load.
#[derive(Serialize, Deserialize)]
struct PlaybackSpeedFields {
    numerator: u32,
    denominator: u32,
}

impl TryFrom<PlaybackSpeedFields> for PlaybackSpeed {
    type Error = PlaybackSpeedError;

    fn try_from(fields: PlaybackSpeedFields) -> Result<Self, Self::Error> {
        PlaybackSpeed::from_fraction(fields.numerator, fields.denominator)
    }
}

impl From<PlaybackSpeed> for PlaybackSpeedFields {
    fn from(speed: PlaybackSpeed) -> Self {
        Self {
            numerator: speed.numerator,
            denominator: speed.denominator,
        }
    }
}

/// Speeds given as decimals are rounded to this precision (1/1000).
const SPEED_MULTIPLIER_PRECISION: u32 = 1_000;

impl PlaybackSpeed {
    /// Normal speed.
    pub const NORMAL: Self = Self {
        numerator: 1,
        denominator: 1,
    };
    /// The slowest allowed speed (10 times slower).
    pub const SLOWEST_MULTIPLIER: f64 = 0.1;
    /// The fastest allowed speed (16 times faster).
    pub const FASTEST_MULTIPLIER: f64 = 16.0;

    /// A speed of `numerator / denominator`, stored in lowest terms.
    ///
    /// # Errors
    ///
    /// Fails when the speed is outside [`Self::SLOWEST_MULTIPLIER`] to
    /// [`Self::FASTEST_MULTIPLIER`], or when the denominator is zero.
    pub fn from_fraction(numerator: u32, denominator: u32) -> Result<Self, PlaybackSpeedError> {
        let requested_multiplier = if denominator == 0 {
            f64::INFINITY
        } else {
            f64::from(numerator) / f64::from(denominator)
        };
        if !(Self::SLOWEST_MULTIPLIER..=Self::FASTEST_MULTIPLIER).contains(&requested_multiplier) {
            return Err(PlaybackSpeedError {
                requested_multiplier,
            });
        }
        let common_divisor = greatest_common_divisor(numerator, denominator);
        Ok(Self {
            numerator: numerator / common_divisor,
            denominator: denominator / common_divisor,
        })
    }

    /// A speed given as a decimal multiplier (1.5 = one and a half times faster),
    /// rounded to the nearest thousandth.
    ///
    /// # Errors
    ///
    /// Fails when the speed is not finite or out of range.
    pub fn from_multiplier(multiplier: f64) -> Result<Self, PlaybackSpeedError> {
        let out_of_range = !multiplier.is_finite()
            || !(Self::SLOWEST_MULTIPLIER..=Self::FASTEST_MULTIPLIER).contains(&multiplier);
        if out_of_range {
            return Err(PlaybackSpeedError {
                requested_multiplier: multiplier,
            });
        }
        let thousandths = (multiplier * f64::from(SPEED_MULTIPLIER_PRECISION)).round() as u32;
        Self::from_fraction(thousandths, SPEED_MULTIPLIER_PRECISION)
    }

    /// The speed as a decimal multiplier, **for display only**.
    pub fn as_multiplier(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }

    /// The speed in thousandths (1.5 gives 1500), or `None` when it is not a
    /// whole number of thousandths (a speed built from another fraction).
    pub fn in_thousandths(self) -> Option<u32> {
        SPEED_MULTIPLIER_PRECISION
            .is_multiple_of(self.denominator)
            .then(|| self.numerator * (SPEED_MULTIPLIER_PRECISION / self.denominator))
    }

    /// How long a range of the source file lasts on the timeline at this speed.
    pub fn timeline_span_for_source_span(self, source_span: TimeSpan) -> TimeSpan {
        source_span.scaled_by_ratio(u64::from(self.denominator), u64::from(self.numerator))
    }

    /// How much of the source file plays during a span of the timeline at this speed.
    pub fn source_span_for_timeline_span(self, timeline_span: TimeSpan) -> TimeSpan {
        timeline_span.scaled_by_ratio(u64::from(self.numerator), u64::from(self.denominator))
    }
}

impl fmt::Display for PlaybackSpeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "×{}", self.as_multiplier())
    }
}

/// Euclid's algorithm. Returns 1 when both numbers are zero.
fn greatest_common_divisor(mut first: u32, mut second: u32) -> u32 {
    while second != 0 {
        (first, second) = (second, first % second);
    }
    first.max(1)
}

/// Which way a media clip plays (decision record 0116).
///
/// Saved as `"forward"`, `"reversed"` or `"reversed_without_sound"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackDirection {
    /// From the range's start to its end.
    #[default]
    Forward,
    /// From the range's end back to its start, pictures and sound.
    Reversed,
    /// The pictures from the range's end back to its start, without sound.
    ReversedWithoutSound,
}

impl PlaybackDirection {
    /// Whether the clip plays backwards.
    pub fn is_reversed(self) -> bool {
        self != PlaybackDirection::Forward
    }

    /// Whether the clip's sound is heard (its volume aside).
    pub fn plays_sound(self) -> bool {
        self != PlaybackDirection::ReversedWithoutSound
    }

    /// The name used in files and tools, for example `"reversed"`.
    pub fn name(self) -> &'static str {
        match self {
            PlaybackDirection::Forward => "forward",
            PlaybackDirection::Reversed => "reversed",
            PlaybackDirection::ReversedWithoutSound => "reversed_without_sound",
        }
    }
}

/// A range of a media file, played at a constant speed or along a speed curve,
/// forwards or backwards.
///
/// The moment shown `t` after the clip's start is the range's start plus the
/// file played so far ("played offset", rounded down to a tick), or, played
/// backwards, the tick before the range's end minus it: the mirror image inside
/// the range, so a reversed clip shows exactly the frames the forward one does,
/// in the other order (decision record 0116).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaSegment {
    /// The media file.
    pub media_asset_id: MediaAssetId,
    /// Where the range starts in the source file.
    pub source_start: Timestamp,
    /// Where the range ends in the source file (excluded).
    pub source_end: Timestamp,
    /// How fast it plays. Normal when the clip follows a speed curve.
    pub speed: PlaybackSpeed,
    /// Which way it plays.
    #[serde(default)]
    pub direction: PlaybackDirection,
    /// A speed changing along the clip, in place of [`Self::speed`]. The clip's
    /// length is the ramp's; its range is what the ramp plays (checked by the
    /// project validation).
    #[serde(default)]
    pub speed_ramp: Option<SpeedRamp>,
    /// Whether the sound keeps its pitch when the speed changes (the default),
    /// or plays higher when faster and lower when slower, like a tape (decision
    /// record 0111).
    pub keeps_pitch: bool,
}

impl MediaSegment {
    /// The range from `source_start` to `source_end` of a file, played forwards
    /// at normal speed.
    pub fn new(
        media_asset_id: MediaAssetId,
        source_start: Timestamp,
        source_end: Timestamp,
    ) -> Self {
        Self {
            media_asset_id,
            source_start,
            source_end,
            speed: PlaybackSpeed::NORMAL,
            direction: PlaybackDirection::Forward,
            speed_ramp: None,
            keeps_pitch: true,
        }
    }

    /// Length of the range in the source file (zero if the range is inverted).
    pub fn source_span(&self) -> TimeSpan {
        self.source_end
            .span_since(self.source_start)
            .unwrap_or(TimeSpan::ZERO)
    }

    /// How long the range lasts on the timeline.
    pub fn timeline_duration(&self) -> TimeSpan {
        match &self.speed_ramp {
            Some(ramp) => ramp.timeline_duration,
            None => self.speed.timeline_span_for_source_span(self.source_span()),
        }
    }

    /// Whether it plays at one speed from start to end (normal or not).
    pub fn has_constant_speed(&self) -> bool {
        self.speed_ramp.is_none()
    }

    /// Whether its sound's pitch follows its speed, like a tape: the pitch
    /// choice is off and it plays at one speed other than normal. Along a speed
    /// curve the sound always keeps its pitch; the choice applies again once
    /// the clip plays at one speed (decision record 0111).
    pub fn pitch_follows_speed(&self) -> bool {
        !self.keeps_pitch && self.has_constant_speed() && self.speed != PlaybackSpeed::NORMAL
    }

    /// The speed `time_in_clip` after the clip's start, **for display only**.
    pub fn speed_at(&self, time_in_clip: TimeSpan) -> f64 {
        self.speed_ramp.as_ref().map_or_else(
            || self.speed.as_multiplier(),
            |ramp| ramp.speed_at(time_in_clip),
        )
    }

    /// How much of the file has played `time_in_clip` ticks after the clip's
    /// start, rounded down, in the order it plays: negative before the clip's
    /// start, going on past its end (a constant speed goes on; a speed curve
    /// keeps its first speed before its first keyframe and its last speed after
    /// its last one).
    pub fn played_offset_continued_at(&self, time_in_clip: i128) -> i128 {
        if let Some(ramp) = &self.speed_ramp {
            return ramp.source_offset_continued_at(time_in_clip);
        }
        let elapsed = span_of_signed_ticks(time_in_clip.abs());
        let played = i128::from(self.speed.source_span_for_timeline_span(elapsed).ticks());
        if time_in_clip < 0 { -played } else { played }
    }

    /// The latest moment from the clip's start (ticks, maybe outside the clip)
    /// that has played at most `played_offset`: when the clip starts showing
    /// that moment of its file (rounded like [`PlaybackSpeed::timeline_span_for_source_span`]).
    pub fn time_in_clip_reaching(&self, played_offset: i128) -> i128 {
        if let Some(ramp) = &self.speed_ramp {
            return ramp.time_in_clip_reaching(played_offset);
        }
        let played = span_of_signed_ticks(played_offset.abs());
        let elapsed = i128::from(self.speed.timeline_span_for_source_span(played).ticks());
        if played_offset < 0 { -elapsed } else { elapsed }
    }

    /// The moment of the file shown `time_in_clip` ticks after the clip's
    /// start, going on past the clip's edges as
    /// [`Self::played_offset_continued_at`] does. Never before the file's
    /// start; past the file's end, the caller holds its last frame.
    pub fn source_time_continued_at(&self, time_in_clip: i128) -> Timestamp {
        let played = self.played_offset_continued_at(time_in_clip);
        let ticks = if self.direction.is_reversed() {
            i128::from(self.source_end.ticks()) - 1 - played
        } else {
            i128::from(self.source_start.ticks()) + played
        };
        Timestamp::from_ticks(u64::try_from(ticks.max(0)).unwrap_or(u64::MAX))
    }

    /// When, from the clip's start (ticks, maybe outside the clip), the clip
    /// shows the moments of its file from `range_start` to `range_end`
    /// (excluded), going on past its edges: `(start, end)`, `end` never before
    /// `start`. Played backwards, the range's end is shown first.
    pub fn times_in_clip_showing(
        &self,
        range_start: Timestamp,
        range_end: Timestamp,
    ) -> (i128, i128) {
        let (first_played, end_played) = if self.direction.is_reversed() {
            let end = i128::from(self.source_end.ticks());
            (
                end - i128::from(range_end.ticks()),
                end - i128::from(range_start.ticks()),
            )
        } else {
            let start = i128::from(self.source_start.ticks());
            (
                i128::from(range_start.ticks()) - start,
                i128::from(range_end.ticks()) - start,
            )
        };
        let start = self.time_in_clip_reaching(first_played);
        (start, self.time_in_clip_reaching(end_played).max(start))
    }

    /// How long the clip could go on past its end before its file runs out,
    /// for a file lasting `file_duration` (going forwards, its end; backwards,
    /// its beginning).
    pub fn timeline_span_left_after_end(&self, file_duration: TimeSpan) -> TimeSpan {
        let file_end = Timestamp::ZERO + file_duration;
        let left_in_source = if self.direction.is_reversed() {
            self.source_start.span_since(Timestamp::ZERO)
        } else {
            file_end.span_since(self.source_end)
        }
        .unwrap_or(TimeSpan::ZERO);
        match &self.speed_ramp {
            None => self.speed.timeline_span_for_source_span(left_in_source),
            Some(ramp) => {
                let available = i128::from((self.source_span() + left_in_source).ticks());
                let last_moment = ramp.time_in_clip_reaching(available);
                span_of_signed_ticks(last_moment - i128::from(ramp.timeline_duration.ticks()))
            }
        }
    }

    /// The part played during the first `time_in_clip` of the clip, and the rest.
    fn split_at_time_in_clip(&self, time_in_clip: TimeSpan) -> (MediaSegment, MediaSegment) {
        let rest_duration = self
            .timeline_duration()
            .checked_sub(time_in_clip)
            .unwrap_or(TimeSpan::ZERO);
        let (first_ramp, rest_ramp, first_span, played_before_rest) = match &self.speed_ramp {
            Some(ramp) => {
                let first = ramp.window(TimeSpan::ZERO, time_in_clip);
                let rest = ramp.window(time_in_clip, rest_duration);
                let first_span = first.source_span();
                (
                    Some(first),
                    Some(rest),
                    first_span,
                    ramp.source_offset_at(time_in_clip),
                )
            }
            None => {
                let played = self.speed.source_span_for_timeline_span(time_in_clip);
                (None, None, played, played)
            }
        };
        let mut first = MediaSegment {
            speed_ramp: first_ramp,
            ..self.clone()
        };
        let mut rest = MediaSegment {
            speed_ramp: rest_ramp,
            ..self.clone()
        };
        if self.direction.is_reversed() {
            first.source_start = self
                .source_end
                .checked_sub(first_span)
                .unwrap_or(self.source_start);
            rest.source_end = self
                .source_end
                .checked_sub(played_before_rest)
                .unwrap_or(self.source_start);
        } else {
            first.source_end = self.source_start + first_span;
            rest.source_start = self.source_start + played_before_rest;
        }
        (first, rest)
    }

    /// The segment once the clip's first `removed_span` (timeline) is cut off.
    fn without_start(&self, removed_span: TimeSpan) -> MediaSegment {
        let (_, rest) = self.split_at_time_in_clip(removed_span);
        rest
    }

    /// The segment once the clip starts `added_span` earlier, its end staying.
    fn with_start_extended(&self, added_span: TimeSpan) -> Option<MediaSegment> {
        let mut extended = self.clone();
        let revealed = match &self.speed_ramp {
            Some(ramp) => {
                let ramp = ramp.extended_earlier(added_span);
                let revealed = span_of_signed_ticks(
                    ramp.source_offset_continued_at(i128::from(added_span.ticks())),
                );
                extended.speed_ramp = Some(ramp);
                revealed
            }
            None => self.speed.source_span_for_timeline_span(added_span),
        };
        if self.direction.is_reversed() {
            extended.source_end = self.source_end + revealed;
        } else {
            extended.source_start = self.source_start.checked_sub(revealed)?;
        }
        Some(extended)
    }

    /// The same way of playing (speed or speed curve, direction) over another
    /// file, `media_asset_id`, from `source_start`: as much of the range as the
    /// file holds before `file_end`. A shorter file makes the clip stop where
    /// it runs out: a speed curve keeps its beginning on the clip's start, and
    /// played backwards the clip starts on the file's end. `None` when nothing
    /// of the file is left from `source_start`.
    pub(crate) fn moved_to_file(
        &self,
        media_asset_id: MediaAssetId,
        source_start: Timestamp,
        file_end: Timestamp,
    ) -> Option<MediaSegment> {
        let available = file_end
            .span_since(source_start)
            .filter(|span| !span.is_zero())?;
        let mut moved = MediaSegment {
            media_asset_id,
            source_start,
            source_end: source_start + self.source_span(),
            ..self.clone()
        };
        if moved.source_end <= file_end {
            return Some(moved);
        }
        if moved.speed_ramp.is_none() {
            moved.source_end = file_end;
            return Some(moved);
        }
        let duration =
            span_of_signed_ticks(moved.time_in_clip_reaching(i128::from(available.ticks())));
        let mut shortened = moved.with_timeline_duration(duration)?;
        if shortened.direction.is_reversed() {
            let played = shortened.source_span();
            shortened.source_end = file_end;
            shortened.source_start = file_end.checked_sub(played)?;
        }
        (!shortened.source_span().is_zero()).then_some(shortened)
    }

    /// The segment lasting `new_duration` on the timeline, its start staying.
    fn with_timeline_duration(&self, new_duration: TimeSpan) -> Option<MediaSegment> {
        let mut changed = self.clone();
        let played = match &self.speed_ramp {
            Some(ramp) => {
                let ramp = ramp.window(TimeSpan::ZERO, new_duration);
                let played = ramp.source_span();
                changed.speed_ramp = Some(ramp);
                played
            }
            None => self.speed.source_span_for_timeline_span(new_duration),
        };
        if self.direction.is_reversed() {
            changed.source_start = self.source_end.checked_sub(played)?;
        } else {
            changed.source_end = self.source_start + played;
        }
        Some(changed)
    }
}

/// One picture of a video held for some time: a freeze frame (decision record
/// 0097). It is drawn like the video at `source_time`, with the clip's effects
/// (a tracked blur hides the region it has at that moment, a stabilisation
/// corrects that frame), and plays no sound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrozenFrame {
    /// The video.
    pub media_asset_id: MediaAssetId,
    /// The moment of the video whose picture is held.
    pub source_time: Timestamp,
    /// How long the picture is held on the timeline.
    pub duration: TimeSpan,
}

/// Horizontal alignment of text lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignment {
    /// Lines start on the left.
    Left,
    /// Lines are centred.
    #[default]
    Center,
    /// Lines end on the right.
    Right,
}

/// How a text looks. Lengths are in pixels of the project canvas; effects are
/// drawn under the letters, from the bottom: box, shadow, glow, outline
/// (decision record 0090, and [`crate::text_style`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    /// Font name, for example `"Inter"`.
    pub font_family: String,
    /// Font size, in pixels of the project canvas.
    pub font_size_in_pixels: f32,
    /// Text colour.
    pub color: Color,
    /// Alignment of the lines.
    pub alignment: TextAlignment,
    /// Bold: the font's bold face, or thickened letters when it has none.
    pub is_bold: bool,
    /// Italic: the font's italic face, or slanted letters when it has none.
    pub is_italic: bool,
    /// A line under the letters.
    pub is_underlined: bool,
    /// The case shown (the words stay as typed).
    pub letter_case: LetterCase,
    /// Space added between letters (negative: letters closer together).
    pub letter_spacing_in_pixels: f32,
    /// Space between lines, as a multiple of the normal space (1.2 font sizes).
    pub line_spacing: f32,
    /// A line around every letter.
    pub outline: Option<TextOutline>,
    /// A shadow under the letters.
    pub shadow: Option<TextShadow>,
    /// A soft light around the letters.
    pub glow: Option<TextGlow>,
    /// A box behind the whole text.
    pub background: Option<TextBackground>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_family: "Inter".to_string(),
            font_size_in_pixels: 64.0,
            color: Color::WHITE,
            alignment: TextAlignment::Center,
            is_bold: false,
            is_italic: false,
            is_underlined: false,
            letter_case: LetterCase::AsTyped,
            letter_spacing_in_pixels: 0.0,
            line_spacing: 1.0,
            outline: None,
            shadow: None,
            glow: None,
            background: None,
        }
    }
}

/// A text shown for some time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextContent {
    /// The text. Line breaks are kept.
    pub text: String,
    /// How long the text stays on screen.
    pub duration: TimeSpan,
    /// How it looks.
    pub style: TextStyle,
    /// How the text appears, over its first moments.
    pub entry_animation: Option<TextAnimation>,
    /// How the text disappears, over its last moments.
    pub exit_animation: Option<TextAnimation>,
    /// What the text does between the two, again and again.
    pub loop_animation: Option<TextLoopAnimation>,
}

impl TextContent {
    /// A text without animations.
    pub fn new(text: impl Into<String>, duration: TimeSpan, style: TextStyle) -> Self {
        Self {
            text: text.into(),
            duration,
            style,
            entry_animation: None,
            exit_animation: None,
            loop_animation: None,
        }
    }

    /// The animation playing `time_in_clip` after the text appears, with where it
    /// is. The entry and the exit are shortened to fit a shorter text (see
    /// [`fitted_edge_durations`]); the loop plays between them.
    pub fn animation_at(&self, time_in_clip: TimeSpan) -> TextAnimationMoment {
        let style_and_duration =
            |animation: Option<TextAnimation>| animation.map(|it| (it.style, it.duration));
        let edge = active_edge_style(
            style_and_duration(self.entry_animation),
            style_and_duration(self.exit_animation),
            time_in_clip,
            self.duration,
        );
        if let Some((style, phase)) = edge {
            return TextAnimationMoment::Edge { style, phase };
        }
        let Some(loop_animation) = self.loop_animation else {
            return TextAnimationMoment::Still;
        };
        let (entry_duration, exit_duration) = fitted_edge_durations(
            self.entry_animation.map(|animation| animation.duration),
            self.exit_animation.map(|animation| animation.duration),
            self.duration,
        );
        let time_in_clip = time_in_clip.min(self.duration);
        let time_since_start = time_in_clip
            .checked_sub(entry_duration.unwrap_or(TimeSpan::ZERO))
            .unwrap_or(TimeSpan::ZERO);
        let time_before_exit = exit_duration.map(|exit_duration| {
            self.duration
                .checked_sub(exit_duration)
                .and_then(|exit_start| exit_start.checked_sub(time_in_clip))
                .unwrap_or(TimeSpan::ZERO)
        });
        loop_moment(
            loop_animation,
            time_since_start,
            entry_duration.is_some(),
            time_before_exit,
        )
    }

    /// How the text appears, lives and disappears.
    pub fn animations(&self) -> TextAnimationSet {
        TextAnimationSet {
            entry: self.entry_animation,
            looping: self.loop_animation,
            exit: self.exit_animation,
        }
    }
}

/// What a clip shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipContent {
    /// A range of a video, audio or image file.
    Media(MediaSegment),
    /// A text.
    Text(TextContent),
    /// A subtitle cue, on a subtitle track (which gives its style).
    Subtitle(SubtitleCue),
    /// One picture of a video, held: a freeze frame.
    FrozenFrame(FrozenFrame),
}

impl ClipContent {
    /// How long the content lasts on the timeline.
    pub fn timeline_duration(&self) -> TimeSpan {
        match self {
            ClipContent::Media(segment) => segment.timeline_duration(),
            ClipContent::Text(text) => text.duration,
            ClipContent::Subtitle(cue) => cue.duration,
            ClipContent::FrozenFrame(frozen_frame) => frozen_frame.duration,
        }
    }

    /// The same content, from the same start, lasting `new_duration` on the
    /// timeline. `None` when a segment played backwards would reach before the
    /// beginning of its file.
    pub fn with_timeline_duration(&self, new_duration: TimeSpan) -> Option<Self> {
        if let ClipContent::Media(segment) = self {
            return segment
                .with_timeline_duration(new_duration)
                .map(ClipContent::Media);
        }
        let mut content = self.clone();
        match &mut content {
            ClipContent::Media(_) => {}
            ClipContent::Text(text) => text.duration = new_duration,
            ClipContent::Subtitle(cue) => cue.duration = new_duration,
            ClipContent::FrozenFrame(frozen_frame) => frozen_frame.duration = new_duration,
        }
        Some(content)
    }
}

/// Part of the picture removed from each edge of a clip, as a fraction of the
/// source picture (0 = nothing removed, 0.25 = a quarter).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CropInsets {
    /// Fraction removed from the left edge.
    pub left_fraction: f32,
    /// Fraction removed from the top edge.
    pub top_fraction: f32,
    /// Fraction removed from the right edge.
    pub right_fraction: f32,
    /// Fraction removed from the bottom edge.
    pub bottom_fraction: f32,
}

/// Where and how a clip's picture is placed on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipTransform {
    /// Horizontal offset of the clip's centre from the canvas centre; right is positive.
    pub position_x_in_pixels: AnimatedValue,
    /// Vertical offset of the clip's centre from the canvas centre; down is positive.
    pub position_y_in_pixels: AnimatedValue,
    /// Size multiplier. At 1 the picture fits entirely inside the canvas.
    pub scale_factor: AnimatedValue,
    /// Clockwise rotation around the clip's centre.
    pub rotation_in_degrees: AnimatedValue,
    /// Edges removed from the source picture.
    pub crop: CropInsets,
    /// Whether the picture is mirrored left to right (decision record 0098).
    /// The flip turns the cropped picture over around its own centre, before
    /// the scale, rotation and position: the crop and the tracked blurs, given
    /// on the source picture, follow what they cover.
    pub is_flipped_horizontally: bool,
    /// Whether the picture is mirrored top to bottom, like
    /// `is_flipped_horizontally`.
    pub is_flipped_vertically: bool,
}

impl ClipTransform {
    /// Whether the picture is mirrored in either direction.
    pub fn is_flipped(&self) -> bool {
        self.is_flipped_horizontally || self.is_flipped_vertically
    }
}

impl Default for ClipTransform {
    fn default() -> Self {
        Self {
            position_x_in_pixels: AnimatedValue::constant(0.0),
            position_y_in_pixels: AnimatedValue::constant(0.0),
            scale_factor: AnimatedValue::constant(1.0),
            rotation_in_degrees: AnimatedValue::constant(0.0),
            crop: CropInsets::default(),
            is_flipped_horizontally: false,
            is_flipped_vertically: false,
        }
    }
}

/// The clip properties that can be animated with keyframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimatableProperty {
    /// Sound level multiplier: 0 silent, 1 unchanged, up to 4 (about +12 dB).
    Volume,
    /// 0 invisible to 1 opaque.
    Opacity,
    /// Horizontal position, in pixels from the canvas centre.
    PositionX,
    /// Vertical position, in pixels from the canvas centre.
    PositionY,
    /// Size multiplier.
    Scale,
    /// Clockwise rotation in degrees.
    Rotation,
}

impl AnimatableProperty {
    /// Every animatable property, in display order.
    pub const ALL: [AnimatableProperty; 6] = [
        AnimatableProperty::Volume,
        AnimatableProperty::Opacity,
        AnimatableProperty::PositionX,
        AnimatableProperty::PositionY,
        AnimatableProperty::Scale,
        AnimatableProperty::Rotation,
    ];

    /// The name used in messages, for example `"opacity"`.
    pub fn display_name(self) -> &'static str {
        match self {
            AnimatableProperty::Volume => "volume",
            AnimatableProperty::Opacity => "opacity",
            AnimatableProperty::PositionX => "horizontal position",
            AnimatableProperty::PositionY => "vertical position",
            AnimatableProperty::Scale => "scale",
            AnimatableProperty::Rotation => "rotation",
        }
    }

    /// The smallest and largest allowed values (both included).
    pub fn allowed_range(self) -> (f32, f32) {
        match self {
            AnimatableProperty::Volume => (0.0, 4.0),
            AnimatableProperty::Opacity => (0.0, 1.0),
            AnimatableProperty::PositionX | AnimatableProperty::PositionY => {
                (-100_000.0, 100_000.0)
            }
            AnimatableProperty::Scale => (0.01, 100.0),
            AnimatableProperty::Rotation => (-3_600.0, 3_600.0),
        }
    }

    /// Whether `value` is finite and inside [`Self::allowed_range`].
    pub fn accepts_value(self, value: f32) -> bool {
        let (minimum, maximum) = self.allowed_range();
        value.is_finite() && (minimum..=maximum).contains(&value)
    }
}

impl fmt::Display for AnimatableProperty {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.display_name())
    }
}

/// A clip placed on a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Identifier inside the project.
    pub id: ClipId,
    /// What the clip shows.
    pub content: ClipContent,
    /// Where the clip starts on the timeline.
    pub timeline_start: Timestamp,
    /// Sound level multiplier (see [`AnimatableProperty::Volume`]).
    pub volume_multiplier: AnimatedValue,
    /// 0 invisible to 1 opaque.
    pub opacity: AnimatedValue,
    /// How the picture's colours combine with what is below it.
    pub blend_mode: BlendMode,
    /// What fills the canvas around a video or image smaller than it, under
    /// the clip (`None`: the project's background colour, or the tracks below).
    pub background_fill: Option<BackgroundFill>,
    /// Position, scale, rotation and crop.
    pub transform: ClipTransform,
    /// Effects. Tracked blurs apply to the source picture first, then the colour
    /// adjustments in list order, then the colour LUT (see [`crate::effect`]).
    pub effects: Vec<Effect>,
    /// How the picture enters, over the clip's first moments (videos and images).
    pub entry_transition: Option<Transition>,
    /// How the picture leaves, over the clip's last moments (videos and images).
    pub exit_transition: Option<Transition>,
    /// How much of its end the clip lent to the transition of the clip after
    /// it: its end was moved earlier by this much, so that its last pictures
    /// play under that transition instead of alone before it (decision record
    /// 0154). Giving them back moves the end later again; moving the end later
    /// by hand takes them back first. Zero, and left out of the file, for a
    /// clip that lent nothing.
    #[serde(default, skip_serializing_if = "TimeSpan::is_zero_ref")]
    pub lent_to_transition: TimeSpan,
    /// How the sound rises at the clip's start and falls at its end (clips with
    /// sound). Multiplies [`Clip::volume_multiplier`].
    pub sound_fades: SoundFades,
    /// The beats found in the clip's sound, by source time (decision record
    /// 0112), or `None` before any analysis.
    pub beat_markers: Option<BeatMarkers>,
}

impl Clip {
    /// A clip with default properties: full volume, opaque, centred, no effect,
    /// no transition, no sound fade.
    pub fn new(id: ClipId, content: ClipContent, timeline_start: Timestamp) -> Self {
        Self {
            id,
            content,
            timeline_start,
            volume_multiplier: AnimatedValue::constant(1.0),
            opacity: AnimatedValue::constant(1.0),
            blend_mode: BlendMode::Normal,
            background_fill: None,
            transform: ClipTransform::default(),
            effects: Vec::new(),
            entry_transition: None,
            exit_transition: None,
            lent_to_transition: TimeSpan::ZERO,
            sound_fades: SoundFades::NONE,
            beat_markers: None,
        }
    }

    /// The transition playing `time_in_clip` after the clip's start, with where
    /// it is, or `None` while the picture is settled. Times past the clip's edges
    /// are clamped to them. Transitions longer than the clip are shortened to fit
    /// (see [`fitted_edge_durations`]).
    pub fn transition_at(&self, time_in_clip: TimeSpan) -> Option<(TransitionStyle, EdgePhase)> {
        let style_and_duration =
            |transition: Option<Transition>| transition.map(|it| (it.style, it.duration));
        active_edge_style(
            style_and_duration(self.entry_transition),
            style_and_duration(self.exit_transition),
            time_in_clip,
            self.timeline_duration(),
        )
    }

    /// How long the clip lasts on the timeline.
    pub fn timeline_duration(&self) -> TimeSpan {
        self.content.timeline_duration()
    }

    /// Where the clip ends on the timeline (excluded).
    pub fn timeline_end(&self) -> Timestamp {
        self.timeline_start + self.timeline_duration()
    }

    /// Whether `timeline_time` falls inside the clip (start included, end excluded).
    pub fn contains_timeline_time(&self, timeline_time: Timestamp) -> bool {
        self.timeline_start <= timeline_time && timeline_time < self.timeline_end()
    }

    /// The media file shown, or `None` for a text clip.
    pub fn media_asset_id(&self) -> Option<MediaAssetId> {
        match &self.content {
            ClipContent::Media(segment) => Some(segment.media_asset_id),
            ClipContent::FrozenFrame(frozen_frame) => Some(frozen_frame.media_asset_id),
            ClipContent::Text(_) | ClipContent::Subtitle(_) => None,
        }
    }

    /// Whether the clip is a freeze frame (one picture of a video, held).
    pub fn is_frozen_frame(&self) -> bool {
        matches!(self.content, ClipContent::FrozenFrame(_))
    }

    /// The moment of the source file shown at `timeline_time`, for media clips
    /// whose range contains that time (for a freeze frame, its held moment).
    pub fn source_time_at(&self, timeline_time: Timestamp) -> Option<Timestamp> {
        if !self.contains_timeline_time(timeline_time) {
            return None;
        }
        self.source_time_continued_at(timeline_time)
    }

    /// When the clip shows the moments of its file from `source_start` to
    /// `source_end` (excluded), on the timeline (start included, end excluded):
    /// the part of that range inside the clip's own range, for media clips.
    /// `None` when the clip shows none of it. Played backwards, the range's end
    /// comes first; a sped-up clip may show a very short range in less than a
    /// tick, reported as an empty range at its moment. A freeze frame shows its
    /// held moment for its whole length.
    pub fn timeline_range_showing_source(
        &self,
        source_start: Timestamp,
        source_end: Timestamp,
    ) -> Option<(Timestamp, Timestamp)> {
        if let ClipContent::FrozenFrame(frozen_frame) = &self.content {
            let held = frozen_frame.source_time;
            return (source_start <= held && held < source_end)
                .then(|| (self.timeline_start, self.timeline_end()));
        }
        let ClipContent::Media(segment) = &self.content else {
            return None;
        };
        let first = source_start.max(segment.source_start);
        let end = source_end.min(segment.source_end);
        if first >= end {
            return None;
        }
        let (start_in_clip, end_in_clip) = segment.times_in_clip_showing(first, end);
        let duration = i128::from(self.timeline_duration().ticks());
        let to_timeline = |time_in_clip: i128| {
            self.timeline_start + span_of_signed_ticks(time_in_clip.clamp(0, duration))
        };
        Some((to_timeline(start_in_clip), to_timeline(end_in_clip)))
    }

    /// The beats the clip plays (its beat markers inside its range), each with
    /// the timeline moment it sounds, in timeline order: played backwards, its
    /// last beats come first; along a speed curve, they follow the curve
    /// (decision record 0112).
    pub fn beats_on_timeline(&self) -> Vec<(Timestamp, &BeatMarker)> {
        let (Some(markers), ClipContent::Media(segment)) = (&self.beat_markers, &self.content)
        else {
            return Vec::new();
        };
        let mut beats: Vec<(Timestamp, &BeatMarker)> = markers
            .beats_between(segment.source_start, segment.source_end)
            .filter_map(|beat| {
                let next_tick = beat.source_time + TimeSpan::from_ticks(1);
                let (shown_at, _) =
                    self.timeline_range_showing_source(beat.source_time, next_tick)?;
                Some((shown_at, beat))
            })
            .collect();
        beats.sort_by_key(|(shown_at, _)| *shown_at);
        beats
    }

    /// The tempo of the clip's beats as it plays them, in beats per minute:
    /// the file's tempo times the clip's speed. `None` when the sound has no
    /// steady tempo, and along a speed curve, whose tempo changes.
    pub fn beat_tempo_as_played(&self) -> Option<f64> {
        let tempo = self.beat_markers.as_ref()?.tempo_in_beats_per_minute?;
        let ClipContent::Media(segment) = &self.content else {
            return None;
        };
        segment
            .has_constant_speed()
            .then(|| f64::from(tempo) * segment.speed.as_multiplier())
    }

    /// The moment of the source file that would play at `timeline_time` if the
    /// clip went on past its edges: inside the clip, the same as
    /// [`Clip::source_time_at`]; before its start, what would have played
    /// before (earlier in the file, or later when it plays backwards), never
    /// before the file's beginning; after its end, what would play next. Used
    /// to show a clip under a transition of the clip touching it. Keeping the
    /// time inside the file's length is left to the caller, which knows it. A
    /// freeze frame holds its moment there too. `None` for text clips.
    pub fn source_time_continued_at(&self, timeline_time: Timestamp) -> Option<Timestamp> {
        if let ClipContent::FrozenFrame(frozen_frame) = &self.content {
            return Some(frozen_frame.source_time);
        }
        let ClipContent::Media(segment) = &self.content else {
            return None;
        };
        let time_in_clip =
            i128::from(timeline_time.ticks()) - i128::from(self.timeline_start.ticks());
        Some(segment.source_time_continued_at(time_in_clip))
    }

    /// The animated value of `property`.
    pub fn animated_property(&self, property: AnimatableProperty) -> &AnimatedValue {
        match property {
            AnimatableProperty::Volume => &self.volume_multiplier,
            AnimatableProperty::Opacity => &self.opacity,
            AnimatableProperty::PositionX => &self.transform.position_x_in_pixels,
            AnimatableProperty::PositionY => &self.transform.position_y_in_pixels,
            AnimatableProperty::Scale => &self.transform.scale_factor,
            AnimatableProperty::Rotation => &self.transform.rotation_in_degrees,
        }
    }

    /// The animated value of `property`, for modification by commands.
    pub(crate) fn animated_property_mut(
        &mut self,
        property: AnimatableProperty,
    ) -> &mut AnimatedValue {
        match property {
            AnimatableProperty::Volume => &mut self.volume_multiplier,
            AnimatableProperty::Opacity => &mut self.opacity,
            AnimatableProperty::PositionX => &mut self.transform.position_x_in_pixels,
            AnimatableProperty::PositionY => &mut self.transform.position_y_in_pixels,
            AnimatableProperty::Scale => &mut self.transform.scale_factor,
            AnimatableProperty::Rotation => &mut self.transform.rotation_in_degrees,
        }
    }

    /// Applies `change` to every animatable property.
    fn transform_every_animated_property(
        &mut self,
        change: impl Fn(&AnimatedValue) -> AnimatedValue,
    ) {
        for property in AnimatableProperty::ALL {
            let changed_value = change(self.animated_property(property));
            *self.animated_property_mut(property) = changed_value;
        }
    }

    /// Fails unless `timeline_time` is strictly inside the clip (not on its edges).
    fn ensure_strictly_inside(&self, timeline_time: Timestamp) -> Result<TimeSpan, EditError> {
        let offset_from_start = timeline_time
            .span_since(self.timeline_start)
            .filter(|offset| !offset.is_zero() && timeline_time < self.timeline_end());
        offset_from_start.ok_or(EditError::TimeOutsideClip {
            clip_id: self.id,
            requested_time: timeline_time,
            clip_start: self.timeline_start,
            clip_end: self.timeline_end(),
        })
    }

    /// Cuts the clip in two at `split_time` on the timeline.
    ///
    /// The first part keeps this clip's identifier; the second part and copies of
    /// the effects get new identifiers from `id_allocator`. Both parts keep the
    /// same properties, effects and animation, so the result looks and sounds
    /// exactly like the original.
    ///
    /// # Errors
    ///
    /// Fails when `split_time` is not strictly inside the clip.
    pub fn split_at(
        &self,
        split_time: Timestamp,
        id_allocator: &mut IdAllocator,
    ) -> Result<(Clip, Clip), EditError> {
        let offset_from_start = self.ensure_strictly_inside(split_time)?;

        let (first_content, second_content) = self.split_content_at(offset_from_start);

        // The entry and the fade-in stay at the start of the first part, the
        // exit, the fade-out and the pictures lent past the end at the end of
        // the second part.
        let mut first_part = self.clone();
        first_part.content = first_content;
        first_part.exit_transition = None;
        first_part.lent_to_transition = TimeSpan::ZERO;
        first_part.sound_fades.fade_out = TimeSpan::ZERO;

        let mut second_part = self.clone();
        second_part.content = second_content;
        second_part.entry_transition = None;
        second_part.sound_fades.fade_in = TimeSpan::ZERO;
        second_part.id = ClipId::from_raw(id_allocator.allocate_raw_id());
        second_part.timeline_start = split_time;
        for effect in &mut second_part.effects {
            effect.id = EffectId::from_raw(id_allocator.allocate_raw_id());
        }

        for property in AnimatableProperty::ALL {
            let (first_animation, second_animation) =
                self.animated_property(property).split_at(offset_from_start);
            *first_part.animated_property_mut(property) = first_animation;
            *second_part.animated_property_mut(property) = second_animation;
        }
        Ok((first_part, second_part))
    }

    /// The content before and after `offset_from_start` (a timeline offset).
    fn split_content_at(&self, offset_from_start: TimeSpan) -> (ClipContent, ClipContent) {
        match &self.content {
            ClipContent::Media(segment) => {
                let (first_segment, second_segment) =
                    segment.split_at_time_in_clip(offset_from_start);
                (
                    ClipContent::Media(first_segment),
                    ClipContent::Media(second_segment),
                )
            }
            ClipContent::Text(text) => {
                let first_text = TextContent {
                    duration: offset_from_start,
                    exit_animation: None,
                    ..text.clone()
                };
                let second_text = TextContent {
                    duration: text
                        .duration
                        .checked_sub(offset_from_start)
                        .unwrap_or(TimeSpan::ZERO),
                    entry_animation: None,
                    ..text.clone()
                };
                (
                    ClipContent::Text(first_text),
                    ClipContent::Text(second_text),
                )
            }
            ClipContent::Subtitle(cue) => {
                // Each part keeps the words said during it, as far as the
                // letters tell: the cut falls between words.
                let (first_words, second_words) = split_cue_text_at_fraction(
                    &cue.text,
                    offset_from_start.fraction_of(cue.duration),
                );
                let second_duration = cue
                    .duration
                    .checked_sub(offset_from_start)
                    .unwrap_or(TimeSpan::ZERO);
                (
                    ClipContent::Subtitle(SubtitleCue::new(first_words, offset_from_start)),
                    ClipContent::Subtitle(SubtitleCue::new(second_words, second_duration)),
                )
            }
            ClipContent::FrozenFrame(frozen_frame) => {
                let second_duration = frozen_frame
                    .duration
                    .checked_sub(offset_from_start)
                    .unwrap_or(TimeSpan::ZERO);
                (
                    ClipContent::FrozenFrame(FrozenFrame {
                        duration: offset_from_start,
                        ..frozen_frame.clone()
                    }),
                    ClipContent::FrozenFrame(FrozenFrame {
                        duration: second_duration,
                        ..frozen_frame.clone()
                    }),
                )
            }
        }
    }

    /// A copy of the clip whose start is moved to `new_start` on the timeline,
    /// keeping its end in place. The content and the animation stay aligned
    /// with the timeline: trimming hides the beginning, extending reveals more of
    /// the source file.
    ///
    /// # Errors
    ///
    /// Fails when `new_start` is at or after the clip's end, or when extending a
    /// media clip would start before the beginning of its source file (played
    /// forwards).
    pub fn with_start_moved_to(&self, new_start: Timestamp) -> Result<Clip, EditError> {
        let clip_end = self.timeline_end();
        if new_start >= clip_end {
            return Err(EditError::TrimWouldEmptyClip {
                clip_id: self.id,
                requested_time: new_start,
            });
        }
        let mut trimmed_clip = self.clone();
        trimmed_clip.timeline_start = new_start;

        if let Some(removed_span) = new_start.span_since(self.timeline_start) {
            self.shorten_start_of(&mut trimmed_clip, removed_span);
        } else if let Some(added_span) = self.timeline_start.span_since(new_start) {
            self.lengthen_start_of(&mut trimmed_clip, added_span)?;
        }
        Ok(trimmed_clip)
    }

    /// Removes `removed_span` from the beginning of `trimmed_clip`.
    fn shorten_start_of(&self, trimmed_clip: &mut Clip, removed_span: TimeSpan) {
        match &mut trimmed_clip.content {
            ClipContent::Media(segment) => *segment = segment.without_start(removed_span),
            ClipContent::Text(text) => {
                text.duration = text
                    .duration
                    .checked_sub(removed_span)
                    .unwrap_or(TimeSpan::ZERO);
            }
            ClipContent::Subtitle(cue) => {
                cue.duration = cue
                    .duration
                    .checked_sub(removed_span)
                    .unwrap_or(TimeSpan::ZERO);
            }
            ClipContent::FrozenFrame(frozen_frame) => {
                frozen_frame.duration = frozen_frame
                    .duration
                    .checked_sub(removed_span)
                    .unwrap_or(TimeSpan::ZERO);
            }
        }
        trimmed_clip.transform_every_animated_property(|animation| {
            animation.after_removing_start(removed_span)
        });
    }

    /// Adds `added_span` before the beginning of `trimmed_clip`.
    fn lengthen_start_of(
        &self,
        trimmed_clip: &mut Clip,
        added_span: TimeSpan,
    ) -> Result<(), EditError> {
        match &mut trimmed_clip.content {
            ClipContent::Media(segment) => {
                *segment = segment
                    .with_start_extended(added_span)
                    .ok_or(EditError::ExtendsBeforeSourceStart { clip_id: self.id })?;
            }
            ClipContent::Text(text) => text.duration = text.duration + added_span,
            ClipContent::Subtitle(cue) => cue.duration = cue.duration + added_span,
            ClipContent::FrozenFrame(frozen_frame) => {
                frozen_frame.duration = frozen_frame.duration + added_span;
            }
        }
        trimmed_clip.transform_every_animated_property(|animation| {
            animation.after_extending_start(added_span)
        });
        Ok(())
    }

    /// A copy of the clip whose end is moved to `new_end` on the timeline,
    /// keeping its start in place.
    ///
    /// Extending past the end of the source file is caught later by the
    /// project validation, which knows the file's duration. The pictures the
    /// clip lent to a transition are taken back first.
    ///
    /// # Errors
    ///
    /// Fails when `new_end` is at or before the clip's start, or when a clip
    /// played backwards would reach before the beginning of its file.
    pub fn with_end_moved_to(&self, new_end: Timestamp) -> Result<Clip, EditError> {
        let new_duration = new_end
            .span_since(self.timeline_start)
            .filter(|duration| !duration.is_zero())
            .ok_or(EditError::TrimWouldEmptyClip {
                clip_id: self.id,
                requested_time: new_end,
            })?;
        let mut trimmed_clip = self.clone();
        trimmed_clip.content = self
            .content
            .with_timeline_duration(new_duration)
            .ok_or(EditError::ExtendsBeforeSourceStart { clip_id: self.id })?;
        if let Some(added) = new_end.span_since(self.timeline_end()) {
            trimmed_clip.lent_to_transition = self
                .lent_to_transition
                .checked_sub(added)
                .unwrap_or(TimeSpan::ZERO);
        }
        Ok(trimmed_clip)
    }

    /// An exact copy of the clip placed at `timeline_start`: same content,
    /// settings, keyframes, effects and transitions, with a new identifier for
    /// the copy and for each of its effects, from `id_allocator`. The copy has
    /// lent nothing: another clip follows it.
    pub fn copy_with_new_identifiers(
        &self,
        timeline_start: Timestamp,
        id_allocator: &mut IdAllocator,
    ) -> Clip {
        let mut copy = self.clone();
        copy.id = ClipId::from_raw(id_allocator.allocate_raw_id());
        copy.timeline_start = timeline_start;
        copy.lent_to_transition = TimeSpan::ZERO;
        for effect in &mut copy.effects {
            effect.id = EffectId::from_raw(id_allocator.allocate_raw_id());
        }
        copy
    }

    /// A freeze frame of this video clip: the picture it shows at
    /// `timeline_time`, held for `duration` from that moment, as a new clip (with
    /// new identifiers from `id_allocator`, for it and its effects).
    ///
    /// The still keeps the clip's look at that moment: its crop, flips and
    /// effects (a tracked blur hides the region it has then, a stabilisation
    /// corrects that frame), and its animated values as they are then, held
    /// still. It has no transition: the caller places it.
    ///
    /// # Errors
    ///
    /// Fails when the clip is not a video clip (a freeze frame is already
    /// still), or `timeline_time` is not inside it.
    pub fn frozen_at(
        &self,
        timeline_time: Timestamp,
        duration: TimeSpan,
        id_allocator: &mut IdAllocator,
    ) -> Result<Clip, EditError> {
        let ClipContent::Media(segment) = &self.content else {
            return Err(EditError::NotAVideoClip { clip_id: self.id });
        };
        let source_time = self
            .source_time_at(timeline_time)
            .ok_or(EditError::TimeOutsideClip {
                clip_id: self.id,
                requested_time: timeline_time,
                clip_start: self.timeline_start,
                clip_end: self.timeline_end(),
            })?;
        let time_in_clip = timeline_time
            .span_since(self.timeline_start)
            .unwrap_or(TimeSpan::ZERO);
        let mut still = self.copy_with_new_identifiers(timeline_time, id_allocator);
        still.content = ClipContent::FrozenFrame(FrozenFrame {
            media_asset_id: segment.media_asset_id,
            source_time,
            duration,
        });
        still.entry_transition = None;
        still.exit_transition = None;
        // A still plays no sound, so it has nothing to fade, no sound effects
        // and no beats.
        still.sound_fades = SoundFades::NONE;
        still
            .effects
            .retain(|effect| !effect.kind.is_sound_effect());
        still.beat_markers = None;
        for property in AnimatableProperty::ALL {
            let value_then = self.animated_property(property).value_at(time_in_clip);
            *still.animated_property_mut(property) = AnimatedValue::constant(value_then);
        }
        for effect in &mut still.effects {
            if let EffectKind::TrackedBlur(blur) = &mut effect.kind {
                *blur = blur.reduced_to_moment(source_time);
            }
        }
        Ok(still)
    }

    /// The parts of the clip left once `removed_parts` (timeline times) are cut
    /// out, placed end to end from the clip's start.
    ///
    /// The parts may come in any order and overlap. The first part kept keeps
    /// the clip's identifier, its entry transition and its fade-in, the last one
    /// its exit transition and its fade-out; the others get new identifiers (and new effect identifiers)
    /// from `id_allocator`. Keyframes stay on the moments of the content they
    /// were on.
    ///
    /// # Errors
    ///
    /// Fails when no part is given, a part is not inside the clip, or nothing
    /// would be left.
    pub fn without_parts(
        &self,
        removed_parts: &[TimeRange],
        id_allocator: &mut IdAllocator,
    ) -> Result<Vec<Clip>, EditError> {
        let kept_ranges = self.ranges_kept_without(removed_parts)?;
        let mut pieces = Vec::with_capacity(kept_ranges.len());
        let mut remaining = self.clone();
        for (index, kept_range) in kept_ranges.iter().enumerate() {
            if kept_range.start() > remaining.timeline_start {
                remaining = remaining.with_start_moved_to(kept_range.start())?;
            }
            let is_last = index + 1 == kept_ranges.len();
            if is_last {
                if kept_range.end() < remaining.timeline_end() {
                    remaining = remaining.with_end_moved_to(kept_range.end())?;
                    // What was lent followed a part removed from the edit.
                    remaining.lent_to_transition = TimeSpan::ZERO;
                }
                pieces.push(remaining);
                break;
            }
            let (piece, rest) = remaining.split_at(kept_range.end(), id_allocator)?;
            pieces.push(piece);
            remaining = rest;
        }
        let mut next_start = self.timeline_start;
        for piece in &mut pieces {
            piece.timeline_start = next_start;
            next_start = next_start + piece.timeline_duration();
        }
        Ok(pieces)
    }

    /// The parts of the clip (timeline times) between `removed_parts`, in order.
    fn ranges_kept_without(
        &self,
        removed_parts: &[TimeRange],
    ) -> Result<Vec<TimeRange>, EditError> {
        if removed_parts.is_empty() {
            return Err(EditError::NoPartToRemove { clip_id: self.id });
        }
        let (clip_start, clip_end) = (self.timeline_start, self.timeline_end());
        if let Some(outside_part) = removed_parts
            .iter()
            .find(|part| part.start() < clip_start || part.end() > clip_end)
        {
            return Err(EditError::PartOutsideClip {
                clip_id: self.id,
                part: *outside_part,
                clip_start,
                clip_end,
            });
        }
        let mut sorted_parts = removed_parts.to_vec();
        sorted_parts.sort_by_key(|part| part.start());
        let mut kept_ranges = Vec::new();
        let mut cursor = clip_start;
        for part in sorted_parts {
            kept_ranges.extend(TimeRange::new(cursor, part.start()));
            cursor = cursor.max(part.end());
        }
        kept_ranges.extend(TimeRange::new(cursor, clip_end));
        if kept_ranges.is_empty() {
            return Err(EditError::RemovalWouldEmptyClip { clip_id: self.id });
        }
        Ok(kept_ranges)
    }
}

#[cfg(test)]
pub(crate) mod test_samples {
    //! Ready-made clips for the tests of every module.

    use super::*;

    /// A clip showing seconds `source_start_seconds` to `source_end_seconds` of
    /// asset `media_asset_id`, placed at `timeline_start_seconds`.
    pub(crate) fn media_clip(
        clip_id: u64,
        media_asset_id: MediaAssetId,
        source_start_seconds: u64,
        source_end_seconds: u64,
        timeline_start_seconds: u64,
    ) -> Clip {
        Clip::new(
            ClipId::from_raw(clip_id),
            ClipContent::Media(MediaSegment::new(
                media_asset_id,
                Timestamp::from_whole_seconds(source_start_seconds),
                Timestamp::from_whole_seconds(source_end_seconds),
            )),
            Timestamp::from_whole_seconds(timeline_start_seconds),
        )
    }

    /// A text clip lasting `duration_seconds`, placed at `timeline_start_seconds`.
    pub(crate) fn text_clip(
        clip_id: u64,
        duration_seconds: u64,
        timeline_start_seconds: u64,
    ) -> Clip {
        Clip::new(
            ClipId::from_raw(clip_id),
            ClipContent::Text(TextContent::new(
                "Hello",
                TimeSpan::from_whole_seconds(duration_seconds),
                TextStyle::default(),
            )),
            Timestamp::from_whole_seconds(timeline_start_seconds),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::test_samples::{media_clip, text_clip};
    use super::*;
    use crate::animation::{Interpolation, Keyframe};

    fn seconds(value: u64) -> Timestamp {
        Timestamp::from_whole_seconds(value)
    }

    fn segment_of(clip: &Clip) -> &MediaSegment {
        match &clip.content {
            ClipContent::Media(segment) => segment,
            ClipContent::Text(_) | ClipContent::Subtitle(_) | ClipContent::FrozenFrame(_) => {
                panic!("expected a media clip")
            }
        }
    }

    #[test]
    fn speed_is_stored_in_lowest_terms() {
        assert_eq!(
            PlaybackSpeed::from_fraction(4, 2).unwrap(),
            PlaybackSpeed::from_fraction(2, 1).unwrap()
        );
        assert_eq!(
            PlaybackSpeed::from_multiplier(1.5).unwrap(),
            PlaybackSpeed::from_fraction(3, 2).unwrap()
        );
    }

    #[test]
    fn speed_out_of_range_is_rejected() {
        for multiplier in [0.0, 0.05, 16.5, f64::NAN, -1.0] {
            assert!(
                PlaybackSpeed::from_multiplier(multiplier).is_err(),
                "{multiplier}"
            );
        }
        assert!(PlaybackSpeed::from_fraction(1, 0).is_err());
    }

    #[test]
    fn speed_changes_the_timeline_duration() {
        let mut clip = media_clip(1, MediaAssetId::from_raw(9), 0, 10, 0);
        assert_eq!(clip.timeline_duration(), TimeSpan::from_whole_seconds(10));

        if let ClipContent::Media(segment) = &mut clip.content {
            segment.speed = PlaybackSpeed::from_fraction(2, 1).unwrap();
        }
        assert_eq!(clip.timeline_duration(), TimeSpan::from_whole_seconds(5));
        assert_eq!(clip.source_time_at(seconds(2)), Some(seconds(4)));
        assert_eq!(
            clip.timeline_range_showing_source(seconds(4), seconds(6)),
            Some((seconds(2), seconds(3)))
        );
        assert_eq!(
            clip.timeline_range_showing_source(seconds(10), seconds(11)),
            None
        );
    }

    /// A clip of seconds 2 to 8 of its file, from second 10 of the timeline,
    /// with a beat on every whole second of the file from 0 to 9 and a steady
    /// 60 beats per minute.
    fn clip_with_a_beat_every_second() -> Clip {
        let mut clip = media_clip(1, MediaAssetId::from_raw(9), 2, 8, 10);
        clip.beat_markers = Some(BeatMarkers {
            analysed_source_start: seconds(0),
            analysed_source_end: seconds(10),
            tempo_in_beats_per_minute: Some(60.0),
            beats: (0..10)
                .map(|second| BeatMarker {
                    source_time: seconds(second),
                    strength_fraction: 1.0,
                })
                .collect(),
        });
        clip
    }

    fn beat_times_of(clip: &Clip) -> Vec<(Timestamp, Timestamp)> {
        clip.beats_on_timeline()
            .into_iter()
            .map(|(shown_at, beat)| (shown_at, beat.source_time))
            .collect()
    }

    #[test]
    fn beats_follow_the_speed_and_stay_inside_the_clip() {
        let mut clip = clip_with_a_beat_every_second();
        if let ClipContent::Media(segment) = &mut clip.content {
            segment.speed = PlaybackSpeed::from_fraction(2, 1).unwrap();
        }
        let half_second = TimeSpan::from_ticks(crate::time::TICKS_PER_SECOND / 2);
        let expected: Vec<(Timestamp, Timestamp)> = (2..8)
            .map(|second| {
                let offset = TimeSpan::from_whole_seconds(second - 2);
                (
                    seconds(10) + TimeSpan::from_ticks(offset.ticks() / 2),
                    seconds(second),
                )
            })
            .collect();
        assert_eq!(beat_times_of(&clip), expected);
        assert_eq!(expected[1].0, seconds(10) + half_second);
        assert_eq!(clip.beat_tempo_as_played(), Some(120.0));
    }

    #[test]
    fn a_reversed_clip_plays_its_last_beats_first() {
        let mut clip = clip_with_a_beat_every_second();
        if let ClipContent::Media(segment) = &mut clip.content {
            segment.direction = PlaybackDirection::Reversed;
        }
        let beats = beat_times_of(&clip);
        let sources: Vec<Timestamp> = beats.iter().map(|(_, source)| *source).collect();
        assert_eq!(sources, (2..8).rev().map(seconds).collect::<Vec<_>>());
        assert!(beats.windows(2).all(|pair| pair[0].0 < pair[1].0));
        // Second 7 of the file plays from just before second 11 of the
        // timeline: the tick that shows it is the last one of [10 s, 11 s).
        let one_tick = TimeSpan::from_ticks(1);
        assert_eq!(beats[0].0, seconds(11).checked_sub(one_tick).unwrap());
        assert_eq!(clip.beat_tempo_as_played(), Some(60.0));
    }

    #[test]
    fn beats_follow_a_speed_curve_without_a_tempo() {
        let mut clip = clip_with_a_beat_every_second();
        if let ClipContent::Media(segment) = &mut clip.content {
            let shape = crate::speed_ramp::SpeedRampPreset::Montage.shape();
            let curve =
                crate::speed_ramp::speed_curve_fitting(&shape, segment.source_span()).unwrap();
            segment.speed_ramp = Some(SpeedRamp::playing_source_span(curve, segment.source_span()));
        }
        let beats = beat_times_of(&clip);
        assert_eq!(beats.len(), 6);
        assert!(beats.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let ClipContent::Media(segment) = &clip.content else {
            unreachable!("a media clip")
        };
        for (shown_at, source_time) in beats {
            let time_in_clip =
                i128::from(shown_at.span_since(clip.timeline_start).unwrap().ticks());
            let played = segment.source_time_continued_at(time_in_clip);
            assert!(
                source_time
                    .span_since(played)
                    .is_some_and(|late| late <= TimeSpan::from_ticks(2)),
                "a beat at {source_time} shown at {shown_at} plays {played}"
            );
        }
        let gaps: Vec<u64> = beat_times_of(&clip)
            .windows(2)
            .map(|pair| pair[1].0.span_since(pair[0].0).unwrap().ticks())
            .collect();
        assert!(gaps.iter().min() < gaps.iter().max(), "{gaps:?}");
        assert_eq!(clip.beat_tempo_as_played(), None);
    }

    #[test]
    fn the_source_continues_past_the_clip_edges() {
        let mut clip = media_clip(1, MediaAssetId::from_raw(9), 2, 8, 10);
        if let ClipContent::Media(segment) = &mut clip.content {
            segment.speed = PlaybackSpeed::from_fraction(2, 1).unwrap();
        }
        // Source 2–8 s at 2× lasts 3 s on the timeline, from 10 s to 13 s.
        assert_eq!(clip.source_time_continued_at(seconds(11)), Some(seconds(4)));
        assert_eq!(
            clip.source_time_continued_at(seconds(14)),
            Some(seconds(10))
        );
        assert_eq!(clip.source_time_continued_at(seconds(9)), Some(seconds(0)));
        assert_eq!(
            clip.source_time_continued_at(seconds(5)),
            Some(Timestamp::ZERO)
        );
        assert_eq!(
            text_clip(2, 4, 0).source_time_continued_at(seconds(1)),
            None
        );
    }

    fn reversed(mut clip: Clip) -> Clip {
        if let ClipContent::Media(segment) = &mut clip.content {
            segment.direction = PlaybackDirection::Reversed;
        }
        clip
    }

    fn one_tick_before(value: Timestamp) -> Timestamp {
        Timestamp::from_ticks(value.ticks() - 1)
    }

    #[test]
    fn a_reversed_clip_goes_on_backwards_past_its_edges() {
        // Source 2–8 s at 2×, reversed: 3 s on the timeline, from 10 s to 13 s.
        let mut clip = reversed(media_clip(1, MediaAssetId::from_raw(9), 2, 8, 10));
        if let ClipContent::Media(segment) = &mut clip.content {
            segment.speed = PlaybackSpeed::from_fraction(2, 1).unwrap();
        }
        assert_eq!(clip.timeline_end(), seconds(13));
        assert_eq!(
            clip.source_time_at(seconds(10)),
            Some(one_tick_before(seconds(8)))
        );
        assert_eq!(
            clip.source_time_at(seconds(11)),
            Some(one_tick_before(seconds(6)))
        );
        // Before its start it would have shown later moments, after its end earlier ones.
        assert_eq!(
            clip.source_time_continued_at(seconds(9)),
            Some(one_tick_before(seconds(10)))
        );
        assert_eq!(
            clip.source_time_continued_at(seconds(13)),
            Some(one_tick_before(seconds(2)))
        );
        assert_eq!(
            clip.source_time_continued_at(seconds(20)),
            Some(Timestamp::ZERO)
        );
        // Seconds 4–6 of the file play from 11 s to 12 s.
        assert_eq!(
            clip.timeline_range_showing_source(seconds(4), seconds(6)),
            Some((seconds(11), seconds(12)))
        );
        // Going on past its end, it plays the file's first 2 s, in 1 s.
        let ClipContent::Media(segment) = &clip.content else {
            unreachable!()
        };
        assert_eq!(
            segment.timeline_span_left_after_end(TimeSpan::from_whole_seconds(10)),
            TimeSpan::from_whole_seconds(1)
        );
    }

    #[test]
    fn splitting_a_reversed_clip_keeps_every_moment() {
        let mut id_allocator = IdAllocator::default();
        let clip = reversed(media_clip(
            id_allocator.allocate_raw_id(),
            MediaAssetId::from_raw(9),
            2,
            8,
            10,
        ));
        let (first_part, second_part) = clip.split_at(seconds(12), &mut id_allocator).unwrap();
        // The first part plays the end of the range, the second its start.
        assert_eq!(
            (
                segment_of(&first_part).source_start,
                segment_of(&first_part).source_end
            ),
            (seconds(6), seconds(8))
        );
        assert_eq!(
            (
                segment_of(&second_part).source_start,
                segment_of(&second_part).source_end
            ),
            (seconds(2), seconds(6))
        );
        for moment in [10, 11, 12, 13, 15] {
            let part = if moment < 12 {
                &first_part
            } else {
                &second_part
            };
            assert_eq!(
                part.source_time_at(seconds(moment)),
                clip.source_time_at(seconds(moment))
            );
        }
    }

    #[test]
    fn trimming_a_reversed_clip_moves_the_other_end_of_its_range() {
        let clip = reversed(media_clip(1, MediaAssetId::from_raw(9), 2, 8, 10));
        let trimmed_start = clip.with_start_moved_to(seconds(11)).unwrap();
        assert_eq!(segment_of(&trimmed_start).source_end, seconds(7));
        assert_eq!(segment_of(&trimmed_start).source_start, seconds(2));
        let extended_start = clip.with_start_moved_to(seconds(9)).unwrap();
        assert_eq!(segment_of(&extended_start).source_end, seconds(9));
        let trimmed_end = clip.with_end_moved_to(seconds(14)).unwrap();
        assert_eq!(
            (
                segment_of(&trimmed_end).source_start,
                segment_of(&trimmed_end).source_end
            ),
            (seconds(4), seconds(8))
        );
        // Played backwards, the end cannot reach before the file's beginning.
        assert!(matches!(
            clip.with_end_moved_to(seconds(19)),
            Err(EditError::ExtendsBeforeSourceStart { .. })
        ));
    }

    #[test]
    fn a_text_loops_between_its_entry_and_its_exit() {
        use crate::text_animation::{TextAnimationStyle, TextLoopStyle};
        let second = TimeSpan::from_whole_seconds(1);
        let fade = TextAnimation {
            style: TextAnimationStyle::Fade,
            duration: second,
        };
        let still = TextContent::new(
            "Hello",
            TimeSpan::from_whole_seconds(8),
            TextStyle::default(),
        );
        assert_eq!(still.animation_at(second), TextAnimationMoment::Still);
        let text = TextContent {
            entry_animation: Some(fade),
            exit_animation: Some(fade),
            loop_animation: Some(TextLoopAnimation {
                style: TextLoopStyle::Float,
                period: TimeSpan::from_whole_seconds(2),
            }),
            ..still.clone()
        };
        let moment = |milliseconds| text.animation_at(TimeSpan::from_milliseconds(milliseconds));
        assert!(matches!(moment(500), TextAnimationMoment::Edge { .. }));
        assert!(matches!(moment(7_500), TextAnimationMoment::Edge { .. }));
        // It starts at rest where the entry ends, and rests again at the exit.
        let turns_and_strength = |milliseconds| match moment(milliseconds) {
            TextAnimationMoment::Loop {
                turns, strength, ..
            } => (turns, strength),
            other => panic!("expected the loop, found {other:?}"),
        };
        assert_eq!(turns_and_strength(1_000), (0.0, 0.0));
        assert_eq!(turns_and_strength(1_200).1, 0.5);
        assert_eq!(turns_and_strength(4_000), (1.5, 1.0));
        assert_eq!(turns_and_strength(6_800).1, 0.5);

        // Alone, it plays in full from the first moment to the last.
        let alone = TextContent {
            entry_animation: None,
            exit_animation: None,
            ..text.clone()
        };
        for milliseconds in [0, 100, 7_999] {
            assert!(matches!(
                alone.animation_at(TimeSpan::from_milliseconds(milliseconds)),
                TextAnimationMoment::Loop { strength: 1.0, .. }
            ));
        }
    }

    #[test]
    fn splitting_keeps_the_entry_on_the_first_part_and_the_exit_on_the_second() {
        use crate::transition::{Transition, TransitionStyle};
        let mut id_allocator = IdAllocator::default();
        let mut clip = media_clip(
            id_allocator.allocate_raw_id(),
            MediaAssetId::from_raw(9),
            0,
            8,
            0,
        );
        let fade = Transition {
            style: TransitionStyle::Fade,
            duration: TimeSpan::from_whole_seconds(1),
        };
        clip.entry_transition = Some(fade);
        clip.exit_transition = Some(fade);

        let (first_part, second_part) = clip.split_at(seconds(4), &mut id_allocator).unwrap();
        assert_eq!(
            (first_part.entry_transition, first_part.exit_transition),
            (Some(fade), None)
        );
        assert_eq!(
            (second_part.entry_transition, second_part.exit_transition),
            (None, Some(fade))
        );
    }

    #[test]
    fn splitting_a_media_clip_keeps_the_total_duration_and_content() {
        let mut id_allocator = IdAllocator::default();
        let clip = media_clip(
            id_allocator.allocate_raw_id(),
            MediaAssetId::from_raw(9),
            2,
            8,
            10,
        );

        let (first_part, second_part) = clip.split_at(seconds(12), &mut id_allocator).unwrap();

        assert_eq!(first_part.id, clip.id);
        assert_ne!(second_part.id, clip.id);
        assert_eq!(first_part.timeline_end(), second_part.timeline_start);
        assert_eq!(
            first_part.timeline_duration() + second_part.timeline_duration(),
            clip.timeline_duration()
        );
        assert_eq!(segment_of(&first_part).source_end, seconds(4));
        assert_eq!(segment_of(&second_part).source_start, seconds(4));
        assert_eq!(
            second_part.source_time_at(seconds(13)),
            clip.source_time_at(seconds(13))
        );
    }

    #[test]
    fn splitting_at_an_edge_or_outside_fails() {
        let mut id_allocator = IdAllocator::default();
        let clip = text_clip(1, 4, 10);
        for split_second in [5, 10, 14, 20] {
            assert!(
                matches!(
                    clip.split_at(seconds(split_second), &mut id_allocator),
                    Err(EditError::TimeOutsideClip { .. })
                ),
                "{split_second}"
            );
        }
    }

    #[test]
    fn splitting_preserves_animation_and_gives_effects_new_ids() {
        let mut id_allocator = IdAllocator::default();
        let mut clip = text_clip(1, 4, 0);
        clip.opacity.set_keyframe(Keyframe {
            time_offset: TimeSpan::ZERO,
            value: 0.0,
            interpolation_to_next: Interpolation::Linear,
        });
        clip.opacity.set_keyframe(Keyframe {
            time_offset: TimeSpan::from_whole_seconds(4),
            value: 1.0,
            interpolation_to_next: Interpolation::Linear,
        });
        clip.effects.push(Effect {
            id: EffectId::from_raw(50),
            is_enabled: true,
            kind: crate::effect::EffectKind::ColorAdjustment(
                crate::effect::ColorAdjustment::NEUTRAL,
            ),
        });

        let (first_part, second_part) = clip.split_at(seconds(1), &mut id_allocator).unwrap();

        assert_eq!(
            first_part.opacity.value_at(TimeSpan::from_whole_seconds(1)),
            0.25
        );
        assert_eq!(second_part.opacity.value_at(TimeSpan::ZERO), 0.25);
        assert_eq!(
            second_part
                .opacity
                .value_at(TimeSpan::from_whole_seconds(3)),
            1.0
        );
        assert_eq!(first_part.effects[0].id, EffectId::from_raw(50));
        assert_ne!(second_part.effects[0].id, EffectId::from_raw(50));
    }

    #[test]
    fn splitting_a_stabilized_clip_shares_its_camera_path() {
        use crate::effect::EffectKind;
        use crate::effect::test_samples::stabilization_of_frames;

        let mut id_allocator = IdAllocator::default();
        let mut clip = media_clip(
            id_allocator.allocate_raw_id(),
            MediaAssetId::from_raw(9),
            0,
            8,
            0,
        );
        let stabilization = stabilization_of_frames(0, 270);
        clip.effects.push(Effect {
            id: EffectId::from_raw(id_allocator.allocate_raw_id()),
            is_enabled: true,
            kind: EffectKind::Stabilization(stabilization.clone()),
        });

        let (first_part, second_part) = clip.split_at(seconds(3), &mut id_allocator).unwrap();

        let path_of = |part: &Clip| match &part.effects[0].kind {
            EffectKind::Stabilization(stored) => std::sync::Arc::clone(&stored.camera_path),
            other => panic!("expected a stabilisation, got {other:?}"),
        };
        // Both parts keep the whole path, without copying it: the correction
        // only depends on source time, so the seam looks exactly as before.
        assert!(std::sync::Arc::ptr_eq(
            &path_of(&first_part),
            &stabilization.camera_path
        ));
        assert!(std::sync::Arc::ptr_eq(
            &path_of(&second_part),
            &stabilization.camera_path
        ));
        assert_eq!(first_part.effects[0].id, clip.effects[0].id);
        assert_ne!(second_part.effects[0].id, clip.effects[0].id);
    }

    #[test]
    fn trimming_the_start_hides_the_beginning_of_the_source() {
        let clip = media_clip(1, MediaAssetId::from_raw(9), 2, 8, 10);

        let trimmed = clip.with_start_moved_to(seconds(13)).unwrap();

        assert_eq!(trimmed.timeline_start, seconds(13));
        assert_eq!(trimmed.timeline_end(), clip.timeline_end());
        assert_eq!(segment_of(&trimmed).source_start, seconds(5));
    }

    #[test]
    fn extending_the_start_reveals_more_source_until_its_beginning() {
        let clip = media_clip(1, MediaAssetId::from_raw(9), 2, 8, 10);

        let extended = clip.with_start_moved_to(seconds(8)).unwrap();
        assert_eq!(segment_of(&extended).source_start, Timestamp::ZERO);

        assert!(matches!(
            clip.with_start_moved_to(seconds(7)),
            Err(EditError::ExtendsBeforeSourceStart { .. })
        ));
    }

    #[test]
    fn moving_the_end_changes_the_duration() {
        let clip = text_clip(1, 4, 10);
        assert_eq!(
            clip.with_end_moved_to(seconds(12))
                .unwrap()
                .timeline_duration(),
            TimeSpan::from_whole_seconds(2)
        );
        assert!(clip.with_end_moved_to(seconds(10)).is_err());
        assert!(clip.with_start_moved_to(seconds(14)).is_err());
    }

    fn range(start_second: u64, end_second: u64) -> TimeRange {
        TimeRange::new(seconds(start_second), seconds(end_second)).unwrap()
    }

    /// (timeline start, timeline end, source start, source end) of each piece, in seconds.
    fn piece_spans(pieces: &[Clip]) -> Vec<(f64, f64, f64, f64)> {
        pieces
            .iter()
            .map(|piece| {
                let segment = segment_of(piece);
                (
                    piece.timeline_start.as_seconds(),
                    piece.timeline_end().as_seconds(),
                    segment.source_start.as_seconds(),
                    segment.source_end.as_seconds(),
                )
            })
            .collect()
    }

    #[test]
    fn removing_parts_leaves_the_rest_end_to_end() {
        let mut id_allocator = IdAllocator::default();
        let clip = media_clip(
            id_allocator.allocate_raw_id(),
            MediaAssetId::from_raw(9),
            0,
            20,
            10,
        );

        let pieces = clip
            .without_parts(&[range(20, 22), range(13, 15)], &mut id_allocator)
            .unwrap();

        assert_eq!(
            piece_spans(&pieces),
            vec![
                (10.0, 13.0, 0.0, 3.0),
                (13.0, 18.0, 5.0, 10.0),
                (18.0, 26.0, 12.0, 20.0)
            ]
        );
        assert_eq!(pieces[0].id, clip.id);
        assert!(pieces[1..].iter().all(|piece| piece.id != clip.id));
        assert_ne!(pieces[1].id, pieces[2].id);
    }

    #[test]
    fn removing_parts_at_the_edges_keeps_the_transitions_and_keyframes_in_place() {
        use crate::transition::{Transition, TransitionStyle};
        let mut id_allocator = IdAllocator::default();
        let mut clip = media_clip(
            id_allocator.allocate_raw_id(),
            MediaAssetId::from_raw(9),
            0,
            20,
            10,
        );
        let fade = Transition {
            style: TransitionStyle::Fade,
            duration: TimeSpan::from_whole_seconds(1),
        };
        clip.entry_transition = Some(fade);
        clip.exit_transition = Some(fade);
        // Opacity rises from 0 at timeline 10 s to 1 at timeline 15 s, which is
        // 3 s into what is left once 10–12 s is removed.
        for (offset_in_seconds, value) in [(0, 0.0), (5, 1.0)] {
            clip.opacity.set_keyframe(Keyframe {
                time_offset: TimeSpan::from_whole_seconds(offset_in_seconds),
                value,
                interpolation_to_next: Interpolation::Linear,
            });
        }

        let pieces = clip
            .without_parts(
                &[range(10, 12), range(20, 21), range(28, 30)],
                &mut id_allocator,
            )
            .unwrap();

        assert_eq!(
            piece_spans(&pieces),
            vec![(10.0, 18.0, 2.0, 10.0), (18.0, 25.0, 11.0, 18.0)]
        );
        assert_eq!(
            (pieces[0].entry_transition, pieces[0].exit_transition),
            (Some(fade), None)
        );
        assert_eq!(
            (pieces[1].entry_transition, pieces[1].exit_transition),
            (None, Some(fade))
        );
        let opacity_at = |offset_in_seconds| {
            pieces[0]
                .opacity
                .value_at(TimeSpan::from_whole_seconds(offset_in_seconds))
        };
        assert!((opacity_at(0) - 0.4).abs() < 1e-6, "{}", opacity_at(0));
        assert!((opacity_at(3) - 1.0).abs() < 1e-6, "{}", opacity_at(3));
    }

    #[test]
    fn overlapping_parts_are_removed_once() {
        let mut id_allocator = IdAllocator::default();
        let clip = text_clip(id_allocator.allocate_raw_id(), 10, 0);

        let pieces = clip
            .without_parts(&[range(4, 7), range(2, 5)], &mut id_allocator)
            .unwrap();

        let spans: Vec<(f64, f64)> = pieces
            .iter()
            .map(|piece| {
                (
                    piece.timeline_start.as_seconds(),
                    piece.timeline_end().as_seconds(),
                )
            })
            .collect();
        assert_eq!(spans, vec![(0.0, 2.0), (2.0, 5.0)]);
    }

    #[test]
    fn parts_to_remove_must_be_given_inside_the_clip_and_leave_something() {
        let mut id_allocator = IdAllocator::default();
        let clip = text_clip(1, 10, 5);
        assert!(matches!(
            clip.without_parts(&[], &mut id_allocator),
            Err(EditError::NoPartToRemove { .. })
        ));
        assert!(matches!(
            clip.without_parts(&[range(4, 6)], &mut id_allocator),
            Err(EditError::PartOutsideClip { .. })
        ));
        assert!(matches!(
            clip.without_parts(&[range(14, 16)], &mut id_allocator),
            Err(EditError::PartOutsideClip { .. })
        ));
        assert!(matches!(
            clip.without_parts(&[range(5, 9), range(8, 15)], &mut id_allocator),
            Err(EditError::RemovalWouldEmptyClip { .. })
        ));
    }

    #[test]
    fn property_ranges_reject_out_of_range_and_non_finite_values() {
        assert!(AnimatableProperty::Opacity.accepts_value(0.5));
        assert!(!AnimatableProperty::Opacity.accepts_value(1.5));
        assert!(!AnimatableProperty::Scale.accepts_value(0.0));
        assert!(!AnimatableProperty::Rotation.accepts_value(f32::NAN));
    }

    /// Seconds 2–6 of a file, at 10 s, having lent half a second.
    fn lending_clip() -> Clip {
        let mut clip = media_clip(1, MediaAssetId::from_raw(9), 2, 6, 10);
        clip.lent_to_transition = TimeSpan::from_milliseconds(500);
        clip
    }

    #[test]
    fn moving_the_end_later_takes_lent_pictures_back_first() {
        let clip = lending_clip();
        let later_by = |milliseconds| {
            clip.with_end_moved_to(clip.timeline_end() + TimeSpan::from_milliseconds(milliseconds))
                .unwrap()
                .lent_to_transition
        };
        assert_eq!(later_by(200), TimeSpan::from_milliseconds(300));
        assert_eq!(later_by(500), TimeSpan::ZERO);
        assert_eq!(later_by(900), TimeSpan::ZERO);
        // Trimmed shorter by hand, it can still have them back.
        let shorter = clip.with_end_moved_to(seconds(12)).unwrap();
        assert_eq!(shorter.lent_to_transition, clip.lent_to_transition);
    }

    #[test]
    fn the_part_ending_where_the_clip_did_keeps_what_it_lent() {
        let mut id_allocator = IdAllocator::default();
        id_allocator.allocate_raw_id();
        let clip = lending_clip();
        let (first, second) = clip.split_at(seconds(12), &mut id_allocator).unwrap();
        assert_eq!(first.lent_to_transition, TimeSpan::ZERO);
        assert_eq!(second.lent_to_transition, clip.lent_to_transition);

        let copy = clip.copy_with_new_identifiers(seconds(20), &mut id_allocator);
        assert_eq!(copy.lent_to_transition, TimeSpan::ZERO);

        // Its end cut out: what was lent followed a part no longer there.
        let end_part = TimeRange::new(seconds(13), seconds(14)).unwrap();
        let pieces = clip.without_parts(&[end_part], &mut id_allocator).unwrap();
        assert_eq!(pieces.last().unwrap().lent_to_transition, TimeSpan::ZERO);
    }
}

//! The **project view**: what the front end draws, rebuilt after every change.
//!
//! The front end never reads the `.kadr` format: it reads this description,
//! made for drawing. Values the interface would otherwise have to compute (a
//! clip's length after a speed change, whether a file is missing, which media
//! are used) are computed here, once, by the engine's own rules.
//!
//! Times are integer ticks (705 600 000 per second, see `kadr_core::time`).
//! Tracks come in **display order**: video tracks from the top layer down, then
//! audio tracks.

use std::collections::HashMap;
use std::path::Path;

use kadr_core::animation::AnimatedValue;
use kadr_core::clip::{Clip, ClipContent, TextAlignment, TextContent};
use kadr_core::compositing::BackgroundFill;
use kadr_core::cuts::{Cut, TransitionSelection, find_cuts};
use kadr_core::effect::{
    EffectKind, RegionSampleOrigin, TrackedBlur, TrackingConfidence, UnsureRange,
};
use kadr_core::ids::{ClipId, EffectId, MediaAssetId, TrackId};
use kadr_core::media_asset::{MediaAsset, MediaKind};
use kadr_core::project::Project;
use kadr_core::subtitle::{SubtitleBackdrop, SubtitlePlacement, SubtitleStyle};
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::timeline::{Track, TrackKind};
use kadr_core::validation::reason_clip_takes_no_transition;
use kadr_engine::clip_geometry::timeline_range_showing_source;
use kadr_engine::{
    ClipFootage, stabilization_covers_clip, tracked_blur_frames_never_analysed,
    tracked_blur_ranges_to_check,
};
use serde::Serialize;

use crate::blur_overlay::ConfidenceView;
use crate::editing::{
    BackdropChoice, BackgroundFillKindChoice, BackgroundView, BlendModeChoice, BlurSettings,
    DirectionChoice, GlowView, KeyframeCurve, LetterCaseChoice, LongestTransitions, OutlineView,
    PlacementChoice, ShadowView, SpeedCurveView, TextAnimationsView, TransitionView,
    source_time_map_of,
};
use crate::known_files::KnownFiles;
use crate::sound_view::{BeatsView, SoundEffectView, beats_of, keeps_pitch_of, sound_effects_of};

/// Everything the interface shows about the open project.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    /// Which opening of the project this is (`OpenProject::identity`): kept by
    /// renaming, new when a project (or the same file again) is opened. Requests
    /// made on this view send it back, so that they never land on a project
    /// opened meanwhile (by Claude).
    pub opening_identity: u64,
    /// Goes up by one after every change, so the interface can drop stale answers.
    pub revision: u64,
    /// The project's name: its file name without `.kadr`.
    pub name: String,
    /// The `.kadr` file.
    pub file_path: String,
    /// Why the last automatic save failed, if it did.
    pub save_failure: Option<String>,
    /// Output format.
    pub settings: SettingsView,
    /// Whether the format will follow the first video placed on the timeline.
    pub adopts_first_video_format: bool,
    /// Length of the timeline, in ticks.
    pub duration_ticks: u64,
    /// Imported files, in import order.
    pub media: Vec<MediaView>,
    /// Tracks in display order.
    pub tracks: Vec<TrackView>,
    /// The label of the step Ctrl+Z would undo.
    pub undo_label: Option<String>,
    /// The label of the step Ctrl+Y would redo.
    pub redo_label: Option<String>,
}

/// The output format.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    /// Canvas width in pixels.
    pub canvas_width: u32,
    /// Canvas height in pixels.
    pub canvas_height: u32,
    /// Frames per second, as a fraction: numerator.
    pub frame_rate_numerator: u32,
    /// Frames per second, as a fraction: denominator.
    pub frame_rate_denominator: u32,
    /// Sound samples per second.
    pub audio_sample_rate: u32,
    /// Background colour, `#RRGGBBAA`.
    pub background_color: String,
}

/// The kind of an imported file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKindView {
    /// Moving pictures.
    Video,
    /// Sound only.
    Audio,
    /// A still picture.
    Image,
}

/// One imported file.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaView {
    /// Identifier in the project.
    pub id: MediaAssetId,
    /// File name shown to the user.
    pub name: String,
    /// Full path.
    pub file_path: String,
    /// Video, sound or picture.
    pub kind: MediaKindView,
    /// Length, for videos and sounds.
    pub duration_ticks: Option<u64>,
    /// Picture width, for videos and pictures.
    pub width: Option<u32>,
    /// Picture height, for videos and pictures.
    pub height: Option<u32>,
    /// Whether the file has pictures.
    pub has_picture: bool,
    /// Whether the file has sound.
    pub has_sound: bool,
    /// How many clips show this file.
    pub use_count: usize,
    /// The file is no longer where it was imported from.
    pub is_missing: bool,
}

/// One track.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackView {
    /// Identifier in the project.
    pub id: TrackId,
    /// `video` or `audio`.
    pub kind: TrackKindView,
    /// Name, for example "Video 1" (the interface translates default names).
    pub name: String,
    /// Its sound is off.
    pub is_muted: bool,
    /// Whether it plays sound: an audio track, or a video track holding a
    /// video with sound ("mute all" mutes these).
    pub has_sound: bool,
    /// Its pictures are not drawn.
    pub is_hidden: bool,
    /// How its cues look, for subtitle tracks.
    pub subtitle_style: Option<SubtitleStyleView>,
    /// Clips by start time.
    pub clips: Vec<ClipView>,
}

/// How the cues of a subtitle track look.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleStyleView {
    /// Font family.
    pub font_family: String,
    /// Size in canvas pixels.
    pub font_size: f32,
    /// Every word bold.
    pub is_bold: bool,
    /// Every word in italics.
    pub is_italic: bool,
    /// How the letters are shown.
    pub letter_case: LetterCaseChoice,
    /// Extra space between letters, in canvas pixels.
    pub letter_spacing: f32,
    /// `#RRGGBBAA`.
    pub text_color: String,
    /// Outline, box or nothing.
    pub backdrop: BackdropChoice,
    /// `#RRGGBBAA` of the outline or box.
    pub backdrop_color: Option<String>,
    /// Width of the outline, in canvas pixels.
    pub outline_width: Option<f32>,
    /// Bottom or top.
    pub placement: PlacementChoice,
    /// From that edge to the nearest line, in canvas pixels.
    pub margin: f32,
    /// The widest line, as a fraction of the canvas width.
    pub maximum_line_width: f32,
    /// The shadow under the letters, if any.
    pub shadow: Option<ShadowView>,
    /// The light around the letters, if any.
    pub glow: Option<GlowView>,
}

impl SubtitleStyleView {
    fn of(style: &SubtitleStyle) -> Self {
        let (backdrop, backdrop_color, outline_width) = match style.backdrop {
            SubtitleBackdrop::None => (BackdropChoice::None, None, None),
            SubtitleBackdrop::Outline {
                color,
                width_in_pixels,
            } => (
                BackdropChoice::Outline,
                Some(color.to_hex()),
                Some(width_in_pixels),
            ),
            SubtitleBackdrop::Box { color } => (BackdropChoice::Box, Some(color.to_hex()), None),
        };
        Self {
            font_family: style.font_family.clone(),
            font_size: style.font_size_in_pixels,
            is_bold: style.is_bold,
            is_italic: style.is_italic,
            letter_case: style.letter_case.into(),
            letter_spacing: style.letter_spacing_in_pixels,
            text_color: style.text_color.to_hex(),
            backdrop,
            backdrop_color,
            outline_width,
            placement: match style.placement {
                SubtitlePlacement::Bottom => PlacementChoice::Bottom,
                SubtitlePlacement::Top => PlacementChoice::Top,
            },
            margin: style.margin_in_pixels,
            maximum_line_width: style.maximum_line_width_fraction,
            shadow: style.shadow.map(ShadowView::from),
            glow: style.glow.map(GlowView::from),
        }
    }
}

/// The kind of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKindView {
    /// Pictures (videos, images, texts), with the sound of videos.
    Video,
    /// Sound.
    Audio,
    /// Subtitle cues.
    Subtitle,
}

/// What a clip shows, for its colour and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipKindView {
    /// A range of a video file.
    Video,
    /// A range of a sound file.
    Audio,
    /// A still picture.
    Image,
    /// One picture of a video, held (decision record 0097).
    FreezeFrame,
    /// A title.
    Text,
    /// A subtitle cue.
    Subtitle,
}

/// A value that may be animated.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertyView {
    /// The value when it is not animated.
    pub value: f32,
    /// The keyframes, sorted by time; empty when the value is constant.
    pub keyframes: Vec<KeyframeView>,
}

/// One keyframe of a value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyframeView {
    /// When, from the clip's start.
    pub offset_ticks: u64,
    /// The value then, in the value's own unit (multiplier, pixels, degrees).
    pub value: f32,
    /// How the value travels to the next keyframe.
    pub curve: KeyframeCurve,
}

/// Picture removed from each edge, as fractions of the picture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CropView {
    /// From the left edge.
    pub left: f32,
    /// From the top edge.
    pub top: f32,
    /// From the right edge.
    pub right: f32,
    /// From the bottom edge.
    pub bottom: f32,
}

/// The words and style of a title.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextView {
    /// The words, with line breaks.
    pub text: String,
    /// Font family.
    pub font_family: String,
    /// Size in canvas pixels.
    pub font_size: f32,
    /// `#RRGGBBAA`.
    pub color: String,
    /// `left`, `center` or `right`.
    pub alignment: TextAlignment,
    /// Bold letters.
    pub is_bold: bool,
    /// Slanted letters.
    pub is_italic: bool,
    /// A line under the words.
    pub is_underlined: bool,
    /// How the letters are shown (the words stay as typed).
    pub letter_case: LetterCaseChoice,
    /// Extra space between letters, in canvas pixels.
    pub letter_spacing: f32,
    /// Distance between lines, as a multiple of the usual one.
    pub line_spacing: f32,
    /// The outline, if any.
    pub outline: Option<OutlineView>,
    /// The shadow, if any.
    pub shadow: Option<ShadowView>,
    /// The glow, if any.
    pub glow: Option<GlowView>,
    /// The background box, if any.
    pub background: Option<BackgroundView>,
}

impl TextView {
    fn of(text_content: &TextContent) -> Self {
        let style = &text_content.style;
        Self {
            text: text_content.text.clone(),
            font_family: style.font_family.clone(),
            font_size: style.font_size_in_pixels,
            color: style.color.to_hex(),
            alignment: style.alignment,
            is_bold: style.is_bold,
            is_italic: style.is_italic,
            is_underlined: style.is_underlined,
            letter_case: style.letter_case.into(),
            letter_spacing: style.letter_spacing_in_pixels,
            line_spacing: style.line_spacing,
            outline: style.outline.map(OutlineView::from),
            shadow: style.shadow.map(ShadowView::from),
            glow: style.glow.map(GlowView::from),
            background: style.background.map(BackgroundView::from),
        }
    }
}

/// The first colour adjustment of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorAdjustmentView {
    /// The effect holding it.
    pub effect_id: EffectId,
    /// Whether it is applied.
    pub is_enabled: bool,
    /// In photographic stops.
    pub exposure: f32,
    /// Multiplier, 1 unchanged.
    pub contrast: f32,
    /// Multiplier, 1 unchanged.
    pub saturation: f32,
    /// −1 (cooler) to 1 (warmer).
    pub temperature: f32,
    /// −1 (greener) to 1 (more magenta).
    pub tint: f32,
    /// −180 to 180 degrees around the colour wheel.
    pub hue: f32,
    /// −1 (darker) to 1 (brighter) light tones.
    pub highlights: f32,
    /// −1 (darker) to 1 (brighter) dark tones.
    pub shadows: f32,
}

/// What fills the canvas behind a clip (decision record 0106).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundFillView {
    /// A blurred copy or a colour.
    pub kind: BackgroundFillKindChoice,
    /// From 0 to 1, for a blurred copy.
    pub blur_strength: Option<f32>,
    /// `#RRGGBB`, for a colour.
    pub color: Option<String>,
}

/// The chroma key of a clip (decision record 0107).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromaKeyView {
    /// The effect holding it.
    pub effect_id: EffectId,
    /// Whether it is applied.
    pub is_enabled: bool,
    /// `#RRGGBB`: the colour made transparent.
    pub key_color: String,
    /// 0 to 1.
    pub similarity: f32,
    /// 0 to 1.
    pub softness: f32,
    /// 0 to 1.
    pub spill_suppression: f32,
}

/// The vignette of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VignetteView {
    /// 0 to 1: how dark the corners get.
    pub amount: f32,
    /// 0 (a sharp ring) to 1 (gradual).
    pub softness: f32,
}

/// The first colour LUT of a clip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorLutView {
    /// The effect holding it.
    pub effect_id: EffectId,
    /// Whether it is applied.
    pub is_enabled: bool,
    /// The `.cube` file.
    pub file_path: String,
    /// Its name, for display.
    pub file_name: String,
    /// From 0 (no look) to 1 (the full look).
    pub strength: f32,
    /// Whether the file has gone: the clip is then drawn without its look.
    pub is_missing: bool,
}

/// A tracked blur of a clip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackedBlurView {
    /// The effect holding it.
    pub effect_id: EffectId,
    /// Whether it is drawn.
    pub is_enabled: bool,
    /// Style, strength, shape, margin.
    pub settings: BlurSettings,
    /// How many times the box was corrected by hand.
    pub correction_count: usize,
    /// Where the tracker was not sure, on the timeline, in time order; lost
    /// too where the clip shows frames the blur never analysed
    /// (`kadr_engine::tracked_blur_ranges_to_check`).
    pub unsure_ranges: Vec<UnsureRangeView>,
    /// The boxes placed by hand the clip shows, in timeline order (decision
    /// record 0130).
    pub hand_placed_boxes: Vec<HandPlacedBoxView>,
    /// Where the blur hides nothing, on the timeline, in time order.
    pub off_ranges: Vec<TimelineRangeView>,
}

/// A box placed by hand on one frame of a tracked blur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandPlacedBoxView {
    /// Where its frame starts on the timeline, in ticks.
    pub time_ticks: u64,
}

/// A stretch of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineRangeView {
    /// Start, in ticks.
    pub start_ticks: u64,
    /// End (excluded), in ticks.
    pub end_ticks: u64,
}

/// A stretch of a clip where a blur's tracker was not sure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsureRangeView {
    /// Start on the timeline, in ticks.
    pub start_ticks: u64,
    /// End on the timeline (excluded), in ticks.
    pub end_ticks: u64,
    /// Uncertain or lost.
    pub confidence: ConfidenceView,
    /// Which of its frames a blur never analysed (shown since it was made, by
    /// a transition or a longer clip), lost whatever the tracker said: the
    /// tooltip says so rather than "the tracker lost the region". Always
    /// `None` for a stabilisation's stretches.
    pub frames_never_analysed: FramesNeverAnalysedView,
}

/// Which frames of a stretch to check a blur never analysed.
///
/// `kadr_engine::tracked_blur_ranges_to_check` lists a stretch of the tracker's
/// that ends at the blur's last sample (or starts at its first) and the frames
/// never analysed past it as one lost stretch, as Claude's `get_blur_status`
/// does: its tooltip then names both causes rather than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FramesNeverAnalysedView {
    /// The blur analysed every frame: the tracker was unsure or lost the region.
    None,
    /// The tracker's own unsure stretch, and beside it frames never analysed.
    Part,
    /// The blur never analysed any of its frames: its box stays put there.
    All,
}

impl FramesNeverAnalysedView {
    /// Which frames of `range` are in `never_analysed` (a blur's frames it
    /// never analysed, as `kadr_engine::tracked_blur_frames_never_analysed`
    /// lists them: one stretch at most on each side of its samples). `range`
    /// is the part of a stretch the clip shows, as its band is drawn: a
    /// stretch joining unsure frames to frames never analysed may hold only
    /// the latter there, the clip trimmed off the former.
    fn in_range(range: &UnsureRange, never_analysed: &[UnsureRange]) -> Self {
        let holds_all_of_range = |frames: &UnsureRange| {
            frames.first_source_time <= range.first_source_time
                && range.last_source_time <= frames.last_source_time
        };
        let overlaps_range = |frames: &UnsureRange| {
            frames.first_source_time <= range.last_source_time
                && range.first_source_time <= frames.last_source_time
        };
        if never_analysed.iter().any(holds_all_of_range) {
            Self::All
        } else if never_analysed.iter().any(overlaps_range) {
            Self::Part
        } else {
            Self::None
        }
    }
}

/// A clip's stabilisation. The camera path itself never goes to the front end.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StabilizationView {
    /// The effect holding it.
    pub effect_id: EffectId,
    /// Whether it is drawn.
    pub is_enabled: bool,
    /// How strongly the camera's motion is smoothed, in seconds.
    pub smoothing_in_seconds: f32,
    /// The enlargement hiding the moving edges (1 = none).
    pub zoom_factor: f32,
    /// Whether the analysis covers every frame the clip shows, the handles
    /// under its neighbours' transitions included (false after the clip, or a
    /// transition beside it, was made longer than the analysis).
    pub covers_clip: bool,
    /// Where the camera's motion could not be followed, on the timeline, in time
    /// order.
    pub unmeasured_ranges: Vec<UnsureRangeView>,
}

/// One clip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipView {
    /// Identifier in the project.
    pub id: ClipId,
    /// The track it is on.
    pub track_id: TrackId,
    /// What it shows.
    pub kind: ClipKindView,
    /// The file name, or the first line of a title.
    pub name: String,
    /// Where it starts on the timeline.
    pub start_ticks: u64,
    /// How long it lasts on the timeline.
    pub duration_ticks: u64,
    /// The file it shows, for media clips.
    pub media_id: Option<MediaAssetId>,
    /// Start of the range of the file, for media clips.
    pub source_start_ticks: Option<u64>,
    /// End of the range of the file, for media clips.
    pub source_end_ticks: Option<u64>,
    /// Length of the whole file, when known (for trimming limits).
    pub source_duration_ticks: Option<u64>,
    /// Playback speed multiplier (1 = normal, and for a clip following a speed
    /// curve).
    pub speed: f64,
    /// Which way it plays (forward for titles and subtitles).
    pub direction: DirectionChoice,
    /// The speed curve it follows, if any.
    pub speed_curve: Option<SpeedCurveView>,
    /// For a clip played backwards or along a speed curve, moments along it
    /// with the moment of the file shown then, `[time in the clip, file time]`
    /// in ticks, for thumbnails and waveforms to interpolate between.
    pub source_time_map: Option<Vec<[u64; 2]>>,
    /// Whether its sound keeps its pitch at that speed; `false`: the pitch
    /// rises and falls with it, like a tape (decision record 0111).
    pub keeps_pitch: bool,
    /// Whether it draws a picture.
    pub has_picture: bool,
    /// Whether it plays sound.
    pub has_sound: bool,
    /// Volume multiplier.
    pub volume: PropertyView,
    /// How long its sound takes to rise from silence at its start, and to fall
    /// to silence at its end (0: no fade), as set: a clip shorter than both
    /// plays them shortened.
    pub sound_fades: SoundFadesView,
    /// Its sound effects, in the order the sound goes through them (decision
    /// record 0110).
    pub sound_effects: Vec<SoundEffectView>,
    /// The beat markers it plays, if its beats were found (decision record
    /// 0112).
    pub beats: Option<BeatsView>,
    /// 0 invisible to 1 opaque.
    pub opacity: PropertyView,
    /// Pixels from the canvas centre, rightwards.
    pub position_x: PropertyView,
    /// Pixels from the canvas centre, downwards.
    pub position_y: PropertyView,
    /// Size multiplier (1 = fits the canvas).
    pub scale: PropertyView,
    /// Clockwise degrees.
    pub rotation: PropertyView,
    /// Cropped edges.
    pub crop: CropView,
    /// Mirrored left to right (the crop and blurs stay on the same part of the
    /// picture, decision record 0098).
    pub is_flipped_horizontally: bool,
    /// Mirrored top to bottom.
    pub is_flipped_vertically: bool,
    /// Words and style, for titles.
    pub text: Option<TextView>,
    /// Words of a subtitle cue (line breaks, `<i>`, `<b>`); its look is its
    /// track's `subtitleStyle`.
    pub cue_text: Option<String>,
    /// The colour adjustment, if the clip has one.
    pub color_adjustment: Option<ColorAdjustmentView>,
    /// The colour LUT, if the clip has one.
    pub color_lut: Option<ColorLutView>,
    /// How its colours combine with what is below.
    pub blend_mode: BlendModeChoice,
    /// What fills the canvas behind it, if anything.
    pub background_fill: Option<BackgroundFillView>,
    /// The chroma key, if the clip has one.
    pub chroma_key: Option<ChromaKeyView>,
    /// The sharpening amount (0 to 1), if the clip is sharpened.
    pub sharpen: Option<f32>,
    /// The vignette, if the clip has one.
    pub vignette: Option<VignetteView>,
    /// The tracked blurs, in the order they are applied.
    pub tracked_blurs: Vec<TrackedBlurView>,
    /// The stabilisation, if the clip has one.
    pub stabilization: Option<StabilizationView>,
    /// Number of effects of any kind.
    pub effect_count: usize,
    /// The transitions at the clip's edges.
    pub transitions: ClipTransitionsView,
    /// How a title appears and disappears; `None` for other clips.
    pub text_animations: Option<TextAnimationsView>,
}

/// How a clip's sound fades in and out (decision record 0085).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundFadesView {
    /// The fade-in's length (0: none).
    pub fade_in_ticks: u64,
    /// The fade-out's length (0: none).
    pub fade_out_ticks: u64,
}

/// The transitions at a clip's edges (decision records 0050 and 0058).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipTransitionsView {
    /// Whether the clip can take transitions (a video or an image).
    pub can_have_transitions: bool,
    /// The clip's entry transition, over its first moments: at a cut with
    /// `previous_clip_id`, the transition from that clip.
    pub entry: Option<TransitionView>,
    /// The clip's own exit transition. At a cut with `next_clip_id`, the
    /// transition at this edge is that clip's entry instead.
    pub exit: Option<TransitionView>,
    /// The clip ending exactly where this one starts on the same video track.
    pub previous_clip_id: Option<ClipId>,
    /// The clip starting exactly where this one ends, which holds the
    /// transition at that cut (it can take one).
    pub next_clip_id: Option<ClipId>,
    /// How long the previous clip's last frame is held during the entry,
    /// because its file has no more pictures past the cut.
    pub held_frame_ticks: u64,
    /// How long the previous clip's file goes on past the cut; `None` without a
    /// limit (a photo, a freeze frame) or without a previous clip.
    pub handle_ticks: Option<u64>,
    /// How much the previous clip ends earlier to lend its last pictures to the
    /// entry (`setTransitionAtCut`): already out of the timeline's length.
    pub borrowed_ticks: u64,
    /// The longest transitions that show only real pictures.
    pub longest_transition_ticks: LongestTransitionsView,
}

/// The longest transitions at a clip's edges that show only real pictures, what
/// the clip before a cut can lend included (`setTransitionAtCut` shortens to
/// them). 0: no transition fits there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LongestTransitionsView {
    /// At the clip's start.
    pub start: u64,
    /// At its end: at a cut, the same as the next clip's `start`.
    pub end: u64,
}

/// The cuts of the timeline, found once per view.
struct CutIndex {
    /// Each cut by the clip starting there.
    by_clip_after: HashMap<ClipId, Cut>,
    /// The clip after each cut that takes a transition, by the clip before.
    next_clip_by_clip_before: HashMap<ClipId, ClipId>,
}

impl CutIndex {
    fn of(project: &Project) -> Self {
        let cuts = find_cuts(project, &TransitionSelection::WholeTimeline).unwrap_or_default();
        let next_clip_by_clip_before = cuts
            .iter()
            .filter(|cut| cut.takes_transition())
            .filter_map(|cut| Some((cut.clip_before_id?, cut.clip_after_id)))
            .collect();
        let by_clip_after = cuts
            .into_iter()
            .map(|cut| (cut.clip_after_id, cut))
            .collect();
        Self {
            by_clip_after,
            next_clip_by_clip_before,
        }
    }

    /// The transitions of `clip`, on `track`; `previous_clip` is the one before
    /// it there, touching it or not.
    fn transitions_of(
        &self,
        project: &Project,
        track: &Track,
        previous_clip: Option<&Clip>,
        clip: &Clip,
        longest: LongestTransitions,
    ) -> ClipTransitionsView {
        let cut_before = self.by_clip_after.get(&clip.id);
        let lent_by_previous_clip = previous_clip
            .filter(|previous| {
                cut_before.is_some_and(|cut| cut.clip_before_id == Some(previous.id))
            })
            .map_or(0, |previous| previous.lent_to_transition.ticks());
        ClipTransitionsView {
            can_have_transitions: reason_clip_takes_no_transition(project, track, clip).is_none(),
            entry: clip.entry_transition.map(TransitionView::of),
            exit: clip.exit_transition.map(TransitionView::of),
            previous_clip_id: cut_before.and_then(|cut| cut.clip_before_id),
            next_clip_id: self.next_clip_by_clip_before.get(&clip.id).copied(),
            held_frame_ticks: cut_before
                .map_or(0, |cut| cut.held_frame_duration_under(clip).ticks()),
            handle_ticks: cut_before
                .and_then(|cut| cut.source_left_after_cut)
                .map(TimeSpan::ticks),
            borrowed_ticks: lent_by_previous_clip,
            longest_transition_ticks: LongestTransitionsView {
                start: longest.at_start.ticks(),
                end: longest.at_end.ticks(),
            },
        }
    }
}

/// Everything needed to build a view besides the project itself.
pub struct ViewContext<'context> {
    /// Which opening of the project this is.
    pub opening_identity: u64,
    /// The change counter.
    pub revision: u64,
    /// The `.kadr` file.
    pub file_path: &'context Path,
    /// Why the last save failed, if it did.
    pub save_failure: Option<&'context str>,
    /// Whether the format follows the first video.
    pub adopts_first_video_format: bool,
    /// Undo label.
    pub undo_label: Option<&'context str>,
    /// Redo label.
    pub redo_label: Option<&'context str>,
    /// What the disk said of the project's files, for those shown as missing.
    pub files: &'context KnownFiles,
}

/// The files the view says are missing or not: those of the media library and of
/// the colour LUTs.
pub(crate) fn files_shown_in(project: &Project) -> impl Iterator<Item = &Path> + Clone {
    let media_files = project
        .media_assets()
        .iter()
        .map(|asset| asset.description.file_path.as_path());
    let color_luts = project
        .timeline()
        .tracks()
        .iter()
        .flat_map(Track::clips)
        .flat_map(|clip| &clip.effects)
        .filter_map(|effect| match &effect.kind {
            EffectKind::ColorLut(color_lut) => Some(color_lut.file_path.as_path()),
            _ => None,
        });
    media_files.chain(color_luts)
}

/// Builds the view of `project`.
pub fn build_project_view(project: &Project, context: &ViewContext<'_>) -> ProjectView {
    let settings = project.settings();
    ProjectView {
        opening_identity: context.opening_identity,
        revision: context.revision,
        name: project_name_of(context.file_path),
        file_path: context.file_path.display().to_string(),
        save_failure: context.save_failure.map(str::to_string),
        settings: SettingsView {
            canvas_width: settings.canvas_size.width_in_pixels,
            canvas_height: settings.canvas_size.height_in_pixels,
            frame_rate_numerator: settings.frame_rate.numerator(),
            frame_rate_denominator: settings.frame_rate.denominator(),
            audio_sample_rate: settings.audio_sample_rate_in_hertz,
            background_color: settings.background_color.to_hex(),
        },
        adopts_first_video_format: context.adopts_first_video_format,
        duration_ticks: project.timeline().duration().ticks(),
        media: media_views_of(project, context.files),
        tracks: {
            let cut_index = CutIndex::of(project);
            let tracks_with_sound = project.track_ids_with_sound();
            tracks_in_display_order(project)
                .into_iter()
                .map(|track| {
                    let clips = clip_views_of(project, track, &cut_index, context.files);
                    track_view_of(track, clips, &tracks_with_sound)
                })
                .collect()
        },
        undo_label: context.undo_label.map(str::to_string),
        redo_label: context.redo_label.map(str::to_string),
    }
}

/// The project name shown to the user: the file name without its extension.
pub fn project_name_of(file_path: &Path) -> String {
    file_path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Video and subtitle tracks from the top layer down, then audio tracks in
/// their order.
pub fn tracks_in_display_order(project: &Project) -> Vec<&Track> {
    let tracks = project.timeline().tracks();
    let video_tracks = tracks
        .iter()
        .rev()
        .filter(|track| track.kind != TrackKind::Audio);
    let audio_tracks = tracks.iter().filter(|track| track.kind == TrackKind::Audio);
    video_tracks.chain(audio_tracks).collect()
}

/// Every media file, with how many clips use it, counted in one pass.
fn media_views_of(project: &Project, files: &KnownFiles) -> Vec<MediaView> {
    let mut use_counts: HashMap<MediaAssetId, usize> = HashMap::new();
    for (_, clip) in project.timeline().all_clips() {
        if let Some(media_asset_id) = clip.media_asset_id() {
            *use_counts.entry(media_asset_id).or_default() += 1;
        }
    }
    project
        .media_assets()
        .iter()
        .map(|media_asset| {
            let use_count = use_counts.get(&media_asset.id).copied().unwrap_or(0);
            media_view_of(media_asset, use_count, files)
        })
        .collect()
}

fn media_view_of(media_asset: &MediaAsset, use_count: usize, files: &KnownFiles) -> MediaView {
    let description = &media_asset.description;
    MediaView {
        id: media_asset.id,
        name: description.display_name.clone(),
        file_path: description.file_path.display().to_string(),
        kind: match description.kind {
            MediaKind::Video => MediaKindView::Video,
            MediaKind::Audio => MediaKindView::Audio,
            MediaKind::Image => MediaKindView::Image,
        },
        duration_ticks: description.duration.map(|duration| duration.ticks()),
        width: description.picture_size.map(|size| size.width_in_pixels),
        height: description.picture_size.map(|size| size.height_in_pixels),
        has_picture: description.has_picture(),
        has_sound: description.has_audio(),
        use_count,
        is_missing: !files.state_of(&description.file_path).exists,
    }
}

fn track_view_of(track: &Track, clips: Vec<ClipView>, tracks_with_sound: &[TrackId]) -> TrackView {
    TrackView {
        id: track.id,
        kind: match track.kind {
            TrackKind::Video => TrackKindView::Video,
            TrackKind::Audio => TrackKindView::Audio,
            TrackKind::Subtitle => TrackKindView::Subtitle,
        },
        name: track.name.clone(),
        is_muted: track.is_muted,
        has_sound: tracks_with_sound.contains(&track.id),
        is_hidden: track.is_hidden,
        subtitle_style: track.subtitle_style.as_ref().map(SubtitleStyleView::of),
        clips,
    }
}

fn clip_views_of(
    project: &Project,
    track: &Track,
    cut_index: &CutIndex,
    files: &KnownFiles,
) -> Vec<ClipView> {
    let mut previous_clip = None;
    track
        .clips()
        .iter()
        .zip(LongestTransitions::of_track(project, track))
        .map(|(clip, longest)| {
            let transitions =
                cut_index.transitions_of(project, track, previous_clip, clip, longest);
            previous_clip = Some(clip);
            clip_view_of(project, track, clip, transitions, files)
        })
        .collect()
}

fn property_view_of(value: &AnimatedValue) -> PropertyView {
    PropertyView {
        value: value.constant_value,
        keyframes: value
            .keyframes()
            .iter()
            .map(|keyframe| KeyframeView {
                offset_ticks: keyframe.time_offset.ticks(),
                value: keyframe.value,
                curve: keyframe.interpolation_to_next.into(),
            })
            .collect(),
    }
}

fn clip_view_of(
    project: &Project,
    track: &Track,
    clip: &Clip,
    transitions: ClipTransitionsView,
    files: &KnownFiles,
) -> ClipView {
    let cue_text = match &clip.content {
        ClipContent::Subtitle(cue) => Some(cue.text.clone()),
        ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Text(_) => None,
    };
    let (kind, name, media_fields, text) = match &clip.content {
        ClipContent::Media(segment) => {
            let media_asset = project.media_asset(segment.media_asset_id);
            let description = media_asset.map(|media_asset| &media_asset.description);
            // A video on an audio track (its sound, extracted) only plays its
            // sound there: it is a sound clip for the interface.
            let is_sound_only = track.kind == TrackKind::Audio;
            let kind = match description.map(|description| description.kind) {
                _ if is_sound_only => ClipKindView::Audio,
                Some(MediaKind::Audio) => ClipKindView::Audio,
                Some(MediaKind::Image) => ClipKindView::Image,
                _ => ClipKindView::Video,
            };
            let name = description
                .map(|description| description.display_name.clone())
                .unwrap_or_default();
            let media_fields = MediaFields {
                media_id: Some(segment.media_asset_id),
                source_start_ticks: Some(segment.source_start.ticks()),
                source_end_ticks: Some(segment.source_end.ticks()),
                source_duration_ticks: description
                    .and_then(|description| description.duration)
                    .map(|duration| duration.ticks()),
                speed: segment.speed.as_multiplier(),
                direction: segment.direction.into(),
                speed_curve: segment.speed_ramp.as_ref().map(SpeedCurveView::of),
                source_time_map: source_time_map_of(segment),
                has_picture: !is_sound_only
                    && description.is_some_and(|description| description.has_picture()),
                has_sound: description.is_some_and(|description| description.has_audio()),
            };
            (kind, name, media_fields, None)
        }
        ClipContent::FrozenFrame(frozen_frame) => {
            let description = project
                .media_asset(frozen_frame.media_asset_id)
                .map(|media_asset| &media_asset.description);
            let name = description
                .map(|description| description.display_name.clone())
                .unwrap_or_default();
            // The source range is the one tick it holds: thumbnails show it.
            let media_fields = MediaFields {
                media_id: Some(frozen_frame.media_asset_id),
                source_start_ticks: Some(frozen_frame.source_time.ticks()),
                source_end_ticks: Some(frozen_frame.source_time.ticks() + 1),
                source_duration_ticks: description
                    .and_then(|description| description.duration)
                    .map(|duration| duration.ticks()),
                speed: 1.0,
                // One picture held: drawn as a still, it plays no way at all.
                direction: DirectionChoice::Forward,
                speed_curve: None,
                source_time_map: None,
                has_picture: true,
                has_sound: false,
            };
            (ClipKindView::FreezeFrame, name, media_fields, None)
        }
        ClipContent::Text(text_content) => {
            let first_line = text_content.text.lines().next().unwrap_or_default();
            let text = TextView::of(text_content);
            (
                ClipKindView::Text,
                first_line.to_string(),
                MediaFields::for_text(),
                Some(text),
            )
        }
        ClipContent::Subtitle(cue) => {
            let plain_text = cue.plain_text();
            let first_line = plain_text.lines().next().unwrap_or_default();
            (
                ClipKindView::Subtitle,
                first_line.to_string(),
                MediaFields::for_text(),
                None,
            )
        }
    };
    let transform = &clip.transform;
    ClipView {
        id: clip.id,
        track_id: track.id,
        kind,
        name,
        start_ticks: clip.timeline_start.ticks(),
        duration_ticks: clip.timeline_duration().ticks(),
        media_id: media_fields.media_id,
        source_start_ticks: media_fields.source_start_ticks,
        source_end_ticks: media_fields.source_end_ticks,
        source_duration_ticks: media_fields.source_duration_ticks,
        speed: media_fields.speed,
        direction: media_fields.direction,
        speed_curve: media_fields.speed_curve,
        source_time_map: media_fields.source_time_map,
        keeps_pitch: keeps_pitch_of(clip),
        has_picture: media_fields.has_picture,
        has_sound: media_fields.has_sound,
        volume: property_view_of(&clip.volume_multiplier),
        sound_fades: SoundFadesView {
            fade_in_ticks: clip.sound_fades.fade_in.ticks(),
            fade_out_ticks: clip.sound_fades.fade_out.ticks(),
        },
        sound_effects: sound_effects_of(clip),
        beats: beats_of(clip),
        opacity: property_view_of(&clip.opacity),
        position_x: property_view_of(&transform.position_x_in_pixels),
        position_y: property_view_of(&transform.position_y_in_pixels),
        scale: property_view_of(&transform.scale_factor),
        rotation: property_view_of(&transform.rotation_in_degrees),
        crop: CropView {
            left: transform.crop.left_fraction,
            top: transform.crop.top_fraction,
            right: transform.crop.right_fraction,
            bottom: transform.crop.bottom_fraction,
        },
        is_flipped_horizontally: transform.is_flipped_horizontally,
        is_flipped_vertically: transform.is_flipped_vertically,
        text,
        cue_text,
        color_adjustment: first_color_adjustment_of(clip),
        color_lut: first_color_lut_of(clip, files),
        blend_mode: clip.blend_mode.into(),
        background_fill: clip.background_fill.map(background_fill_view_of),
        chroma_key: chroma_key_of(clip),
        sharpen: clip.effects.iter().find_map(|effect| match effect.kind {
            EffectKind::Sharpen(sharpen) => Some(sharpen.amount),
            _ => None,
        }),
        vignette: clip.effects.iter().find_map(|effect| match effect.kind {
            EffectKind::Vignette(vignette) => Some(VignetteView {
                amount: vignette.amount,
                softness: vignette.softness,
            }),
            _ => None,
        }),
        tracked_blurs: tracked_blurs_of(project, clip),
        stabilization: stabilization_of(project, clip),
        effect_count: clip.effects.len(),
        transitions,
        text_animations: match &clip.content {
            ClipContent::Text(text_content) => Some(TextAnimationsView::of(text_content)),
            ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => None,
        },
    }
}

/// The fields only media clips have.
struct MediaFields {
    media_id: Option<MediaAssetId>,
    source_start_ticks: Option<u64>,
    source_end_ticks: Option<u64>,
    source_duration_ticks: Option<u64>,
    speed: f64,
    direction: DirectionChoice,
    speed_curve: Option<SpeedCurveView>,
    source_time_map: Option<Vec<[u64; 2]>>,
    has_picture: bool,
    has_sound: bool,
}

impl MediaFields {
    fn for_text() -> Self {
        Self {
            media_id: None,
            source_start_ticks: None,
            source_end_ticks: None,
            source_duration_ticks: None,
            speed: 1.0,
            direction: DirectionChoice::Forward,
            speed_curve: None,
            source_time_map: None,
            has_picture: true,
            has_sound: false,
        }
    }
}

fn tracked_blurs_of(project: &Project, clip: &Clip) -> Vec<TrackedBlurView> {
    clip.effects
        .iter()
        .filter_map(|effect| match &effect.kind {
            EffectKind::TrackedBlur(blur) => Some(TrackedBlurView {
                effect_id: effect.id,
                is_enabled: effect.is_enabled,
                settings: BlurSettings::of(blur),
                correction_count: blur
                    .region_samples
                    .iter()
                    .filter(|sample| sample.origin == RegionSampleOrigin::ManualCorrection)
                    .count(),
                unsure_ranges: unsure_ranges_on_timeline(
                    project,
                    clip,
                    &tracked_blur_ranges_to_check(project, clip.id, blur),
                    &tracked_blur_frames_never_analysed(project, clip.id, blur),
                ),
                hand_placed_boxes: hand_placed_boxes_on_timeline(project, clip, blur),
                off_ranges: off_ranges_on_timeline(project, clip, blur),
            }),
            EffectKind::ColorAdjustment(_)
            | EffectKind::ColorLut(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_)
            | EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => None,
        })
        .collect()
}

/// The length of one frame of the video `clip` shows, zero when its file
/// gave no frame rate.
fn one_source_frame_of(project: &Project, clip: &Clip) -> TimeSpan {
    clip.media_asset_id()
        .and_then(|media_asset_id| project.media_asset(media_asset_id))
        .and_then(|asset| asset.description.frame_rate)
        .and_then(|frame_rate| frame_rate.timestamp_of_frame(1).span_since(Timestamp::ZERO))
        .unwrap_or(TimeSpan::ZERO)
}

/// Where the clip shows each of `blur`'s boxes placed by hand, in timeline
/// order (a reversed clip shows its later boxes first).
fn hand_placed_boxes_on_timeline(
    project: &Project,
    clip: &Clip,
    blur: &TrackedBlur,
) -> Vec<HandPlacedBoxView> {
    let one_frame = one_source_frame_of(project, clip);
    let mut boxes: Vec<HandPlacedBoxView> = blur
        .hand_placed_boxes
        .iter()
        .filter_map(|placed| {
            let (start, _) = timeline_range_showing_source(
                project,
                clip.id,
                placed.source_time,
                placed.source_time + one_frame,
            )
            .ok()??;
            Some(HandPlacedBoxView {
                time_ticks: start.ticks(),
            })
        })
        .collect();
    boxes.sort_by_key(|placed| placed.time_ticks);
    boxes
}

/// Where the clip shows `blur`'s stretches without blur, in timeline order.
fn off_ranges_on_timeline(
    project: &Project,
    clip: &Clip,
    blur: &TrackedBlur,
) -> Vec<TimelineRangeView> {
    // A stretch open to the end goes to the end of the file, and one frame
    // past it: the renderer holds the last frame in a longer handle.
    let file_end = clip
        .media_asset_id()
        .and_then(|media_asset_id| project.media_asset(media_asset_id))
        .and_then(|asset| asset.description.duration)
        .map_or(Timestamp::ZERO, |duration| Timestamp::ZERO + duration)
        + one_source_frame_of(project, clip);
    let mut ranges: Vec<TimelineRangeView> = blur
        .off_stretches
        .iter()
        .filter_map(|stretch| {
            let end = stretch
                .end_source_time
                .unwrap_or(file_end.max(stretch.start_source_time));
            let (start, end) =
                timeline_range_showing_source(project, clip.id, stretch.start_source_time, end)
                    .ok()??;
            (start < end).then_some(TimelineRangeView {
                start_ticks: start.ticks(),
                end_ticks: end.ticks(),
            })
        })
        .collect();
    ranges.sort_by_key(|range| range.start_ticks);
    ranges
}

fn stabilization_of(project: &Project, clip: &Clip) -> Option<StabilizationView> {
    let (effect, stabilization) = clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::Stabilization(stabilization) => Some((effect, stabilization)),
        EffectKind::ColorAdjustment(_)
        | EffectKind::ColorLut(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => None,
    })?;
    Some(StabilizationView {
        effect_id: effect.id,
        is_enabled: effect.is_enabled,
        smoothing_in_seconds: stabilization.smoothing_in_seconds,
        zoom_factor: stabilization.zoom_factor,
        covers_clip: stabilization_covers_clip(project, clip.id, stabilization),
        unmeasured_ranges: unsure_ranges_on_timeline(
            project,
            clip,
            &stabilization.unmeasured_ranges(),
            &[],
        ),
    })
}

/// The stretches of `ranges` (a blur's unsure ones, or where a stabilisation
/// could not follow the camera) the clip shows, on the timeline: inside the
/// clip, and in its handles, under the transition of the clip touching it,
/// where its picture shows too. Each covers its frames to the end of the last
/// one, and says which of them are in `never_analysed` (a blur's frames it
/// never analysed).
fn unsure_ranges_on_timeline(
    project: &Project,
    clip: &Clip,
    ranges: &[UnsureRange],
    never_analysed: &[UnsureRange],
) -> Vec<UnsureRangeView> {
    let Some(media_asset_id) = clip.media_asset_id() else {
        return Vec::new();
    };
    let one_source_frame = project
        .media_asset(media_asset_id)
        .and_then(|asset| asset.description.frame_rate)
        .and_then(|frame_rate| frame_rate.timestamp_of_frame(1).span_since(Timestamp::ZERO))
        .unwrap_or(TimeSpan::ZERO);
    // The first and last frames the clip shows, handles included, as
    // `tracked_blur_frames_never_analysed` counts them.
    let frames_shown = ClipFootage::of_clip(project, clip.id).ok().map(|footage| {
        let (first, last) = footage.frames_shown();
        (
            footage.frame_rate.timestamp_of_frame(first),
            footage.frame_rate.timestamp_of_frame(last),
        )
    });
    let part_shown = |range: &UnsureRange| match frames_shown {
        Some((first_shown, last_shown))
            if range.first_source_time <= last_shown && first_shown <= range.last_source_time =>
        {
            UnsureRange {
                first_source_time: range.first_source_time.max(first_shown),
                last_source_time: range.last_source_time.min(last_shown),
                ..*range
            }
        }
        _ => *range,
    };
    ranges
        .iter()
        .filter_map(|range| {
            let (start, end) = timeline_range_showing_source(
                project,
                clip.id,
                range.first_source_time,
                range.last_source_time + one_source_frame,
            )
            .ok()??;
            Some(UnsureRangeView {
                start_ticks: start.ticks(),
                end_ticks: end.ticks(),
                confidence: match range.confidence {
                    TrackingConfidence::Lost => ConfidenceView::Lost,
                    TrackingConfidence::Uncertain | TrackingConfidence::Confident => {
                        ConfidenceView::Uncertain
                    }
                },
                frames_never_analysed: FramesNeverAnalysedView::in_range(
                    &part_shown(range),
                    never_analysed,
                ),
            })
        })
        .collect()
}

fn first_color_adjustment_of(clip: &Clip) -> Option<ColorAdjustmentView> {
    clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::ColorAdjustment(adjustment) => Some(ColorAdjustmentView {
            effect_id: effect.id,
            is_enabled: effect.is_enabled,
            exposure: adjustment.exposure_in_stops,
            contrast: adjustment.contrast_multiplier,
            saturation: adjustment.saturation_multiplier,
            temperature: adjustment.temperature_shift,
            tint: adjustment.tint_shift,
            hue: adjustment.hue_shift_in_degrees,
            highlights: adjustment.highlights_shift,
            shadows: adjustment.shadows_shift,
        }),
        EffectKind::ColorLut(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::Stabilization(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => None,
    })
}

fn background_fill_view_of(fill: BackgroundFill) -> BackgroundFillView {
    match fill {
        BackgroundFill::BlurredCopy { blur_strength } => BackgroundFillView {
            kind: BackgroundFillKindChoice::BlurredCopy,
            blur_strength: Some(blur_strength),
            color: None,
        },
        BackgroundFill::Color { color } => BackgroundFillView {
            kind: BackgroundFillKindChoice::Color,
            blur_strength: None,
            color: Some(rgb_hex_of(color)),
        },
    }
}

/// `#RRGGBB`: the colour without its transparency, as colour fields take it.
fn rgb_hex_of(color: kadr_core::color::Color) -> String {
    format!("#{:02X}{:02X}{:02X}", color.red, color.green, color.blue)
}

fn chroma_key_of(clip: &Clip) -> Option<ChromaKeyView> {
    clip.effects.iter().find_map(|effect| match effect.kind {
        EffectKind::ChromaKey(chroma_key) => Some(ChromaKeyView {
            effect_id: effect.id,
            is_enabled: effect.is_enabled,
            key_color: rgb_hex_of(chroma_key.key_color),
            similarity: chroma_key.similarity,
            softness: chroma_key.softness,
            spill_suppression: chroma_key.spill_suppression,
        }),
        _ => None,
    })
}

fn first_color_lut_of(clip: &Clip, files: &KnownFiles) -> Option<ColorLutView> {
    clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::ColorLut(color_lut) => Some(ColorLutView {
            effect_id: effect.id,
            is_enabled: effect.is_enabled,
            file_path: color_lut.file_path.display().to_string(),
            file_name: color_lut.file_path.file_name().map_or_else(
                || color_lut.file_path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
            strength: color_lut.strength_fraction,
            is_missing: !files.state_of(&color_lut.file_path).is_file,
        }),
        EffectKind::ColorAdjustment(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::Stabilization(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => None,
    })
}

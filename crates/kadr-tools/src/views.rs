//! How the project is described to Claude: plain JSON in seconds and pixels.
//!
//! Kadr stores exact ticks and positions measured from the canvas centre; Claude
//! gets seconds (rounded to the microsecond) and **canvas pixels with the origin
//! at the top-left corner**, x to the right and y down, the same convention as
//! picture coordinates.

use kadr_core::animation::{AnimatedValue, Interpolation};
use kadr_core::clip::{
    AnimatableProperty, Clip, ClipContent, MediaSegment, PlaybackDirection, TextAlignment,
    TextStyle,
};
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::effect::{BlurShape, BlurStyle, Effect, EffectKind};
use kadr_core::media_asset::{MediaAsset, MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::speed_ramp::SpeedRamp;
use kadr_core::text_animation::{TextAnimation, TextAnimationStyle, TextLoopAnimation};
use kadr_core::text_style::{LetterCase, TextBackground, TextGlow, TextOutline, TextShadow};
use kadr_core::time::FrameRate;
use kadr_core::timeline::{Track, TrackKind};
use kadr_core::transition::{SlideDirection, Transition, TransitionStyle, ZoomDirection};
use kadr_engine::fonts::font_face_support;
use kadr_engine::tracked_blur_frame_counts;
use serde::Serialize;

use crate::time_input::{seconds_in, seconds_of};
use crate::tools::sound_effect_tools::{sound_effect_name, sound_effect_settings};

/// A media file, imported or only probed.
#[derive(Debug, Serialize)]
pub(crate) struct MediaView {
    /// Present once imported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) media_id: Option<u64>,
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    pub(crate) file_path: String,
    /// Absent for still images, which can last any time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) duration_in_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) width_in_pixels: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) height_in_pixels: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) frames_per_second: Option<f64>,
    pub(crate) has_sound: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) used_by_clip_ids: Option<Vec<u64>>,
}

impl MediaView {
    /// Describes a file that is not imported yet.
    pub(crate) fn of_description(description: &MediaAssetDescription) -> Self {
        Self {
            media_id: None,
            name: description.display_name.clone(),
            kind: media_kind_name(description.kind),
            file_path: description.file_path.display().to_string(),
            duration_in_seconds: description.duration.map(seconds_in),
            width_in_pixels: description.picture_size.map(|size| size.width_in_pixels),
            height_in_pixels: description.picture_size.map(|size| size.height_in_pixels),
            frames_per_second: description.frame_rate.map(rounded_frames_per_second),
            has_sound: description.has_audio(),
            used_by_clip_ids: None,
        }
    }

    /// Describes an imported file, with the clips that show it.
    pub(crate) fn of_asset(project: &Project, media_asset: &MediaAsset) -> Self {
        let used_by_clip_ids = project
            .clips_using_media_asset(media_asset.id)
            .into_iter()
            .map(|clip_id| clip_id.raw())
            .collect();
        Self {
            media_id: Some(media_asset.id.raw()),
            used_by_clip_ids: Some(used_by_clip_ids),
            ..Self::of_description(&media_asset.description)
        }
    }
}

/// The name of a media kind for Claude.
pub(crate) fn media_kind_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Video => "video",
        MediaKind::Audio => "audio",
        MediaKind::Image => "image",
    }
}

/// The name of a track kind for Claude.
pub(crate) fn track_kind_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "video",
        TrackKind::Audio => "audio",
        TrackKind::Subtitle => "subtitle",
    }
}

/// Frames per second, rounded to three decimals (29.97 rather than 29.97002997).
fn rounded_frames_per_second(frame_rate: FrameRate) -> f64 {
    (frame_rate.as_frames_per_second() * 1000.0).round() / 1000.0
}

/// The project settings.
#[derive(Debug, Serialize)]
pub(crate) struct SettingsView {
    pub(crate) width_in_pixels: u32,
    pub(crate) height_in_pixels: u32,
    pub(crate) orientation: &'static str,
    pub(crate) frames_per_second: f64,
    pub(crate) audio_sample_rate_in_hertz: u32,
    pub(crate) background_color: String,
}

impl SettingsView {
    pub(crate) fn of(settings: &ProjectSettings) -> Self {
        let PictureSize {
            width_in_pixels,
            height_in_pixels,
        } = settings.canvas_size;
        let orientation = match width_in_pixels.cmp(&height_in_pixels) {
            std::cmp::Ordering::Greater => "landscape",
            std::cmp::Ordering::Less => "vertical",
            std::cmp::Ordering::Equal => "square",
        };
        Self {
            width_in_pixels,
            height_in_pixels,
            orientation,
            frames_per_second: rounded_frames_per_second(settings.frame_rate),
            audio_sample_rate_in_hertz: settings.audio_sample_rate_in_hertz,
            background_color: settings.background_color.to_hex(),
        }
    }
}

/// A track with a short line per clip.
#[derive(Debug, Serialize)]
pub(crate) struct TrackView {
    pub(crate) track_id: u64,
    pub(crate) kind: &'static str,
    pub(crate) name: String,
    /// 0 is the bottom track; for video, higher tracks are drawn on top.
    pub(crate) position_from_bottom: usize,
    pub(crate) is_muted: bool,
    pub(crate) is_hidden: bool,
    /// Empty for subtitle tracks, which can hold hundreds of cues: see `subtitles`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) clips: Vec<ClipSummaryView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) subtitles: Option<SubtitleTrackSummaryView>,
}

/// A subtitle track in the timeline overview: its cues are listed by
/// `list_subtitles`.
#[derive(Debug, Serialize)]
pub(crate) struct SubtitleTrackSummaryView {
    pub(crate) cue_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) first_cue_start_in_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_cue_end_in_seconds: Option<f64>,
    pub(crate) see_the_cues_with: &'static str,
}

impl TrackView {
    pub(crate) fn of(project: &Project, track: &Track, position_from_bottom: usize) -> Self {
        let is_subtitle_track = track.kind == TrackKind::Subtitle;
        let clips = if is_subtitle_track {
            Vec::new()
        } else {
            track
                .clips()
                .iter()
                .map(|clip| ClipSummaryView::of(project, clip))
                .collect()
        };
        let subtitles = is_subtitle_track.then(|| SubtitleTrackSummaryView {
            cue_count: track.clips().len(),
            first_cue_start_in_seconds: track
                .clips()
                .first()
                .map(|clip| seconds_of(clip.timeline_start)),
            last_cue_end_in_seconds: track
                .clips()
                .last()
                .map(|clip| seconds_of(clip.timeline_end())),
            see_the_cues_with: "list_subtitles",
        });
        Self {
            track_id: track.id.raw(),
            kind: track_kind_name(track.kind),
            name: track.name.clone(),
            position_from_bottom,
            is_muted: track.is_muted,
            is_hidden: track.is_hidden,
            clips,
            subtitles,
        }
    }
}

/// The essentials of a clip, for the timeline overview.
#[derive(Debug, Serialize)]
pub(crate) struct ClipSummaryView {
    pub(crate) clip_id: u64,
    pub(crate) kind: &'static str,
    /// The media file name, or the words of a text.
    pub(crate) shows: String,
    pub(crate) timeline_start_in_seconds: f64,
    pub(crate) timeline_end_in_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) media_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_start_in_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_end_in_seconds: Option<f64>,
    /// One speed from start to end; absent for a clip with a speed curve.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) speed: Option<f64>,
    /// "backwards" or "backwards_without_sound", absent when it plays forwards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) direction: Option<&'static str>,
    /// The speed changing along the clip (set_speed_curve).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) speed_curve: Option<SpeedCurveView>,
    /// Set when the clip's sound rises and falls with its speed, like a tape
    /// (`set_clip_speed`'s `keeps_pitch: false`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) pitch_follows_speed: bool,
    /// How many beat markers (`detect_beats`) the clip plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) beat_count: Option<usize>,
    /// The moment of its video a freeze frame holds, in the file's time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) holds_source_time_in_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) effects: Vec<&'static str>,
    /// The transition over the clip's first moments (at a cut: from the clip before).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) start_transition: Option<TransitionView>,
    /// The transition over the clip's last moments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) end_transition: Option<TransitionView>,
    /// How a text appears, over its first moments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) entry_animation: Option<TextAnimationView>,
    /// What a text does again and again in between.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) loop_animation: Option<TextLoopView>,
    /// How a text disappears, over its last moments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) exit_animation: Option<TextAnimationView>,
}

/// A clip's speed curve, in the words of `set_speed_curve`.
#[derive(Debug, Serialize)]
pub(crate) struct SpeedCurveView {
    pub(crate) slowest_speed: f64,
    pub(crate) fastest_speed: f64,
    /// Its points inside the clip, with one at each end (get_clip only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) points: Vec<SpeedPointView>,
}

/// One point of a speed curve.
#[derive(Debug, Serialize)]
pub(crate) struct SpeedPointView {
    /// From 0 (the clip's start) to 1 (its end).
    position: f64,
    time_in_clip_in_seconds: f64,
    speed: f64,
    /// How the speed goes to the next point.
    curve: &'static str,
}

impl SpeedCurveView {
    /// The speeds `ramp` goes through, without its points.
    fn summary_of(ramp: &SpeedRamp) -> Self {
        let (slowest, fastest) = ramp.speed_range();
        Self {
            slowest_speed: rounded_speed(slowest),
            fastest_speed: rounded_speed(fastest),
            points: Vec::new(),
        }
    }

    /// The points of `ramp` inside the clip.
    fn points_of(ramp: &SpeedRamp) -> Vec<SpeedPointView> {
        let duration_in_ticks = ramp.timeline_duration.ticks().max(1) as f64;
        ramp.keyframes_in_clip()
            .iter()
            .map(|keyframe| SpeedPointView {
                position: (keyframe.time_offset.ticks() as f64 / duration_in_ticks * 10_000.0)
                    .round()
                    / 10_000.0,
                time_in_clip_in_seconds: seconds_in(keyframe.time_offset),
                speed: rounded_speed(keyframe.speed.as_multiplier()),
                curve: keyframe.interpolation_to_next.name(),
            })
            .collect()
    }
}

/// A speed rounded to the thousandth, as speeds are stored.
fn rounded_speed(speed: f64) -> f64 {
    (speed * 1_000.0).round() / 1_000.0
}

/// How a clip plays, in the words of `set_clip_direction`, or `None` forwards.
fn direction_name(segment: &MediaSegment) -> Option<&'static str> {
    match segment.direction {
        PlaybackDirection::Forward => None,
        PlaybackDirection::Reversed => Some("backwards"),
        PlaybackDirection::ReversedWithoutSound => Some("backwards_without_sound"),
    }
}

/// How a text appears or disappears, in the words of `add_text` and `edit_text`.
#[derive(Debug, Serialize)]
pub(crate) struct TextAnimationView {
    /// "fade", "slide", "rise_by_letter"…
    pub(crate) style: &'static str,
    /// "up", "down", "left" or "right" for slides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) direction: Option<&'static str>,
    pub(crate) duration_in_seconds: f64,
}

impl TextAnimationView {
    pub(crate) fn of(animation: TextAnimation) -> Self {
        let direction = match animation.style {
            TextAnimationStyle::Slide { direction } => Some(slide_direction_name(direction)),
            _ => None,
        };
        Self {
            style: animation.style.id(),
            direction,
            duration_in_seconds: seconds_in(animation.duration),
        }
    }
}

/// What a text does while it stays, in the words of `add_text` and `edit_text`.
#[derive(Debug, Serialize)]
pub(crate) struct TextLoopView {
    /// "pulse", "wave", "rainbow"…
    pub(crate) style: &'static str,
    pub(crate) period_in_seconds: f64,
}

impl TextLoopView {
    pub(crate) fn of(looping: TextLoopAnimation) -> Self {
        Self {
            style: looping.style.id(),
            period_in_seconds: seconds_in(looping.period),
        }
    }
}

/// "left", "right", "up" or "down".
fn slide_direction_name(direction: SlideDirection) -> &'static str {
    match direction {
        SlideDirection::Left => "left",
        SlideDirection::Right => "right",
        SlideDirection::Up => "up",
        SlideDirection::Down => "down",
    }
}

/// A transition at one clip edge.
#[derive(Debug, Serialize)]
pub(crate) struct TransitionView {
    /// "fade", "slide" or "zoom".
    pub(crate) style: &'static str,
    /// "left", "right", "up", "down" for slides; "in", "out" for zooms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) direction: Option<&'static str>,
    pub(crate) duration_in_seconds: f64,
}

impl TransitionView {
    pub(crate) fn of(transition: Transition) -> Self {
        let direction = match transition.style {
            TransitionStyle::Fade => None,
            TransitionStyle::Slide { direction } => Some(slide_direction_name(direction)),
            TransitionStyle::Zoom { direction } => Some(match direction {
                ZoomDirection::In => "in",
                ZoomDirection::Out => "out",
            }),
        };
        Self {
            style: transition.style.display_name(),
            direction,
            duration_in_seconds: seconds_in(transition.duration),
        }
    }
}

impl ClipSummaryView {
    pub(crate) fn of(project: &Project, clip: &Clip) -> Self {
        let mut summary = Self {
            clip_id: clip.id.raw(),
            kind: clip_kind_name(project, clip),
            shows: String::new(),
            timeline_start_in_seconds: seconds_of(clip.timeline_start),
            timeline_end_in_seconds: seconds_of(clip.timeline_end()),
            media_id: None,
            source_start_in_seconds: None,
            source_end_in_seconds: None,
            speed: None,
            direction: None,
            speed_curve: None,
            pitch_follows_speed: false,
            beat_count: clip
                .beat_markers
                .as_ref()
                .map(|_| crate::tools::beat_tools::beats_played_by(clip).len()),
            holds_source_time_in_seconds: None,
            effects: clip
                .effects
                .iter()
                .map(|effect| effect.kind.display_name())
                .collect(),
            start_transition: clip.entry_transition.map(TransitionView::of),
            end_transition: clip.exit_transition.map(TransitionView::of),
            entry_animation: None,
            loop_animation: None,
            exit_animation: None,
        };
        match &clip.content {
            ClipContent::Media(segment) => {
                summary.shows = project
                    .media_asset(segment.media_asset_id)
                    .map(|asset| asset.description.display_name.clone())
                    .unwrap_or_default();
                summary.media_id = Some(segment.media_asset_id.raw());
                summary.source_start_in_seconds = Some(seconds_of(segment.source_start));
                summary.source_end_in_seconds = Some(seconds_of(segment.source_end));
                summary.speed = segment
                    .has_constant_speed()
                    .then(|| segment.speed.as_multiplier());
                summary.direction = direction_name(segment);
                summary.speed_curve = segment.speed_ramp.as_ref().map(SpeedCurveView::summary_of);
                summary.pitch_follows_speed = segment.pitch_follows_speed();
            }
            ClipContent::FrozenFrame(frozen_frame) => {
                summary.shows = project
                    .media_asset(frozen_frame.media_asset_id)
                    .map(|asset| asset.description.display_name.clone())
                    .unwrap_or_default();
                summary.media_id = Some(frozen_frame.media_asset_id.raw());
                summary.holds_source_time_in_seconds = Some(seconds_of(frozen_frame.source_time));
            }
            ClipContent::Text(text_content) => {
                summary.shows = text_content.text.clone();
                summary.entry_animation = text_content.entry_animation.map(TextAnimationView::of);
                summary.loop_animation = text_content.loop_animation.map(TextLoopView::of);
                summary.exit_animation = text_content.exit_animation.map(TextAnimationView::of);
            }
            ClipContent::Subtitle(cue) => summary.shows = cue.text.clone(),
        }
        summary
    }
}

/// "video", "audio", "image", "freeze_frame", "text" or "subtitle". A video on
/// an audio track (its sound, extracted) is "audio": only its sound plays.
pub(crate) fn clip_kind_name(project: &Project, clip: &Clip) -> &'static str {
    match &clip.content {
        ClipContent::Text(_) => "text",
        ClipContent::Subtitle(_) => "subtitle",
        ClipContent::FrozenFrame(_) => "freeze_frame",
        ClipContent::Media(_) if is_on_an_audio_track(project, clip) => "audio",
        ClipContent::Media(segment) => project
            .media_asset(segment.media_asset_id)
            .map_or("video", |asset| media_kind_name(asset.description.kind)),
    }
}

fn is_on_an_audio_track(project: &Project, clip: &Clip) -> bool {
    project
        .require_clip(clip.id)
        .is_ok_and(|(track, _)| track.kind == TrackKind::Audio)
}

/// Everything about one clip.
#[derive(Debug, Serialize)]
pub(crate) struct ClipView {
    #[serde(flatten)]
    pub(crate) summary: ClipSummaryView,
    pub(crate) track_id: u64,
    pub(crate) duration_in_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) text_style: Option<TextStyleView>,
    /// Null when animated (see `animations`).
    pub(crate) volume: Option<f32>,
    /// Left out when the clip's sound does not fade.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sound_fades: Option<SoundFadesView>,
    /// The beat markers found by `detect_beats`, in short (`get_beats` lists
    /// them).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) beats: Option<BeatsSummaryView>,
    /// Null when animated (see `animations`).
    pub(crate) opacity: Option<f32>,
    pub(crate) transform: TransformView,
    /// How the clip's colours combine with what is below (see
    /// `set_blend_mode`); left out when normal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) blend_mode: Option<&'static str>,
    /// What fills the canvas behind the clip (see `set_background_fill`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) background_fill: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) animations: Vec<AnimationView>,
    #[serde(rename = "effects")]
    pub(crate) effect_details: Vec<EffectView>,
}

/// `value` as the shortest decimal that reads back as it (0.6, not the
/// 0.6000000238418579 a plain widening to `f64` shows), for settings stored
/// as `f32` and answered through `serde_json::json!`.
fn shortest_decimal(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// A clip's background fill, as Claude reads and gives it.
pub(crate) fn background_fill_view(fill: BackgroundFill) -> serde_json::Value {
    match fill {
        BackgroundFill::BlurredCopy { blur_strength } => serde_json::json!({
            "kind": "blurred_copy",
            "blur_strength": shortest_decimal(blur_strength),
        }),
        BackgroundFill::Color { color } => serde_json::json!({
            "kind": "color",
            "color": color.to_hex(),
        }),
    }
}

impl ClipView {
    pub(crate) fn of(project: &Project, track: &Track, clip: &Clip) -> Self {
        let mut summary = ClipSummaryView::of(project, clip);
        summary.effects = Vec::new();
        if let (Some(curve), ClipContent::Media(segment)) =
            (&mut summary.speed_curve, &clip.content)
            && let Some(ramp) = &segment.speed_ramp
        {
            curve.points = SpeedCurveView::points_of(ramp);
        }
        let text_style = match &clip.content {
            ClipContent::Text(text_content) => {
                Some(TextStyleView::of(&text_content.style).with_font_faces())
            }
            ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => None,
        };
        Self {
            summary,
            track_id: track.id.raw(),
            duration_in_seconds: seconds_in(clip.timeline_duration()),
            text_style,
            volume: constant_or_none(&clip.volume_multiplier),
            sound_fades: (!clip.sound_fades.is_none()).then(|| SoundFadesView {
                fade_in_seconds: seconds_in(clip.sound_fades.fade_in),
                fade_out_seconds: seconds_in(clip.sound_fades.fade_out),
            }),
            beats: clip.beat_markers.as_ref().map(|markers| BeatsSummaryView {
                tempo_bpm: crate::tools::beat_tools::tempo_as_played(clip),
                beat_count: crate::tools::beat_tools::beats_played_by(clip).len(),
                analysed_from_second_of_the_file: seconds_of(markers.analysed_source_start),
                analysed_to_second_of_the_file: seconds_of(markers.analysed_source_end),
            }),
            opacity: constant_or_none(&clip.opacity),
            transform: TransformView::of(project.settings(), clip),
            blend_mode: (clip.blend_mode != BlendMode::Normal).then(|| clip.blend_mode.name()),
            background_fill: clip.background_fill.map(background_fill_view),
            animations: animations_of(project.settings(), clip),
            effect_details: clip
                .effects
                .iter()
                .map(|effect| EffectView::of(project, clip, effect))
                .collect(),
        }
    }
}

/// A clip's beat markers, in short.
#[derive(Debug, Serialize)]
pub(crate) struct BeatsSummaryView {
    /// The tempo as the clip plays it, in beats per minute; left out when the
    /// sound has no steady tempo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tempo_bpm: Option<f64>,
    /// How many beats the clip plays.
    pub(crate) beat_count: usize,
    pub(crate) analysed_from_second_of_the_file: f64,
    pub(crate) analysed_to_second_of_the_file: f64,
}

/// How a clip's sound fades in and out (`set_sound_fades`).
#[derive(Debug, Serialize)]
pub(crate) struct SoundFadesView {
    pub(crate) fade_in_seconds: f64,
    pub(crate) fade_out_seconds: f64,
}

/// A title's style, for Claude: the same names as `add_text`'s parameters.
#[derive(Debug, Serialize)]
pub(crate) struct TextStyleView {
    pub(crate) font_family: String,
    pub(crate) font_size_in_pixels: f32,
    pub(crate) color: String,
    pub(crate) alignment: &'static str,
    bold: bool,
    italic: bool,
    underline: bool,
    case: &'static str,
    letter_spacing_in_pixels: f32,
    line_spacing: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    outline: Option<OutlineView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shadow: Option<ShadowView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    glow: Option<GlowView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<BackgroundView>,
    /// How bold is drawn, when it is on: the font's face or thickened letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    bold_drawn_with: Option<&'static str>,
    /// How italic is drawn, when it is on: the font's face or slanted letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    italic_drawn_with: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    font_note: Option<String>,
}

impl TextStyleView {
    /// The style's settings.
    pub(crate) fn of(style: &TextStyle) -> Self {
        Self {
            font_family: style.font_family.clone(),
            font_size_in_pixels: style.font_size_in_pixels,
            color: style.color.to_hex(),
            alignment: alignment_name(style.alignment),
            bold: style.is_bold,
            italic: style.is_italic,
            underline: style.is_underlined,
            case: letter_case_name(style.letter_case),
            letter_spacing_in_pixels: style.letter_spacing_in_pixels,
            line_spacing: style.line_spacing,
            outline: style.outline.map(OutlineView::of),
            shadow: style.shadow.map(ShadowView::of),
            glow: style.glow.map(GlowView::of),
            background: style.background.map(BackgroundView::of),
            bold_drawn_with: None,
            italic_drawn_with: None,
            font_note: None,
        }
    }

    /// With how the computer's fonts draw bold and italic, and a note when
    /// the font is not installed.
    pub(crate) fn with_font_faces(mut self) -> Self {
        let faces = font_face_support(&self.font_family);
        if !faces.is_installed {
            self.font_note = Some(format!(
                "\"{}\" is not installed on this computer: the text is drawn with another font",
                self.font_family
            ));
        }
        if self.bold {
            self.bold_drawn_with = Some(if faces.has_bold_face {
                "the font's bold face"
            } else {
                "thickened letters: the font has no bold face"
            });
        }
        if self.italic {
            self.italic_drawn_with = Some(if faces.has_italic_face {
                "the font's italic face"
            } else {
                "slanted letters: the font has no italic face"
            });
        }
        self
    }
}

/// The name of a letter case for Claude, as `add_text` takes it.
pub(crate) fn letter_case_name(letter_case: LetterCase) -> &'static str {
    match letter_case {
        LetterCase::AsTyped => "as_typed",
        LetterCase::Uppercase => "uppercase",
        LetterCase::Lowercase => "lowercase",
        LetterCase::TitleCase => "title_case",
    }
}

#[derive(Debug, Serialize)]
struct OutlineView {
    color: String,
    width_in_pixels: f32,
}

impl OutlineView {
    fn of(outline: TextOutline) -> Self {
        Self {
            color: outline.color.to_hex(),
            width_in_pixels: outline.width_in_pixels,
        }
    }
}

/// A shadow, for Claude (titles and subtitle tracks).
#[derive(Debug, Serialize)]
pub(crate) struct ShadowView {
    color: String,
    offset_x_in_pixels: f32,
    offset_y_in_pixels: f32,
    softness_in_pixels: f32,
}

impl ShadowView {
    pub(crate) fn of(shadow: TextShadow) -> Self {
        Self {
            color: shadow.color.to_hex(),
            offset_x_in_pixels: shadow.offset_x_in_pixels,
            offset_y_in_pixels: shadow.offset_y_in_pixels,
            softness_in_pixels: shadow.softness_in_pixels,
        }
    }
}

/// A glow, for Claude (titles and subtitle tracks).
#[derive(Debug, Serialize)]
pub(crate) struct GlowView {
    color: String,
    radius_in_pixels: f32,
    strength: f32,
}

impl GlowView {
    pub(crate) fn of(glow: TextGlow) -> Self {
        Self {
            color: glow.color.to_hex(),
            radius_in_pixels: glow.radius_in_pixels,
            strength: glow.strength,
        }
    }
}

#[derive(Debug, Serialize)]
struct BackgroundView {
    color: String,
    padding_in_pixels: f32,
    corner_radius_in_pixels: f32,
}

impl BackgroundView {
    fn of(background: TextBackground) -> Self {
        Self {
            color: background.color.to_hex(),
            padding_in_pixels: background.padding_in_pixels,
            corner_radius_in_pixels: background.corner_radius_in_pixels,
        }
    }
}

/// The name of an alignment for Claude.
pub(crate) fn alignment_name(alignment: TextAlignment) -> &'static str {
    match alignment {
        TextAlignment::Left => "left",
        TextAlignment::Center => "center",
        TextAlignment::Right => "right",
    }
}

/// Where the clip sits on the canvas. Values are null when animated.
#[derive(Debug, Serialize)]
pub(crate) struct TransformView {
    /// Canvas pixels from the left edge to the clip's centre.
    pub(crate) center_x_in_pixels: Option<f32>,
    /// Canvas pixels from the top edge to the clip's centre.
    pub(crate) center_y_in_pixels: Option<f32>,
    /// 1 = the picture fits inside the canvas.
    pub(crate) scale: Option<f32>,
    pub(crate) rotation_in_degrees: Option<f32>,
    pub(crate) crop_left: f32,
    pub(crate) crop_top: f32,
    pub(crate) crop_right: f32,
    pub(crate) crop_bottom: f32,
    /// Mirrored left to right (its crop and blurs follow the picture).
    pub(crate) flipped_horizontally: bool,
    /// Mirrored top to bottom.
    pub(crate) flipped_vertically: bool,
}

impl TransformView {
    fn of(settings: &ProjectSettings, clip: &Clip) -> Self {
        let transform = &clip.transform;
        let canvas_center_x = settings.canvas_size.width_in_pixels as f32 / 2.0;
        let canvas_center_y = settings.canvas_size.height_in_pixels as f32 / 2.0;
        Self {
            center_x_in_pixels: constant_or_none(&transform.position_x_in_pixels)
                .map(|offset| canvas_center_x + offset),
            center_y_in_pixels: constant_or_none(&transform.position_y_in_pixels)
                .map(|offset| canvas_center_y + offset),
            scale: constant_or_none(&transform.scale_factor),
            rotation_in_degrees: constant_or_none(&transform.rotation_in_degrees),
            crop_left: transform.crop.left_fraction,
            crop_top: transform.crop.top_fraction,
            crop_right: transform.crop.right_fraction,
            crop_bottom: transform.crop.bottom_fraction,
            flipped_horizontally: transform.is_flipped_horizontally,
            flipped_vertically: transform.is_flipped_vertically,
        }
    }
}

/// The value of a property that is not animated.
fn constant_or_none(value: &AnimatedValue) -> Option<f32> {
    (!value.is_animated()).then_some(value.constant_value)
}

/// The keyframes of one animated property.
#[derive(Debug, Serialize)]
pub(crate) struct AnimationView {
    pub(crate) property: &'static str,
    pub(crate) keyframes: Vec<KeyframeView>,
}

#[derive(Debug, Serialize)]
pub(crate) struct KeyframeView {
    /// Measured from the start of the clip.
    pub(crate) time_in_clip_in_seconds: f64,
    /// In the unit of the tool parameter of the same name (canvas pixels from the
    /// top-left corner for positions).
    pub(crate) value: f32,
    /// How the value travels to the next keyframe (see `set_keyframes`).
    pub(crate) curve: &'static str,
    /// `[x1, y1, x2, y2]` when `curve` is `"bezier"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) bezier_handles: Option<[f32; 4]>,
}

pub(crate) fn animations_of(settings: &ProjectSettings, clip: &Clip) -> Vec<AnimationView> {
    AnimatableProperty::ALL
        .into_iter()
        .filter(|property| clip.animated_property(*property).is_animated())
        .map(|property| AnimationView {
            property: property_name(property),
            keyframes: clip
                .animated_property(property)
                .keyframes()
                .iter()
                .map(|keyframe| KeyframeView {
                    time_in_clip_in_seconds: seconds_in(keyframe.time_offset),
                    value: value_shown_to_claude(settings, property, keyframe.value),
                    curve: curve_name(keyframe.interpolation_to_next),
                    bezier_handles: bezier_handles_of(keyframe.interpolation_to_next),
                })
                .collect(),
        })
        .collect()
}

/// The name of a keyframe curve in tool parameters and answers.
pub(crate) fn curve_name(interpolation: Interpolation) -> &'static str {
    match interpolation {
        Interpolation::Linear => "linear",
        Interpolation::EaseIn => "ease_in",
        Interpolation::EaseOut => "ease_out",
        Interpolation::EaseInOut => "ease_in_out",
        Interpolation::Hold => "hold",
        Interpolation::CubicBezier(_) => "bezier",
    }
}

/// `[x1, y1, x2, y2]` of a Bézier curve, as in CSS `cubic-bezier()`.
fn bezier_handles_of(interpolation: Interpolation) -> Option<[f32; 4]> {
    match interpolation {
        Interpolation::CubicBezier(curve) => Some([
            curve.start_handle.time_fraction,
            curve.start_handle.progress_fraction,
            curve.end_handle.time_fraction,
            curve.end_handle.progress_fraction,
        ]),
        _ => None,
    }
}

/// How far Claude's value of `property` is from Kadr's: positions are shown from
/// the canvas's top-left corner, but stored from its centre.
pub(crate) fn claude_value_offset(settings: &ProjectSettings, property: AnimatableProperty) -> f32 {
    match property {
        AnimatableProperty::PositionX => settings.canvas_size.width_in_pixels as f32 / 2.0,
        AnimatableProperty::PositionY => settings.canvas_size.height_in_pixels as f32 / 2.0,
        AnimatableProperty::Volume
        | AnimatableProperty::Opacity
        | AnimatableProperty::Scale
        | AnimatableProperty::Rotation => 0.0,
    }
}

/// A stored value of `property`, in the unit Claude uses.
fn value_shown_to_claude(
    settings: &ProjectSettings,
    property: AnimatableProperty,
    value: f32,
) -> f32 {
    value + claude_value_offset(settings, property)
}

/// The property name used in tool parameters.
pub(crate) fn property_name(property: AnimatableProperty) -> &'static str {
    match property {
        AnimatableProperty::Volume => "volume",
        AnimatableProperty::Opacity => "opacity",
        AnimatableProperty::PositionX => "center_x_in_pixels",
        AnimatableProperty::PositionY => "center_y_in_pixels",
        AnimatableProperty::Scale => "scale",
        AnimatableProperty::Rotation => "rotation_in_degrees",
    }
}

/// One effect of a clip.
#[derive(Debug, Serialize)]
pub(crate) struct EffectView {
    pub(crate) effect_id: u64,
    #[serde(rename = "type")]
    pub(crate) effect_type: &'static str,
    pub(crate) is_enabled: bool,
    #[serde(flatten)]
    pub(crate) settings: serde_json::Value,
}

/// How much a stabilisation enlarges the picture, in percent, to the tenth.
pub(crate) fn zoom_in_percent(zoom_factor: f32) -> f64 {
    ((f64::from(zoom_factor) - 1.0) * 1000.0).round() / 10.0
}

impl EffectView {
    /// `effect`, one of `clip`'s effects in `project`.
    pub(crate) fn of(project: &Project, clip: &Clip, effect: &Effect) -> Self {
        let (effect_type, settings) = match &effect.kind {
            EffectKind::ColorAdjustment(adjustment) => (
                "color_adjustment",
                serde_json::json!({
                    "exposure_in_stops": shortest_decimal(adjustment.exposure_in_stops),
                    "contrast": shortest_decimal(adjustment.contrast_multiplier),
                    "highlights": shortest_decimal(adjustment.highlights_shift),
                    "shadows": shortest_decimal(adjustment.shadows_shift),
                    "saturation": shortest_decimal(adjustment.saturation_multiplier),
                    "hue_in_degrees": shortest_decimal(adjustment.hue_shift_in_degrees),
                    "temperature": shortest_decimal(adjustment.temperature_shift),
                    "tint": shortest_decimal(adjustment.tint_shift),
                }),
            ),
            EffectKind::ChromaKey(chroma_key) => (
                "chroma_key",
                serde_json::json!({
                    "key_color": chroma_key.key_color.to_hex(),
                    "similarity": shortest_decimal(chroma_key.similarity),
                    "softness": shortest_decimal(chroma_key.softness),
                    "spill_suppression": shortest_decimal(chroma_key.spill_suppression),
                }),
            ),
            EffectKind::Sharpen(sharpen) => (
                "sharpening",
                serde_json::json!({ "amount": shortest_decimal(sharpen.amount) }),
            ),
            EffectKind::Vignette(vignette) => (
                "vignette",
                serde_json::json!({
                    "amount": shortest_decimal(vignette.amount),
                    "softness": shortest_decimal(vignette.softness),
                }),
            ),
            EffectKind::ColorLut(color_lut) => (
                "color_lut",
                serde_json::json!({
                    "lut_file_path": color_lut.file_path.display().to_string(),
                    "strength": shortest_decimal(color_lut.strength_fraction),
                }),
            ),
            EffectKind::TrackedBlur(tracked_blur) => {
                // Frames the clip shows, counted as get_blur_status lists its
                // ranges to check: frames never analysed are lost.
                let frame_counts = tracked_blur_frame_counts(project, clip.id, tracked_blur);
                (
                    "tracked_blur",
                    serde_json::json!({
                        "style": blur_style_name(tracked_blur.style),
                        "shape": match tracked_blur.shape {
                            BlurShape::Rectangle => "rectangle",
                            BlurShape::Ellipse => "ellipse",
                        },
                        "margin_in_percent": tracked_blur.margin_in_percent,
                        "tracked_frame_count": frame_counts.analysed,
                        "uncertain_frame_count": frame_counts.uncertain,
                        "lost_frame_count": frame_counts.lost,
                    }),
                )
            }
            EffectKind::Stabilization(stabilization) => {
                let (first_time, last_time) = stabilization.analysed_range();
                (
                    "stabilization",
                    serde_json::json!({
                        "smoothing_in_seconds": stabilization.smoothing_in_seconds,
                        "zoom_in_percent": zoom_in_percent(stabilization.zoom_factor),
                        "analysed_from_second_of_the_file": seconds_of(first_time),
                        "analysed_to_second_of_the_file": seconds_of(last_time),
                        "frames_not_followed": stabilization
                            .camera_path
                            .iter()
                            .skip(1)
                            .filter(|sample| !sample.motion_was_measured)
                            .count(),
                    }),
                )
            }
            EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => (
                sound_effect_name(&effect.kind).unwrap_or("sound_effect"),
                sound_effect_settings(&effect.kind).unwrap_or_default(),
            ),
        };
        Self {
            effect_id: effect.id.raw(),
            effect_type,
            is_enabled: effect.is_enabled,
            settings,
        }
    }
}

fn blur_style_name(style: BlurStyle) -> &'static str {
    match style {
        BlurStyle::GaussianBlur { .. } => "gaussian_blur",
        BlurStyle::Pixelate { .. } => "pixelate",
        BlurStyle::SolidFill { .. } => "solid_fill",
    }
}

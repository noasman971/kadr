//! Where a clip's source picture is on the canvas.
//!
//! Interfaces draw on top of the preview (a blur's box) and turn a pointer
//! position back into the source video's pixels, the coordinates a tracked blur
//! is stored in. [`clip_source_placement`] gives them the renderer's own mapping
//! for a clip at one moment, keyframe animations and the clip's own transition
//! (a slide or a zoom moves the picture) included, so what they draw sits exactly
//! on what the export shows.
//!
//! A clip's picture also shows past its cuts, under the transition of the clip
//! touching it (its "handles", decision record 0050): [`clip_source_time_shown_at`]
//! and [`timeline_range_showing_source`] turn timeline moments into moments of
//! its video and back, handles included, so a blur can be checked and corrected
//! there too. Where a handle goes past the end of the file, the renderer holds
//! its last frame (and its first frame before its beginning): the mapping holds
//! it too.
//!
//! A stabilised clip's picture moves inside its layer: the mapping includes the
//! correction of the frame shown, so boxes follow the steadied picture, and the
//! source time is the one the frame is decoded at (its camera path sample's).
//!
//! What an interface lines up with something else is the clip's **own** place, not
//! where a movement shows it at that moment: a floating title is centred when it
//! floats around the middle. [`ClipSourcePlacement::resting_bounds`] says it.
//!
//! A freeze frame shows one moment of its video wherever its track draws it,
//! handles included (decision record 0097).

use kadr_core::clip::{Clip, ClipContent, MediaSegment};
use kadr_core::error::EditError;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::Track;

use crate::export::clip_layers::{plan_clip_layer, plan_track_layers, timeline_range_showing};
use crate::export::frame_composer::held_inside_file;
use crate::region_tracking::source_range_shown;
use crate::stabilization::{applied_stabilization_of, stabilization_correction_at};

use kadr_render::LayerPlacement;
pub use kadr_render::SourceToCanvasMapping;

/// How a clip's source picture lands on the canvas at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipSourcePlacement {
    /// The size of the source picture, in pixels.
    pub picture_size: PictureSize,
    /// The moment of the source file shown.
    pub source_time: Timestamp,
    /// Source pixels to canvas pixels.
    pub mapping: SourceToCanvasMapping,
    /// The upright rectangle around the clip's own place on the canvas (left, top,
    /// right and bottom edges, in canvas pixels): its position, scale, rotation and
    /// crop at that moment, without the motion of a text animation or a transition,
    /// nor a stabilisation's correction, which all move the picture around it.
    pub resting_bounds: [f32; 4],
}

/// Where clip `clip_id`'s source picture is on the canvas at `timeline_time`.
///
/// `None` when the clip shows no source picture then: a title or a sound, a
/// moment outside the clip, or a clip its own crop or scale makes invisible.
///
/// # Errors
///
/// When the clip does not exist (the error lists the existing ones).
pub fn clip_source_placement(
    project: &Project,
    clip_id: ClipId,
    timeline_time: Timestamp,
) -> Result<Option<ClipSourcePlacement>, EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    let media_asset_id = match &clip.content {
        ClipContent::Media(segment) => segment.media_asset_id,
        ClipContent::FrozenFrame(frozen_frame) => frozen_frame.media_asset_id,
        ClipContent::Text(_) | ClipContent::Subtitle(_) => return Ok(None),
    };
    let Some(picture_size) = project
        .media_asset(media_asset_id)
        .and_then(|asset| asset.description.picture_size)
    else {
        return Ok(None);
    };
    let Some(source_time) = clip_source_time_shown_at(project, clip_id, timeline_time)? else {
        return Ok(None);
    };
    let canvas_size = project.settings().canvas_size;
    // The layer the renderer draws for it, transition included: inside the
    // clip its own, in its handles the one under the touching clip.
    let layer = if clip.contains_timeline_time(timeline_time) {
        plan_clip_layer(clip, timeline_time, canvas_size)
    } else {
        let (track, _) = project.require_clip(clip_id)?;
        let Some(layer) = plan_track_layers(track, timeline_time, canvas_size)
            .into_iter()
            .find(|layer| layer.clip.id == clip_id)
        else {
            return Ok(None);
        };
        layer
    };
    let mut placement = layer.placement();
    let source_time = match applied_stabilization_of(clip) {
        Some(stabilization) => {
            let frame_time = stabilization.frame_time_for(source_time);
            placement.source_correction =
                stabilization_correction_at(stabilization, frame_time, picture_size)
                    .source_correction;
            frame_time
        }
        None => source_time,
    };
    Ok(source_placement_of(
        &placement,
        &layer.resting_placement(),
        canvas_size,
        picture_size,
        source_time,
    ))
}

/// The placement of a picture drawn with `placement`, whose own place is
/// `resting_placement`; `None` when nothing of it shows.
fn source_placement_of(
    placement: &LayerPlacement,
    resting_placement: &LayerPlacement,
    canvas_size: PictureSize,
    picture_size: PictureSize,
    source_time: Timestamp,
) -> Option<ClipSourcePlacement> {
    let resting_mapping = resting_placement.source_to_canvas_mapping(canvas_size, picture_size)?;
    Some(ClipSourcePlacement {
        picture_size,
        source_time,
        mapping: placement.source_to_canvas_mapping(canvas_size, picture_size)?,
        resting_bounds: visible_bounds_on_canvas(&resting_mapping),
    })
}

/// The upright rectangle on the canvas around what `mapping` shows of its
/// source: left, top, right and bottom edges.
fn visible_bounds_on_canvas(mapping: &SourceToCanvasMapping) -> [f32; 4] {
    let [left, top, right, bottom] = mapping.visible_source;
    [(left, top), (right, top), (right, bottom), (left, bottom)]
        .map(|(x, y)| mapping.canvas_point_of(x, y))
        .into_iter()
        .fold(
            [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ],
            |[left, top, right, bottom], (x, y)| {
                [left.min(x), top.min(y), right.max(x), bottom.max(y)]
            },
        )
}

/// Where title `clip_id`'s picture is on the canvas at `timeline_time`: the
/// size of the picture the renderer draws for its words and their effects
/// ([`crate::fonts::title_picture_size`]), and the renderer's own mapping, its
/// entry or exit animation included (a slide or a pop moves the picture).
/// Interfaces draw the title's box with it and turn a finger's move into a new
/// position or scale.
///
/// `None` when the clip is not a title, or is not on the timeline at that
/// moment.
///
/// # Errors
///
/// When the clip does not exist (the error lists the existing ones).
pub fn title_placement(
    project: &Project,
    clip_id: ClipId,
    timeline_time: Timestamp,
) -> Result<Option<ClipSourcePlacement>, EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    let ClipContent::Text(text_content) = &clip.content else {
        return Ok(None);
    };
    if !clip.contains_timeline_time(timeline_time) {
        return Ok(None);
    }
    let picture_size = crate::fonts::title_picture_size(&text_content.text, &text_content.style);
    let canvas_size = project.settings().canvas_size;
    let layer = plan_clip_layer(clip, timeline_time, canvas_size);
    Ok(source_placement_of(
        &layer.placement(),
        &layer.resting_placement(),
        canvas_size,
        picture_size,
        Timestamp::ZERO,
    ))
}

/// Clip `clip_id` of `project` if it is a freeze frame: its track, and the
/// moment of its video it holds.
fn frozen_frame_on_track(
    project: &Project,
    clip_id: ClipId,
) -> Result<Option<(&Track, &Clip, Timestamp)>, EditError> {
    let (track, clip) = project.require_clip(clip_id)?;
    Ok(match &clip.content {
        ClipContent::FrozenFrame(frozen_frame) => Some((track, clip, frozen_frame.source_time)),
        ClipContent::Media(_) | ClipContent::Text(_) | ClipContent::Subtitle(_) => None,
    })
}

/// A clip showing a media file, on its track.
struct MediaClipOnTrack<'project> {
    track: &'project Track,
    clip: &'project Clip,
    segment: &'project MediaSegment,
    /// How long the file lasts, when known.
    file_duration: Option<TimeSpan>,
    /// The file's frame rate, when known (not for a still image).
    frame_rate: Option<FrameRate>,
}

impl<'project> MediaClipOnTrack<'project> {
    /// Clip `clip_id` of `project`; `None` for a title, a subtitle or a
    /// freeze frame.
    fn find(project: &'project Project, clip_id: ClipId) -> Result<Option<Self>, EditError> {
        let (track, clip) = project.require_clip(clip_id)?;
        let ClipContent::Media(segment) = &clip.content else {
            return Ok(None);
        };
        let description = project
            .media_asset(segment.media_asset_id)
            .map(|asset| &asset.description);
        Ok(Some(Self {
            track,
            clip,
            segment,
            file_duration: description.and_then(|description| description.duration),
            frame_rate: description.and_then(|description| description.frame_rate),
        }))
    }

    /// The part of the file drawn for the clip, handles included.
    fn source_range_shown(&self) -> (Timestamp, Timestamp) {
        source_range_shown(self.track, self.clip, self.segment, self.file_duration)
    }

    /// The moment of the file the clip would show at `timeline_time` if it
    /// went on past its edges and the file had no ends, in ticks (negative
    /// before the file's beginning).
    fn unbounded_source_ticks_at(&self, timeline_time: Timestamp) -> i128 {
        let time_in_clip =
            i128::from(timeline_time.ticks()) - i128::from(self.clip.timeline_start.ticks());
        let played = self.segment.played_offset_continued_at(time_in_clip);
        if self.segment.direction.is_reversed() {
            i128::from(self.segment.source_end.ticks()) - 1 - played
        } else {
            i128::from(self.segment.source_start.ticks()) + played
        }
    }

    /// The handle (between `shown_from` and `shown_until`) going back past the
    /// beginning of the file, where the renderer holds its first frame
    /// (`Clip::source_time_continued_at` stops at the beginning): before the
    /// clip played forwards, after it played backwards.
    fn handle_holding_first_frame(
        &self,
        shown_from: Timestamp,
        shown_until: Timestamp,
    ) -> Option<HandleSide> {
        if self.segment.direction.is_reversed() {
            let last_moment_shown = shown_until.checked_sub(TimeSpan::from_ticks(1))?;
            (shown_until > self.clip.timeline_end()
                && self.unbounded_source_ticks_at(last_moment_shown) < 0)
                .then_some(HandleSide::After)
        } else {
            let start_of_file_in_clip = self
                .segment
                .time_in_clip_reaching(-i128::from(self.segment.source_start.ticks()));
            let start_of_file_shown =
                i128::from(self.clip.timeline_start.ticks()) + start_of_file_in_clip;
            (start_of_file_shown > i128::from(shown_from.ticks())).then_some(HandleSide::Before)
        }
    }

    /// Where the file's last frame starts, and the handle (between
    /// `shown_from` and `shown_until`) going past the end of the file, where
    /// the renderer holds that frame: after the clip played forwards, before
    /// it played backwards.
    fn last_frame_held(
        &self,
        shown_from: Timestamp,
        shown_until: Timestamp,
    ) -> Option<(Timestamp, HandleSide)> {
        let file_duration = self.file_duration?;
        let file_end_ticks = i128::from(file_duration.ticks());
        let side = if self.segment.direction.is_reversed() {
            (self.unbounded_source_ticks_at(shown_from) >= file_end_ticks)
                .then_some(HandleSide::Before)
        } else {
            (self.unbounded_source_ticks_at(shown_until) > file_end_ticks)
                .then_some(HandleSide::After)
        }?;
        let last_moment = held_inside_file(Timestamp::ZERO + file_duration, self.file_duration);
        let last_frame_start = self.frame_rate.map_or(last_moment, |frame_rate| {
            frame_rate.frame_start_at_or_before(last_moment)
        });
        Some((last_frame_start, side))
    }

    /// Whether `source_time` is a moment of the file's first frame.
    fn is_in_first_frame(&self, source_time: Timestamp) -> bool {
        self.frame_rate
            .map_or(source_time == Timestamp::ZERO, |frame_rate| {
                frame_rate.frame_index_at(source_time) == 0
            })
    }
}

/// One of the two handles of a clip: the part of its picture shown before its
/// start, or after its end, under the transition of the clip touching it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandleSide {
    Before,
    After,
}

/// The moment of clip `clip_id`'s file its picture shows at `timeline_time`:
/// inside the clip, and in its handles, where the transition of the clip
/// touching it shows it underneath, past its cut. Past the end of the file,
/// the moment of its last frame the renderer holds there (before its
/// beginning, the first one).
///
/// `None` when the track does not draw the clip's file then, or for a title or
/// a subtitle.
///
/// # Errors
///
/// When the clip does not exist (the error lists the existing ones).
pub fn clip_source_time_shown_at(
    project: &Project,
    clip_id: ClipId,
    timeline_time: Timestamp,
) -> Result<Option<Timestamp>, EditError> {
    if let Some((track, clip, held_time)) = frozen_frame_on_track(project, clip_id)? {
        let (shown_from, shown_until) = timeline_range_showing(track, clip);
        return Ok(
            (shown_from <= timeline_time && timeline_time < shown_until).then_some(held_time)
        );
    }
    let Some(shown) = MediaClipOnTrack::find(project, clip_id)? else {
        return Ok(None);
    };
    if shown.clip.contains_timeline_time(timeline_time) {
        return Ok(shown.clip.source_time_at(timeline_time));
    }
    let (shown_from, shown_until) = timeline_range_showing(shown.track, shown.clip);
    if timeline_time < shown_from || shown_until <= timeline_time {
        return Ok(None);
    }
    let (source_start, source_end) = shown.source_range_shown();
    Ok(shown
        .clip
        .source_time_continued_at(timeline_time)
        .map(|source_time| held_inside_file(source_time, shown.file_duration))
        .filter(|source_time| source_start <= *source_time && *source_time < source_end))
}

/// When clip `clip_id` shows the moments of its file from `source_start` to
/// `source_end` (excluded), on the timeline (start included, end excluded):
/// inside the clip, and in its handles under the transitions of the clips
/// touching it. The moments it does not draw are left out; `None` when it draws
/// none of them, or for a title or a subtitle. A sped-up clip may show a very
/// short range in less than a tick: it is then reported as an empty range at
/// its moment, rather than as nothing.
///
/// Where a handle goes past the end of the file, the renderer holds the file's
/// last frame until the handle ends: a range reaching that frame (ending after
/// its start) goes on to the end of the handle. The same for the file's first
/// frame, held from the start of a handle going back past its beginning.
///
/// # Errors
///
/// When the clip does not exist (the error lists the existing ones).
pub fn timeline_range_showing_source(
    project: &Project,
    clip_id: ClipId,
    source_start: Timestamp,
    source_end: Timestamp,
) -> Result<Option<(Timestamp, Timestamp)>, EditError> {
    if let Some((track, clip, held_time)) = frozen_frame_on_track(project, clip_id)? {
        return Ok((source_start <= held_time && held_time < source_end)
            .then(|| timeline_range_showing(track, clip)));
    }
    let Some(shown) = MediaClipOnTrack::find(project, clip_id)? else {
        return Ok(None);
    };
    let (shown_source_start, shown_source_end) = shown.source_range_shown();
    let first = source_start.max(shown_source_start);
    let end = source_end.min(shown_source_end);
    if first >= end {
        return Ok(None);
    }
    let (shown_from, shown_until) = timeline_range_showing(shown.track, shown.clip);
    let (start_in_clip, end_in_clip) = shown.segment.times_in_clip_showing(first, end);
    let clip_start = i128::from(shown.clip.timeline_start.ticks());
    let to_timeline = |time_in_clip: i128| {
        let ticks = (clip_start + time_in_clip).clamp(
            i128::from(shown_from.ticks()),
            i128::from(shown_until.ticks()),
        );
        Timestamp::from_ticks(u64::try_from(ticks).unwrap_or(0))
    };
    let mut start = to_timeline(start_in_clip);
    let mut timeline_end = to_timeline(end_in_clip);
    // The file's first and last frames, held in a handle going past its ends.
    let mut extend_to = |side: HandleSide| match side {
        HandleSide::Before => start = shown_from,
        HandleSide::After => timeline_end = shown_until,
    };
    if shown.is_in_first_frame(first)
        && let Some(side) = shown.handle_holding_first_frame(shown_from, shown_until)
    {
        extend_to(side);
    }
    if let Some((last_frame_start, side)) = shown.last_frame_held(shown_from, shown_until)
        && end > last_frame_start
    {
        extend_to(side);
    }
    Ok(Some((start, timeline_end.max(start))))
}

/// The part of clip `clip_id`'s file its picture shows (start included, end
/// excluded): its own part, widened by the handles the transitions of the
/// clips touching it show past its cuts, kept inside the file. What an
/// analysis of the clip's picture must cover. `None` for a title or a
/// subtitle; for a freeze frame, the one tick of the moment it holds.
///
/// # Errors
///
/// When the clip does not exist (the error lists the existing ones).
pub fn clip_source_range_shown(
    project: &Project,
    clip_id: ClipId,
) -> Result<Option<(Timestamp, Timestamp)>, EditError> {
    if let Some((_, _, held_time)) = frozen_frame_on_track(project, clip_id)? {
        return Ok(Some((held_time, held_time + TimeSpan::from_ticks(1))));
    }
    Ok(MediaClipOnTrack::find(project, clip_id)?.map(|shown| shown.source_range_shown()))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kadr_core::commands::{
        AddClip, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, SetClipTransition,
        TrackPosition,
    };
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan};
    use kadr_core::timeline::TrackKind;
    use kadr_core::transition::{SlideDirection, Transition, TransitionStyle, ZoomDirection};

    use super::*;

    /// A 1080p project showing a 4-second video of `picture_size` from 0 s.
    fn project_with_a_video(picture_size: PictureSize) -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("C:/videos/small.mp4"),
                display_name: "small.mp4".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(4)),
                picture_size: Some(picture_size),
                frame_rate: Some(FrameRate::FPS_30),
                audio_format: None,
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(4),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, clip_id)
    }

    /// Where the source picture is at 0.5 s, halfway through a one-second entry
    /// transition in `style`.
    fn placement_halfway_through_entry(style: TransitionStyle) -> ClipSourcePlacement {
        let canvas_sized = PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        };
        let (mut session, clip_id) = project_with_a_video(canvas_sized);
        session
            .execute(SetClipTransition::new(
                clip_id,
                ClipEdge::Start,
                Some(Transition {
                    style,
                    duration: TimeSpan::from_whole_seconds(1),
                }),
            ))
            .unwrap();
        clip_source_placement(
            session.project(),
            clip_id,
            Timestamp::from_milliseconds(500),
        )
        .unwrap()
        .unwrap()
    }

    /// The canvas position of the source picture's corners.
    fn corners_of(placement: &ClipSourcePlacement) -> [(f32, f32); 2] {
        [
            placement.mapping.canvas_point_of(0.0, 0.0),
            placement.mapping.canvas_point_of(1920.0, 1080.0),
        ]
    }

    fn assert_close(found: (f32, f32), expected: (f32, f32)) {
        assert!(
            (found.0 - expected.0).abs() < 0.01 && (found.1 - expected.1).abs() < 0.01,
            "{found:?} instead of {expected:?}"
        );
    }

    #[test]
    fn a_fitted_video_maps_its_corners_onto_the_canvas() {
        let (session, clip_id) = project_with_a_video(PictureSize {
            width_in_pixels: 960,
            height_in_pixels: 540,
        });

        let placement =
            clip_source_placement(session.project(), clip_id, Timestamp::from_whole_seconds(1))
                .unwrap()
                .unwrap();
        assert_eq!(placement.source_time, Timestamp::from_whole_seconds(1));
        assert_eq!(placement.mapping.canvas_point_of(0.0, 0.0), (0.0, 0.0));
        assert_eq!(
            placement.mapping.canvas_point_of(960.0, 540.0),
            (1920.0, 1080.0)
        );
        assert!(
            clip_source_placement(session.project(), clip_id, Timestamp::from_whole_seconds(9))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_sliding_video_maps_where_the_picture_is_drawn() {
        let slide_left = TransitionStyle::Slide {
            direction: SlideDirection::Left,
        };
        // Halfway through, the picture coming from the right is half a canvas
        // to the right of its place.
        let placement = placement_halfway_through_entry(slide_left);
        let [top_left, bottom_right] = corners_of(&placement);
        assert_close(top_left, (960.0, 0.0));
        assert_close(bottom_right, (2880.0, 1080.0));
        // Its own place is still the whole canvas.
        assert_eq!(placement.resting_bounds, [0.0, 0.0, 1920.0, 1080.0]);
    }

    #[test]
    fn a_zooming_video_maps_where_the_picture_is_drawn() {
        let zoom_in = TransitionStyle::Zoom {
            direction: ZoomDirection::In,
        };
        // Halfway from half size to full size: three quarters, around the centre.
        let placement = placement_halfway_through_entry(zoom_in);
        let [top_left, bottom_right] = corners_of(&placement);
        assert_close(top_left, (240.0, 135.0));
        assert_close(bottom_right, (1680.0, 945.0));
        assert_eq!(placement.resting_bounds, [0.0, 0.0, 1920.0, 1080.0]);
    }

    #[test]
    fn a_title_maps_its_picture_around_its_position() {
        use kadr_core::clip::AnimatableProperty;
        use kadr_core::commands::SetClipPropertyValue;

        let (mut session, video_id) = project_with_a_video(PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        });
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let title_id = session
            .execute(AddClip::text(
                track_id,
                "Hello",
                TimeSpan::from_whole_seconds(2),
                Timestamp::from_whole_seconds(1),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        for (property, value) in [
            (AnimatableProperty::PositionX, 100.0),
            (AnimatableProperty::PositionY, -50.0),
            (AnimatableProperty::Scale, 2.0),
        ] {
            session
                .execute(SetClipPropertyValue::new(title_id, property, value))
                .unwrap();
        }
        let project = session.project();
        let time = Timestamp::from_milliseconds(1500);

        let placement = title_placement(project, title_id, time).unwrap().unwrap();
        let size = placement.picture_size;
        assert!(size.width_in_pixels > size.height_in_pixels && size.height_in_pixels > 0);
        // Twice its size, its centre 100 px right of and 50 px above the canvas's.
        let (left, top) = placement.mapping.canvas_point_of(0.0, 0.0);
        let (right, bottom) = placement
            .mapping
            .canvas_point_of(size.width_in_pixels as f32, size.height_in_pixels as f32);
        assert_close(
            ((left + right) / 2.0, (top + bottom) / 2.0),
            (1060.0, 490.0),
        );
        assert_close(
            (right - left, bottom - top),
            (
                2.0 * size.width_in_pixels as f32,
                2.0 * size.height_in_pixels as f32,
            ),
        );
        // Not animated, it rests where it is drawn.
        let [resting_left, resting_top, resting_right, resting_bottom] = placement.resting_bounds;
        assert_close((resting_left, resting_top), (left, top));
        assert_close((resting_right, resting_bottom), (right, bottom));
        // Outside the title, and for a video, there is no title picture.
        assert!(
            title_placement(project, title_id, Timestamp::from_whole_seconds(3))
                .unwrap()
                .is_none()
        );
        assert!(title_placement(project, video_id, time).unwrap().is_none());
    }
}

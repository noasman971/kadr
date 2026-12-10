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
    let mut placement = if clip.contains_timeline_time(timeline_time) {
        plan_clip_layer(clip, timeline_time, canvas_size).placement()
    } else {
        let (track, _) = project.require_clip(clip_id)?;
        let Some(layer) = plan_track_layers(track, timeline_time, canvas_size)
            .into_iter()
            .find(|layer| layer.clip.id == clip_id)
        else {
            return Ok(None);
        };
        layer.placement()
    };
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
    Ok(placement
        .source_to_canvas_mapping(canvas_size, picture_size)
        .map(|mapping| ClipSourcePlacement {
            picture_size,
            source_time,
            mapping,
        }))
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

    /// Where the file's last frame starts, when the handle after the clip
    /// (ending at `shown_until`) goes past the end of the file: the renderer
    /// holds that frame there until the handle ends.
    fn held_last_frame_start(&self, shown_until: Timestamp) -> Option<Timestamp> {
        let file_end = Timestamp::ZERO + self.file_duration?;
        let continued_end = self.clip.source_time_continued_at(shown_until)?;
        if continued_end <= file_end {
            return None;
        }
        let last_moment = held_inside_file(continued_end, self.file_duration);
        Some(self.frame_rate.map_or(last_moment, |frame_rate| {
            frame_rate.frame_start_at_or_before(last_moment)
        }))
    }

    /// Whether the handle before the clip (starting at `shown_from`) goes back
    /// past the beginning of the file: the renderer then holds the file's first
    /// frame from `shown_from` on (`Clip::source_time_continued_at` stops at
    /// the beginning).
    fn holds_first_frame_from(&self, shown_from: Timestamp) -> bool {
        self.timeline_time_continued_showing(Timestamp::ZERO) > shown_from
    }

    /// Whether `source_time` is a moment of the file's first frame.
    fn is_in_first_frame(&self, source_time: Timestamp) -> bool {
        self.frame_rate
            .map_or(source_time == Timestamp::ZERO, |frame_rate| {
                frame_rate.frame_index_at(source_time) == 0
            })
    }

    /// The timeline moment that shows `source_time` if the clip went on past
    /// its edges at the same speed (the reverse of
    /// `Clip::source_time_continued_at`).
    fn timeline_time_continued_showing(&self, source_time: Timestamp) -> Timestamp {
        let speed = self.segment.speed;
        match source_time.span_since(self.segment.source_start) {
            Some(elapsed) => {
                self.clip.timeline_start + speed.timeline_span_for_source_span(elapsed)
            }
            None => {
                let ahead = self
                    .segment
                    .source_start
                    .span_since(source_time)
                    .unwrap_or(TimeSpan::ZERO);
                self.clip
                    .timeline_start
                    .checked_sub(speed.timeline_span_for_source_span(ahead))
                    .unwrap_or(Timestamp::ZERO)
            }
        }
    }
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
    let to_timeline = |source_time: Timestamp| {
        shown
            .timeline_time_continued_showing(source_time)
            .clamp(shown_from, shown_until)
    };
    let start = if shown.holds_first_frame_from(shown_from) && shown.is_in_first_frame(first) {
        shown_from
    } else {
        to_timeline(first)
    };
    let timeline_end = match shown.held_last_frame_start(shown_until) {
        Some(last_frame_start) if end > last_frame_start => shown_until,
        _ => to_timeline(end),
    };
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

    /// The canvas position of the source picture's corners at 0.5 s, halfway
    /// through a one-second entry transition in `style`.
    fn corners_halfway_through_entry(style: TransitionStyle) -> [(f32, f32); 2] {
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
        let placement = clip_source_placement(
            session.project(),
            clip_id,
            Timestamp::from_milliseconds(500),
        )
        .unwrap()
        .unwrap();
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
        let [top_left, bottom_right] = corners_halfway_through_entry(slide_left);
        assert_close(top_left, (960.0, 0.0));
        assert_close(bottom_right, (2880.0, 1080.0));
    }

    #[test]
    fn a_zooming_video_maps_where_the_picture_is_drawn() {
        let zoom_in = TransitionStyle::Zoom {
            direction: ZoomDirection::In,
        };
        // Halfway from half size to full size: three quarters, around the centre.
        let [top_left, bottom_right] = corners_halfway_through_entry(zoom_in);
        assert_close(top_left, (240.0, 135.0));
        assert_close(bottom_right, (1680.0, 945.0));
    }
}

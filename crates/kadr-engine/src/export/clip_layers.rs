//! Which clips a video track shows at one moment, and how they move.
//!
//! Usually a track shows the one clip under the playhead. During a transition it
//! may show two: the transitioning clip on top, and the clip **touching** that
//! edge on the same track underneath, continuing past its own cut (see
//! `docs/decisions/0050-transitions-at-clip-edges.md`).
//!
//! The motion of each picture comes from `kadr-render`
//! ([`transition_motion`], [`text_animation_frame`]); this module only decides
//! which clips take part and at which moment of each one. For the styles that
//! combine the two pictures instead of moving them (decision record 0154), it
//! also says which clip leaves, which one arrives and how far the style is.

use kadr_core::clip::{Clip, ClipContent};
use kadr_core::media_asset::PictureSize;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::timeline::Track;
use kadr_core::transition::{EdgePhase, fitted_edge_durations};
use kadr_render::{
    CombinedMoment, LayerMotion, LayerPlacement, TextPose, TransitionRole, text_animation_frame,
    transition_motion,
};

/// One clip picture to draw for a track.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlannedClipLayer<'project> {
    /// The clip whose picture is drawn.
    pub(crate) clip: &'project Clip,
    /// The moment from the clip's start used for its keyframes, kept inside the
    /// clip: a clip shown past its edge looks as it did at that edge.
    pub(crate) time_in_clip: TimeSpan,
    /// How the layer moves on top of its keyframes (transitions, text animations).
    pub(crate) motion: LayerMotion,
    /// How the letters of a text clip stand at that moment.
    pub(crate) text_pose: TextPose,
}

impl PlannedClipLayer<'_> {
    /// Where the layer is drawn on the canvas: the clip's keyframes at
    /// `time_in_clip`, moved by `motion`. The renderer draws it there, and
    /// interfaces drawing on top of the clip (a blur's box) use the same.
    pub(crate) fn placement(&self) -> LayerPlacement {
        self.resting_placement().moved_by(self.motion)
    }

    /// The layer's own place: the clip's keyframes at `time_in_clip`, without the
    /// motion of a transition or of a text animation.
    pub(crate) fn resting_placement(&self) -> LayerPlacement {
        LayerPlacement::of_clip_at(self.clip, self.time_in_clip)
    }
}

/// The pictures a track shows at one moment.
#[derive(Debug, Clone, Default)]
pub(crate) struct TrackPicture<'project> {
    /// From bottom to top. During a transition that combines them, the clip that
    /// leaves comes first.
    pub(crate) layers: Vec<PlannedClipLayer<'project>>,
    /// The transition combining the layers, if its style does.
    pub(crate) combination: Option<PlannedCombination>,
}

/// A transition that combines the pictures of a track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlannedCombination {
    /// The style and how far it is.
    pub(crate) moment: CombinedMoment,
    /// How many of the track's layers leave (0 or 1); the others arrive.
    pub(crate) leaving_layer_count: usize,
}

/// What `track` shows at `timeline_time`.
pub(crate) fn plan_track_picture(
    track: &Track,
    timeline_time: Timestamp,
    canvas_size: PictureSize,
) -> TrackPicture<'_> {
    let layers = plan_track_layers(track, timeline_time, canvas_size);
    // The clip whose transition it is, wherever it is among the layers.
    let transition_now = clip_under_playhead(track, timeline_time).and_then(|clip| {
        let (style, phase) = clip.transition_at(time_inside_clip(clip, timeline_time))?;
        Some((clip, phase, CombinedMoment::at_phase(style, phase)?))
    });
    let Some((clip, phase, moment)) = transition_now else {
        return TrackPicture {
            layers,
            combination: None,
        };
    };
    let transitioning_clip_leaves = matches!(phase, EdgePhase::Leaving { .. });
    let (leaving, arriving): (Vec<_>, Vec<_>) = layers
        .into_iter()
        .partition(|layer| (layer.clip.id == clip.id) == transitioning_clip_leaves);
    TrackPicture {
        combination: Some(PlannedCombination {
            moment,
            leaving_layer_count: leaving.len(),
        }),
        layers: leaving.into_iter().chain(arriving).collect(),
    }
}

/// How far `timeline_time` is from `clip`'s start, kept inside the clip.
fn time_inside_clip(clip: &Clip, timeline_time: Timestamp) -> TimeSpan {
    timeline_time
        .span_since(clip.timeline_start)
        .unwrap_or(TimeSpan::ZERO)
        .min(clip.timeline_duration())
}

/// The clips whose pictures `track` shows at `timeline_time`, from bottom to
/// top for the styles that move them.
pub(crate) fn plan_track_layers(
    track: &Track,
    timeline_time: Timestamp,
    canvas_size: PictureSize,
) -> Vec<PlannedClipLayer<'_>> {
    let Some(clip) = clip_under_playhead(track, timeline_time) else {
        return Vec::new();
    };
    let main_layer = plan_clip_layer(clip, timeline_time, canvas_size);
    let time_in_clip = main_layer.time_in_clip;
    let Some((style, phase)) = clip.transition_at(time_in_clip) else {
        return vec![main_layer];
    };
    let touching_clip = match phase {
        EdgePhase::Entering { .. } => clip_ending_at(track, clip.timeline_start),
        EdgePhase::Leaving { .. } => clip_starting_at(track, clip.timeline_end()),
        EdgePhase::Settled => None,
    };
    let Some(touching_clip) = touching_clip else {
        return vec![main_layer];
    };
    let mut touching_layer = plan_clip_layer(touching_clip, timeline_time, canvas_size);
    let pushed_or_covered =
        transition_motion(style, phase, TransitionRole::TouchingClip, canvas_size);
    touching_layer.motion = touching_layer.motion.combined_with(pushed_or_covered);
    vec![touching_layer, main_layer]
}

/// A clip's own picture at `timeline_time`, which may be outside the clip (for
/// a clip shown under its neighbour's transition), with its own transition or
/// text animation. Inside the clip, that is the layer [`plan_track_layers`]
/// draws for it.
pub(crate) fn plan_clip_layer(
    clip: &Clip,
    timeline_time: Timestamp,
    canvas_size: PictureSize,
) -> PlannedClipLayer<'_> {
    let time_in_clip = time_inside_clip(clip, timeline_time);
    let (motion, text_pose) = match &clip.content {
        ClipContent::Text(text_content) => text_animation_frame(
            text_content.animation_at(time_in_clip),
            text_content.style.font_size_in_pixels,
        ),
        ClipContent::Subtitle(_) => (LayerMotion::NONE, TextPose::Still),
        ClipContent::Media(_) | ClipContent::FrozenFrame(_) => {
            let motion =
                clip.transition_at(time_in_clip)
                    .map_or(LayerMotion::NONE, |(style, phase)| {
                        transition_motion(
                            style,
                            phase,
                            TransitionRole::TransitioningClip,
                            canvas_size,
                        )
                    });
            (motion, TextPose::Still)
        }
    };
    PlannedClipLayer {
        clip,
        time_in_clip,
        motion,
        text_pose,
    }
}

/// When `track` shows `clip`'s picture, as timeline times (start included, end
/// excluded): the clip's own time, and around it the moments the transitions
/// of the clips touching its edges show it underneath, past its cuts (its
/// "handles"): before its start, the exit of the clip ending there; after its
/// end, the entry of the clip starting there. The same rule as
/// [`plan_track_layers`].
pub(crate) fn timeline_range_showing(track: &Track, clip: &Clip) -> (Timestamp, Timestamp) {
    let shown_before = clip_ending_at(track, clip.timeline_start)
        .and_then(|previous_clip| drawn_transition_durations(previous_clip).1)
        .unwrap_or(TimeSpan::ZERO);
    let shown_after = clip_starting_at(track, clip.timeline_end())
        .and_then(|next_clip| drawn_transition_durations(next_clip).0)
        .unwrap_or(TimeSpan::ZERO);
    (
        clip.timeline_start
            .checked_sub(shown_before)
            .unwrap_or(Timestamp::ZERO),
        clip.timeline_end() + shown_after,
    )
}

/// How long `clip`'s entry and exit transitions last when drawn, shortened
/// like [`Clip::transition_at`] shortens them.
fn drawn_transition_durations(clip: &Clip) -> (Option<TimeSpan>, Option<TimeSpan>) {
    fitted_edge_durations(
        clip.entry_transition.map(|transition| transition.duration),
        clip.exit_transition.map(|transition| transition.duration),
        clip.timeline_duration(),
    )
}

/// The clip of `track` containing `timeline_time`, if any.
pub(crate) fn clip_under_playhead(track: &Track, timeline_time: Timestamp) -> Option<&Clip> {
    let clips = track.clips();
    // Clips are sorted by start and never overlap: the candidate is the last
    // clip starting at or before the playhead.
    let clips_started = clips.partition_point(|clip| clip.timeline_start <= timeline_time);
    let candidate = clips.get(clips_started.checked_sub(1)?)?;
    candidate
        .contains_timeline_time(timeline_time)
        .then_some(candidate)
}

/// The clip of `track` ending exactly at `time`, if any.
fn clip_ending_at(track: &Track, time: Timestamp) -> Option<&Clip> {
    let clips = track.clips();
    let clips_started_before = clips.partition_point(|clip| clip.timeline_start < time);
    let candidate = clips.get(clips_started_before.checked_sub(1)?)?;
    (candidate.timeline_end() == time).then_some(candidate)
}

/// The clip of `track` starting exactly at `time`, if any.
fn clip_starting_at(track: &Track, time: Timestamp) -> Option<&Clip> {
    let clips = track.clips();
    let index = clips.partition_point(|clip| clip.timeline_start < time);
    clips.get(index).filter(|clip| clip.timeline_start == time)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::commands::{
        AddClip, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, SetClipTransition,
        TrackPosition,
    };
    use kadr_core::history::EditSession;
    use kadr_core::ids::ClipId;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind};
    use kadr_core::project::{Project, ProjectSettings};
    use kadr_core::time::FrameRate;
    use kadr_core::timeline::TrackKind;
    use kadr_core::transition::{SlideDirection, Transition, TransitionStyle};

    const CANVAS: PictureSize = PictureSize {
        width_in_pixels: 1920,
        height_in_pixels: 1080,
    };

    fn milliseconds(value: u64) -> Timestamp {
        Timestamp::from_milliseconds(value)
    }

    /// Two clips of a 10-second video touching at 2 s, and a third one after a gap.
    fn three_clips() -> (EditSession, [ClipId; 3]) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let video_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: "video.mp4".into(),
                display_name: "video.mp4".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(10)),
                picture_size: Some(CANVAS),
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
        let mut add = |source_start: u64, timeline_start: u64| {
            session
                .execute(AddClip::media(
                    track_id,
                    video_id,
                    milliseconds(source_start),
                    milliseconds(source_start + 2_000),
                    milliseconds(timeline_start),
                ))
                .unwrap()
                .first_clip_id()
                .unwrap()
        };
        let clip_ids = [add(0, 0), add(5_000, 2_000), add(8_000, 6_000)];
        (session, clip_ids)
    }

    fn set_transition(
        session: &mut EditSession,
        clip_id: ClipId,
        edge: ClipEdge,
        style: TransitionStyle,
    ) {
        session
            .execute(SetClipTransition::new(
                clip_id,
                edge,
                Some(Transition {
                    style,
                    duration: TimeSpan::from_milliseconds(500),
                }),
            ))
            .unwrap();
    }

    fn planned_clip_ids(session: &EditSession, at_millisecond: u64) -> Vec<ClipId> {
        let track = &session.project().timeline().tracks()[0];
        plan_track_layers(track, milliseconds(at_millisecond), CANVAS)
            .iter()
            .map(|layer| layer.clip.id)
            .collect()
    }

    #[test]
    fn without_transitions_a_track_shows_the_clip_under_the_playhead() {
        let (session, [first, second, _]) = three_clips();
        assert_eq!(planned_clip_ids(&session, 1_900), vec![first]);
        assert_eq!(planned_clip_ids(&session, 2_000), vec![second]);
        assert!(planned_clip_ids(&session, 4_500).is_empty());
    }

    #[test]
    fn an_entry_transition_shows_the_touching_clip_underneath() {
        let (mut session, [first, second, third]) = three_clips();
        let slide = TransitionStyle::Slide {
            direction: SlideDirection::Left,
        };
        set_transition(&mut session, second, ClipEdge::Start, slide);
        // The third clip has nothing touching its start: it slides in alone.
        set_transition(&mut session, third, ClipEdge::Start, slide);

        assert_eq!(planned_clip_ids(&session, 2_250), vec![first, second]);
        assert_eq!(planned_clip_ids(&session, 2_500), vec![second]);
        assert_eq!(planned_clip_ids(&session, 6_250), vec![third]);

        let track = &session.project().timeline().tracks()[0];
        let layers = plan_track_layers(track, milliseconds(2_250), CANVAS);
        // Halfway through the slide: the first clip is pushed half a canvas to the
        // left, shown as it was at its end; the second comes from the right.
        assert_eq!(layers[0].time_in_clip, TimeSpan::from_whole_seconds(2));
        assert!((layers[0].motion.offset_x_in_pixels + 960.0).abs() < 1e-3);
        assert!((layers[1].motion.offset_x_in_pixels - 960.0).abs() < 1e-3);
    }

    #[test]
    fn a_combining_transition_says_which_picture_leaves() {
        let (mut session, [first, second, third]) = three_clips();
        let wipe = TransitionStyle::Wipe {
            direction: SlideDirection::Left,
        };
        let planned = |session: &EditSession, at_millisecond: u64| {
            let track = &session.project().timeline().tracks()[0];
            let picture = plan_track_picture(track, milliseconds(at_millisecond), CANVAS);
            let clip_ids: Vec<ClipId> = picture.layers.iter().map(|layer| layer.clip.id).collect();
            assert!(
                picture
                    .layers
                    .iter()
                    .all(|layer| layer.motion == LayerMotion::NONE)
            );
            (clip_ids, picture.combination)
        };

        set_transition(&mut session, second, ClipEdge::Start, wipe);
        let (clip_ids, combination) = planned(&session, 2_250);
        let combination = combination.unwrap();
        assert_eq!(clip_ids, vec![first, second]);
        assert_eq!(combination.leaving_layer_count, 1);
        assert_eq!(combination.moment.style(), wipe);
        assert!((combination.moment.progress() - 0.5).abs() < 1e-3);
        assert_eq!(planned(&session, 2_600), (vec![second], None));

        // Alone at its entry: nothing leaves. At its exit: nothing arrives.
        set_transition(&mut session, third, ClipEdge::Start, wipe);
        set_transition(&mut session, third, ClipEdge::End, wipe);
        let (clip_ids, combination) = planned(&session, 6_250);
        assert_eq!(clip_ids, vec![third]);
        assert_eq!(combination.unwrap().leaving_layer_count, 0);
        let (clip_ids, combination) = planned(&session, 7_750);
        assert_eq!(clip_ids, vec![third]);
        assert_eq!(combination.unwrap().leaving_layer_count, 1);
    }

    #[test]
    fn at_an_exit_the_transitioning_clip_leaves() {
        let (mut session, [first, second, _]) = three_clips();
        set_transition(
            &mut session,
            first,
            ClipEdge::End,
            TransitionStyle::CircleOpen,
        );
        let track = &session.project().timeline().tracks()[0];
        let picture = plan_track_picture(track, milliseconds(1_750), CANVAS);
        let clip_ids: Vec<ClipId> = picture.layers.iter().map(|layer| layer.clip.id).collect();
        assert_eq!(clip_ids, vec![first, second]);
        assert_eq!(picture.combination.unwrap().leaving_layer_count, 1);
    }

    #[test]
    fn a_clip_is_shown_while_the_transitions_touching_it_play() {
        let (mut session, [first, second, third]) = three_clips();
        set_transition(&mut session, first, ClipEdge::End, TransitionStyle::Fade);
        // 3 s in and 1 s out on a 2-second clip: drawn 1.5 s and 0.5 s long.
        for (edge, seconds) in [(ClipEdge::Start, 3), (ClipEdge::End, 1)] {
            session
                .execute(SetClipTransition::new(
                    second,
                    edge,
                    Some(Transition {
                        style: TransitionStyle::Fade,
                        duration: TimeSpan::from_whole_seconds(seconds),
                    }),
                ))
                .unwrap();
        }
        let track = &session.project().timeline().tracks()[0];
        let range_of = |clip_id| {
            let clip = track
                .clips()
                .iter()
                .find(|clip| clip.id == clip_id)
                .unwrap();
            timeline_range_showing(track, clip)
        };

        // The first clip until the second's (shortened) entry is over; the
        // second from the start of the first one's exit. Nothing touches the
        // second's end nor the third clip.
        assert_eq!(range_of(first), (milliseconds(0), milliseconds(3_500)));
        assert_eq!(range_of(second), (milliseconds(1_500), milliseconds(4_000)));
        assert_eq!(range_of(third), (milliseconds(6_000), milliseconds(8_000)));
        for at_millisecond in (0..8_500).step_by(10) {
            let planned = planned_clip_ids(&session, at_millisecond);
            for clip_id in [first, second, third] {
                let (start, end) = range_of(clip_id);
                let time = milliseconds(at_millisecond);
                assert_eq!(
                    planned.contains(&clip_id),
                    start <= time && time < end,
                    "clip {clip_id} at {at_millisecond} ms"
                );
            }
        }
    }

    #[test]
    fn an_exit_transition_shows_the_next_clip_underneath() {
        let (mut session, [first, second, _]) = three_clips();
        set_transition(&mut session, first, ClipEdge::End, TransitionStyle::Fade);

        assert_eq!(planned_clip_ids(&session, 1_400), vec![first]);
        assert_eq!(planned_clip_ids(&session, 1_750), vec![second, first]);
        let track = &session.project().timeline().tracks()[0];
        let layers = plan_track_layers(track, milliseconds(1_750), CANVAS);
        // The next clip is shown as it is at its start, fully opaque; the first
        // one is half faded.
        assert_eq!(layers[0].time_in_clip, TimeSpan::ZERO);
        assert_eq!(layers[0].motion, LayerMotion::NONE);
        assert!((layers[1].motion.opacity_multiplier - 0.5).abs() < 1e-3);
    }
}

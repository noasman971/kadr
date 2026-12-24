//! Cuts: where one clip ends and the next one starts on the same video track.
//!
//! A transition **at a cut** is the entry transition of the clip after it: that
//! clip enters over the clip before it, which keeps showing underneath, past
//! its own end, during the transition (decision record 0050). When the clip
//! before has no source left past the cut, its last frame is held for the rest
//! of the transition (decision record 0058); [`Cut::held_frame_duration`] says
//! for how long, so that tools and the app can tell the user.
//!
//! [`find_cuts`] lists the cuts of a [`TransitionSelection`], which also tells
//! the commands [`SetTransitionsAtCuts`](crate::commands::SetTransitionsAtCuts)
//! and [`RemoveTransitions`](crate::commands::RemoveTransitions) where to act.

use std::fmt;

use crate::clip::{Clip, ClipContent};
use crate::commands::ClipEdge;
use crate::error::{EditError, IdentifierList};
use crate::ids::{ClipId, TrackId};
use crate::media_asset::MediaKind;
use crate::project::Project;
use crate::time::{TimeSpan, Timestamp};
use crate::timeline::{Track, TrackKind};
use crate::transition::fitted_edge_durations;
use crate::validation::reason_clip_takes_no_transition;

/// The part of the timeline a change of transitions applies to. Only video
/// tracks are looked at: sounds and subtitle cues take no transition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionSelection {
    /// Every video track.
    WholeTimeline,
    /// These tracks.
    Tracks(Vec<TrackId>),
    /// These clips, at both of their edges.
    Clips(Vec<ClipId>),
    /// The start of each of these clips: the cut before it when another clip
    /// ends there, or the clip's own start when nothing touches it.
    ClipStarts(Vec<ClipId>),
}

impl TransitionSelection {
    /// Checks that every track and clip named exists.
    fn check_identifiers(&self, project: &Project) -> Result<(), EditError> {
        match self {
            TransitionSelection::WholeTimeline => {}
            TransitionSelection::Tracks(track_ids) => {
                for track_id in track_ids {
                    project.require_track(*track_id)?;
                }
            }
            TransitionSelection::Clips(clip_ids) | TransitionSelection::ClipStarts(clip_ids) => {
                for clip_id in clip_ids {
                    project.require_clip(*clip_id)?;
                }
            }
        }
        Ok(())
    }

    /// Whether the selection covers every clip of `track`.
    pub(crate) fn covers_whole_track(&self, track: &Track) -> bool {
        match self {
            TransitionSelection::WholeTimeline => true,
            TransitionSelection::Tracks(track_ids) => track_ids.contains(&track.id),
            TransitionSelection::Clips(_) | TransitionSelection::ClipStarts(_) => false,
        }
    }

    /// Whether the selection includes the start of `clip_after`, where
    /// `clip_before` (if any) ends, on `track`.
    fn includes_start(&self, track: &Track, clip_before: Option<&Clip>, clip_after: &Clip) -> bool {
        match self {
            TransitionSelection::WholeTimeline | TransitionSelection::Tracks(_) => {
                self.covers_whole_track(track) && clip_before.is_some()
            }
            TransitionSelection::Clips(clip_ids) => clip_before.is_some_and(|before| {
                clip_ids.contains(&before.id) || clip_ids.contains(&clip_after.id)
            }),
            TransitionSelection::ClipStarts(clip_ids) => clip_ids.contains(&clip_after.id),
        }
    }
}

impl fmt::Display for TransitionSelection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransitionSelection::WholeTimeline => formatter.write_str("the whole timeline"),
            TransitionSelection::Tracks(track_ids) => {
                write!(formatter, "track(s) {}", IdentifierList(track_ids))
            }
            TransitionSelection::Clips(clip_ids) => {
                write!(formatter, "clip(s) {}", IdentifierList(clip_ids))
            }
            TransitionSelection::ClipStarts(clip_ids) => {
                write!(
                    formatter,
                    "the start of clip(s) {}",
                    IdentifierList(clip_ids)
                )
            }
        }
    }
}

/// A place where a clip starts on a video track: a cut when another clip ends
/// exactly there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    /// The track.
    pub track_id: TrackId,
    /// The clip ending at the cut, or `None` at a clip's start with nothing just
    /// before it (only with [`TransitionSelection::ClipStarts`]).
    pub clip_before_id: Option<ClipId>,
    /// The clip starting at the cut: the one whose entry transition plays there.
    pub clip_after_id: ClipId,
    /// Where the cut is on the timeline.
    pub time: Timestamp,
    /// Why the clip after the cut can take no transition (a text, a sound), or
    /// `None` when it can.
    pub reason_for_no_transition: Option<String>,
    /// How long the clip before the cut can go on past it before its file ends,
    /// on the timeline. `None` when there is no limit (a still image, a text) or
    /// no clip before.
    pub source_left_after_cut: Option<TimeSpan>,
}

impl Cut {
    /// Whether the clip after the cut can take a transition.
    pub fn takes_transition(&self) -> bool {
        self.reason_for_no_transition.is_none()
    }

    /// How long the clip before the cut shows its last frame, held, during the
    /// entry transition the clip after it has in `project` (zero when it has
    /// enough source past the cut, or no transition).
    pub fn held_frame_duration(&self, project: &Project) -> TimeSpan {
        if self.source_left_after_cut.is_none() {
            return TimeSpan::ZERO;
        }
        project
            .timeline()
            .find_clip(self.clip_after_id)
            .map_or(TimeSpan::ZERO, |(_, clip_after)| {
                self.held_frame_duration_under(clip_after)
            })
    }

    /// [`Cut::held_frame_duration`] for whoever holds the clip after the cut
    /// already: a view of the whole timeline looks for no clip.
    pub fn held_frame_duration_under(&self, clip_after: &Clip) -> TimeSpan {
        let Some(source_left) = self.source_left_after_cut else {
            return TimeSpan::ZERO;
        };
        let (entry_duration, _) = fitted_edge_durations(
            clip_after
                .entry_transition
                .map(|transition| transition.duration),
            clip_after
                .exit_transition
                .map(|transition| transition.duration),
            clip_after.timeline_duration(),
        );
        entry_duration
            .and_then(|duration| duration.checked_sub(source_left))
            .unwrap_or(TimeSpan::ZERO)
    }
}

/// The cuts of `selection` on the video tracks of `project`, track by track
/// from the bottom one, in time order. With [`TransitionSelection::ClipStarts`],
/// a named clip's start is listed even when no clip ends there.
///
/// # Errors
///
/// [`EditError::TrackNotFound`] or [`EditError::ClipNotFound`] when the
/// selection names something that does not exist.
pub fn find_cuts(
    project: &Project,
    selection: &TransitionSelection,
) -> Result<Vec<Cut>, EditError> {
    selection.check_identifiers(project)?;
    let mut cuts = Vec::new();
    for track in video_tracks(project) {
        let clips = track.clips();
        for (index, clip_after) in clips.iter().enumerate() {
            let clip_before = index
                .checked_sub(1)
                .and_then(|previous| clips.get(previous))
                .filter(|before| before.timeline_end() == clip_after.timeline_start);
            if !selection.includes_start(track, clip_before, clip_after) {
                continue;
            }
            cuts.push(Cut {
                track_id: track.id,
                clip_before_id: clip_before.map(|before| before.id),
                clip_after_id: clip_after.id,
                time: clip_after.timeline_start,
                reason_for_no_transition: reason_clip_takes_no_transition(
                    project, track, clip_after,
                ),
                source_left_after_cut: clip_before
                    .and_then(|before| source_left_after_end(project, before)),
            });
        }
    }
    Ok(cuts)
}

/// Where the transition shown at one edge of a clip is stored. A clip's start
/// is its own entry. Its end is the entry of the clip starting there when that
/// clip can take a transition (a transition at a cut is the later clip's
/// entry), and its own exit otherwise.
///
/// Interfaces show and change "the transition at this edge" through it, so
/// that a cut has one transition whichever of its two clips is selected.
///
/// # Errors
///
/// [`EditError::ClipNotFound`] when the clip does not exist.
pub fn edge_holding_transition(
    project: &Project,
    clip_id: ClipId,
    edge: ClipEdge,
) -> Result<(ClipId, ClipEdge), EditError> {
    let (track, clip) = project.require_clip(clip_id)?;
    if edge == ClipEdge::Start || track.kind != TrackKind::Video {
        return Ok((clip_id, edge));
    }
    let clip_after_cut = track
        .clip_touching_end_of(clip)
        .filter(|other| reason_clip_takes_no_transition(project, track, other).is_none());
    Ok(match clip_after_cut {
        Some(clip_after) => (clip_after.id, ClipEdge::Start),
        None => (clip_id, ClipEdge::End),
    })
}

/// The tracks that may hold transitions.
pub(crate) fn video_tracks(project: &Project) -> impl Iterator<Item = &Track> {
    project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
}

/// How long `clip` could go on past its end before its file runs out (its
/// beginning, when it plays backwards), on the timeline; `None` without a limit
/// (texts, still images and freeze frames hold as they are, files of unknown
/// length are trusted).
pub fn source_left_after_end(project: &Project, clip: &Clip) -> Option<TimeSpan> {
    source_left_after_content(project, &clip.content)
}

/// [`source_left_after_end`] for the content of a clip: what the clip would
/// have left with that content.
pub fn source_left_after_content(project: &Project, content: &ClipContent) -> Option<TimeSpan> {
    let ClipContent::Media(segment) = content else {
        return None;
    };
    let description = &project.media_asset(segment.media_asset_id)?.description;
    if description.kind == MediaKind::Image {
        return None;
    }
    Some(segment.timeline_span_left_after_end(description.duration?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use crate::history::EditSession;
    use crate::media_asset::test_samples::ten_second_video;
    use crate::project::ProjectSettings;
    use crate::transition::{Transition, TransitionStyle};

    fn seconds(value: u64) -> Timestamp {
        Timestamp::from_whole_seconds(value)
    }

    /// One video track: clips at 0–2 s (source 0–2), 2–4 s (source 8–10, the
    /// file's end) and 4–6 s (source 2–4), then a gap and 7–8 s; a title at
    /// 8–9 s right after it.
    struct Fixture {
        session: EditSession,
        track_id: TrackId,
        clip_ids: [ClipId; 5],
    }

    fn fixture() -> Fixture {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let video_id = session
            .execute(ImportMedia::new(ten_second_video()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let mut add_video = |source_start: u64, timeline_start: u64, length: u64| {
            session
                .execute(AddClip::media(
                    track_id,
                    video_id,
                    seconds(source_start),
                    seconds(source_start + length),
                    seconds(timeline_start),
                ))
                .unwrap()
                .first_clip_id()
                .unwrap()
        };
        let first = add_video(0, 0, 2);
        let second = add_video(8, 2, 2);
        let third = add_video(2, 4, 2);
        let fourth = add_video(5, 7, 1);
        let title = session
            .execute(AddClip::text(
                track_id,
                "Title",
                TimeSpan::from_whole_seconds(1),
                seconds(8),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        Fixture {
            session,
            track_id,
            clip_ids: [first, second, third, fourth, title],
        }
    }

    fn cut_places(cuts: &[Cut]) -> Vec<(Option<ClipId>, ClipId)> {
        cuts.iter()
            .map(|cut| (cut.clip_before_id, cut.clip_after_id))
            .collect()
    }

    #[test]
    fn the_whole_timeline_has_a_cut_wherever_two_clips_touch() {
        let fixture = fixture();
        let [first, second, third, fourth, title] = fixture.clip_ids;
        let cuts = find_cuts(
            fixture.session.project(),
            &TransitionSelection::WholeTimeline,
        )
        .unwrap();
        assert_eq!(
            cut_places(&cuts),
            vec![
                (Some(first), second),
                (Some(second), third),
                (Some(fourth), title)
            ]
        );
        assert_eq!(cuts[0].time, seconds(2));
        assert!(cuts[0].takes_transition());
        // A title takes text animations instead.
        assert!(!cuts[2].takes_transition());
        let same_track = find_cuts(
            fixture.session.project(),
            &TransitionSelection::Tracks(vec![fixture.track_id]),
        )
        .unwrap();
        assert_eq!(same_track, cuts);
    }

    #[test]
    fn clips_select_the_cuts_at_their_edges_and_clip_starts_their_own_start() {
        let fixture = fixture();
        let [first, second, third, fourth, _] = fixture.clip_ids;
        let project = fixture.session.project();
        let around = find_cuts(project, &TransitionSelection::Clips(vec![second])).unwrap();
        assert_eq!(
            cut_places(&around),
            vec![(Some(first), second), (Some(second), third)]
        );
        let starts = find_cuts(
            project,
            &TransitionSelection::ClipStarts(vec![first, third, fourth]),
        )
        .unwrap();
        assert_eq!(
            cut_places(&starts),
            vec![(None, first), (Some(second), third), (None, fourth)]
        );
    }

    #[test]
    fn unknown_tracks_and_clips_are_reported() {
        let fixture = fixture();
        let project = fixture.session.project();
        assert!(matches!(
            find_cuts(
                project,
                &TransitionSelection::Tracks(vec![TrackId::from_raw(99)])
            ),
            Err(EditError::TrackNotFound { .. })
        ));
        assert!(matches!(
            find_cuts(
                project,
                &TransitionSelection::Clips(vec![ClipId::from_raw(99)])
            ),
            Err(EditError::ClipNotFound { .. })
        ));
    }

    #[test]
    fn a_clip_ending_with_its_file_holds_its_last_frame_under_the_next_entry() {
        let mut fixture = fixture();
        let [first, second, third, _, _] = fixture.clip_ids;
        let one_second_fade = Transition {
            style: TransitionStyle::Fade,
            duration: TimeSpan::from_whole_seconds(1),
        };
        for clip_id in [second, third] {
            fixture
                .session
                .execute(crate::commands::SetClipTransition::new(
                    clip_id,
                    crate::commands::ClipEdge::Start,
                    Some(one_second_fade),
                ))
                .unwrap();
        }
        let project = fixture.session.project();
        let cuts = find_cuts(
            project,
            &TransitionSelection::ClipStarts(vec![second, third]),
        )
        .unwrap();
        // The first clip has 8 s of file left past its cut: nothing held.
        assert_eq!(cuts[0].clip_before_id, Some(first));
        assert_eq!(
            cuts[0].source_left_after_cut,
            Some(TimeSpan::from_whole_seconds(8))
        );
        assert_eq!(cuts[0].held_frame_duration(project), TimeSpan::ZERO);
        // The second one ends with the file: its last frame is held for the
        // whole second.
        assert_eq!(cuts[1].source_left_after_cut, Some(TimeSpan::ZERO));
        assert_eq!(
            cuts[1].held_frame_duration(project),
            TimeSpan::from_whole_seconds(1)
        );
    }

    #[test]
    fn the_end_of_a_clip_at_a_cut_is_the_start_of_the_next_one() {
        let fixture = fixture();
        let [first, second, third, fourth, _] = fixture.clip_ids;
        let project = fixture.session.project();
        let holder = |clip_id, edge| edge_holding_transition(project, clip_id, edge).unwrap();
        assert_eq!(holder(first, ClipEdge::End), (second, ClipEdge::Start));
        assert_eq!(holder(second, ClipEdge::Start), (second, ClipEdge::Start));
        // Nothing after the third clip (a gap follows).
        assert_eq!(holder(third, ClipEdge::End), (third, ClipEdge::End));
        // A title follows the fourth: it takes no transition.
        assert_eq!(holder(fourth, ClipEdge::End), (fourth, ClipEdge::End));
    }

    #[test]
    fn selections_describe_themselves() {
        assert_eq!(
            TransitionSelection::WholeTimeline.to_string(),
            "the whole timeline"
        );
        assert_eq!(
            TransitionSelection::Tracks(vec![TrackId::from_raw(2)]).to_string(),
            "track(s) 2"
        );
        assert_eq!(
            TransitionSelection::ClipStarts(vec![ClipId::from_raw(3), ClipId::from_raw(5)])
                .to_string(),
            "the start of clip(s) 3, 5"
        );
    }
}

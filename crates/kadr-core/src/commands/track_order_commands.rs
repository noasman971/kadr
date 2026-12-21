//! Making room on a track and changing the order of its clips, as a phone's
//! magnetic main track does (decision record 0141): inserting time at a cut
//! pushes the later clips, removing an empty stretch pulls them back (a clip
//! made faster, decision record 0142), and moving a clip to another place in
//! the track's order lays the clips between end to end. Subtitle cues follow
//! the moments they are on, so their words stay under the voice.

use super::subtitle_commands::{
    replace_track_clips, subtitle_cues_with_time_inserted, subtitle_cues_without_time,
};
use super::{CreatedObject, EditCommand, revert_without_apply};
use crate::clip::{Clip, ClipContent};
use crate::error::EditError;
use crate::ids::{ClipId, TrackId};
use crate::project::Project;
use crate::time::{TimeRange, TimeSpan, Timestamp};
use crate::timeline::TrackKind;

/// Opens `duration` of room at `at` on a track: every clip of the track that
/// starts at or after `at` moves later by `duration`. `at` must be a cut (or
/// before the first clip, or after the last): a clip running across it would
/// be cut in two, which is a split's work, so it is refused.
///
/// Other tracks do not move, except subtitle tracks, which gain the same time
/// at the same moment (a cue running across it gets longer), as with
/// [`RippleTrimClip`](super::RippleTrimClip). One undo step; a phone inserts a
/// new video between two clips with this command and an `AddClip` in one
/// transaction.
#[derive(Debug)]
pub struct InsertTimeInTrack {
    track_id: TrackId,
    at: Timestamp,
    duration: TimeSpan,
    previous_clips_of_tracks: Option<Vec<(TrackId, Vec<Clip>)>>,
}

impl InsertTimeInTrack {
    /// Prepares opening `duration` of room at `at` on the track.
    pub fn new(track_id: TrackId, at: Timestamp, duration: TimeSpan) -> Self {
        Self {
            track_id,
            at,
            duration,
            previous_clips_of_tracks: None,
        }
    }
}

impl EditCommand for InsertTimeInTrack {
    fn label(&self) -> String {
        format!(
            "Open {} of room at {} on track {}",
            self.duration, self.at, self.track_id
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let track = project.require_track(self.track_id)?;
        if let Some(clip) = track
            .clips()
            .iter()
            .find(|clip| clip.timeline_start < self.at && self.at < clip.timeline_end())
        {
            return Err(EditError::TimeInsideClip {
                clip_id: clip.id,
                requested_time: self.at,
                clip_start: clip.timeline_start,
                clip_end: clip.timeline_end(),
            });
        }
        let new_clips_of_track: Vec<Clip> = track
            .clips()
            .iter()
            .map(|clip| {
                let mut placed = clip.clone();
                if clip.timeline_start >= self.at {
                    placed.timeline_start = clip.timeline_start + self.duration;
                }
                placed
            })
            .collect();
        let mut new_clips_by_track = vec![(self.track_id, new_clips_of_track)];
        if track.kind != TrackKind::Subtitle {
            new_clips_by_track.extend(
                subtitle_cues_with_time_inserted(project, self.at, self.duration)
                    .into_iter()
                    .filter(|(track_id, _)| *track_id != self.track_id),
            );
        }
        self.previous_clips_of_tracks = Some(replace_track_clips(project, new_clips_by_track)?);
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let previous = self
            .previous_clips_of_tracks
            .take()
            .ok_or_else(|| revert_without_apply(&self.label()))?;
        replace_track_clips(project, previous)?;
        Ok(())
    }
}

/// Removes an empty stretch of a track: every clip of the track that starts
/// at or after `removed`'s end moves earlier by its length. No clip may run
/// into `removed` (refused: removing a clip's moments is
/// [`RemoveClipParts`](super::RemoveClipParts)' work).
///
/// Other tracks do not move, except subtitle tracks, which lose the same
/// moments (a cue inside them disappears, one running across them gets
/// shorter), as with [`RippleTrimClip`](super::RippleTrimClip). One undo step;
/// a phone closes up its main track this way after a clip got shorter (made
/// faster, decision record 0142).
#[derive(Debug)]
pub struct RemoveTimeFromTrack {
    track_id: TrackId,
    removed: TimeRange,
    previous_clips_of_tracks: Option<Vec<(TrackId, Vec<Clip>)>>,
}

impl RemoveTimeFromTrack {
    /// Prepares removing the empty stretch `removed` from the track.
    pub fn new(track_id: TrackId, removed: TimeRange) -> Self {
        Self {
            track_id,
            removed,
            previous_clips_of_tracks: None,
        }
    }
}

impl EditCommand for RemoveTimeFromTrack {
    fn label(&self) -> String {
        format!(
            "Remove the empty stretch from {} to {} of track {}",
            self.removed.start(),
            self.removed.end(),
            self.track_id
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let track = project.require_track(self.track_id)?;
        let (start, end) = (self.removed.start(), self.removed.end());
        if let Some(clip) = track
            .clips()
            .iter()
            .find(|clip| clip.timeline_start < end && start < clip.timeline_end())
        {
            return Err(EditError::RemovedTimeNotEmpty {
                clip_id: clip.id,
                removed_start: start,
                removed_end: end,
            });
        }
        let length = self.removed.duration();
        let new_clips_of_track: Vec<Clip> = track
            .clips()
            .iter()
            .map(|clip| {
                let mut placed = clip.clone();
                if clip.timeline_start >= end {
                    placed.timeline_start =
                        clip.timeline_start.checked_sub(length).unwrap_or(start);
                }
                placed
            })
            .collect();
        let mut new_clips_by_track = vec![(self.track_id, new_clips_of_track)];
        if track.kind != TrackKind::Subtitle {
            new_clips_by_track.extend(
                subtitle_cues_without_time(project, &[self.removed])
                    .into_iter()
                    .filter(|(track_id, _)| *track_id != self.track_id),
            );
        }
        self.previous_clips_of_tracks = Some(replace_track_clips(project, new_clips_by_track)?);
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let previous = self
            .previous_clips_of_tracks
            .take()
            .ok_or_else(|| revert_without_apply(&self.label()))?;
        replace_track_clips(project, previous)?;
        Ok(())
    }
}

/// Moves a clip to another place in its track's order, counted from 0 in
/// time order (a place past the last one means the last): the clips from the
/// old place to the new one, the moved clip included, are laid end to end from
/// where the first of them started. Clips before and after them do not move.
///
/// Subtitle cues follow the clip they start on (cut at that clip's end, so they
/// never run into the clip laid after it); cues starting elsewhere stay. One
/// undo step: a phone reorders its main track with a long press and a drag.
#[derive(Debug)]
pub struct MoveClipInTrackOrder {
    clip_id: ClipId,
    new_place: usize,
    previous_clips_of_tracks: Option<Vec<(TrackId, Vec<Clip>)>>,
}

impl MoveClipInTrackOrder {
    /// Prepares moving the clip to place `new_place` of its track.
    pub fn new(clip_id: ClipId, new_place: usize) -> Self {
        Self {
            clip_id,
            new_place,
            previous_clips_of_tracks: None,
        }
    }
}

/// Where a clip laid again was and where it goes.
struct ClipMove {
    old_start: Timestamp,
    old_end: Timestamp,
    new_start: Timestamp,
}

impl EditCommand for MoveClipInTrackOrder {
    fn label(&self) -> String {
        format!(
            "Move clip {} to place {} of its track",
            self.clip_id, self.new_place
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (track, _) = project.require_clip(self.clip_id)?;
        let track_id = track.id;
        let mut ordered: Vec<Clip> = track.clips().to_vec();
        ordered.sort_by_key(|clip| clip.timeline_start);
        let old_place = ordered
            .iter()
            .position(|clip| clip.id == self.clip_id)
            .ok_or_else(|| super::object_vanished(format!("clip {}", self.clip_id)))?;
        let new_place = self.new_place.min(ordered.len().saturating_sub(1));
        let (first, last) = (old_place.min(new_place), old_place.max(new_place));
        let laid_from = ordered[first].timeline_start;
        let moved = ordered.remove(old_place);
        ordered.insert(new_place, moved);

        let mut moves = Vec::new();
        let mut next_start = laid_from;
        for clip in &mut ordered[first..=last] {
            moves.push(ClipMove {
                old_start: clip.timeline_start,
                old_end: clip.timeline_end(),
                new_start: next_start,
            });
            clip.timeline_start = next_start;
            next_start = next_start + clip.timeline_duration();
        }

        let mut new_clips_by_track = vec![(track_id, ordered)];
        if track.kind != TrackKind::Subtitle {
            new_clips_by_track.extend(subtitle_cues_following(project, &moves));
        }
        self.previous_clips_of_tracks = Some(replace_track_clips(project, new_clips_by_track)?);
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let previous = self
            .previous_clips_of_tracks
            .take()
            .ok_or_else(|| revert_without_apply(&self.label()))?;
        replace_track_clips(project, previous)?;
        Ok(())
    }
}

/// The cues of every subtitle track, those starting on a laid clip moved with
/// it and cut at its end; a cue that would then overlap the next one ends
/// where the next begins (one left empty is dropped).
fn subtitle_cues_following(project: &Project, moves: &[ClipMove]) -> Vec<(TrackId, Vec<Clip>)> {
    let mut changed_tracks = Vec::new();
    for track in project.timeline().subtitle_tracks() {
        let mut cues: Vec<Clip> = track
            .clips()
            .iter()
            .map(|cue| {
                let Some(clip_move) = moves.iter().find(|clip_move| {
                    clip_move.old_start <= cue.timeline_start
                        && cue.timeline_start < clip_move.old_end
                }) else {
                    return cue.clone();
                };
                let mut moved = cue.clone();
                let offset = cue
                    .timeline_start
                    .span_since(clip_move.old_start)
                    .unwrap_or(TimeSpan::ZERO);
                moved.timeline_start = clip_move.new_start + offset;
                let kept_end = cue.timeline_end().min(clip_move.old_end);
                if let ClipContent::Subtitle(text) = &mut moved.content {
                    text.duration = kept_end
                        .span_since(cue.timeline_start)
                        .unwrap_or(TimeSpan::ZERO);
                }
                moved
            })
            .collect();
        cues.sort_by_key(|cue| cue.timeline_start);
        for index in 1..cues.len() {
            let next_start = cues[index].timeline_start;
            let previous = &mut cues[index - 1];
            if previous.timeline_end() > next_start
                && let ClipContent::Subtitle(text) = &mut previous.content
            {
                text.duration = next_start
                    .span_since(previous.timeline_start)
                    .unwrap_or(TimeSpan::ZERO);
            }
        }
        cues.retain(|cue| !cue.timeline_duration().is_zero());
        if cues
            .iter()
            .map(|cue| (cue.timeline_start, cue.timeline_end()))
            .ne(track
                .clips()
                .iter()
                .map(|cue| (cue.timeline_start, cue.timeline_end())))
        {
            changed_tracks.push((track.id, cues));
        }
    }
    changed_tracks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::{apply_and_check_revert, apply_expecting_error};
    use crate::commands::{
        AddClip, AddSubtitleCues, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
    };
    use crate::media_asset::test_samples::ten_second_video;
    use crate::project::ProjectSettings;
    use crate::subtitle::TimedSubtitleCue;

    fn seconds(value: u64) -> Timestamp {
        Timestamp::from_whole_seconds(value)
    }

    fn whole_seconds(time: Timestamp) -> u64 {
        time.ticks() / seconds(1).ticks()
    }

    /// One video track holding three clips of 2, 3 and 4 seconds end to end
    /// (0–2, 2–5, 5–9), and a subtitle track with a cue on each clip.
    struct Fixture {
        project: Project,
        track_id: TrackId,
        subtitle_track_id: TrackId,
        clip_ids: [ClipId; 3],
    }

    fn fixture() -> Fixture {
        let project = Project::new(ProjectSettings::landscape_1080p());
        let (project, created) =
            apply_and_check_revert(&project, ImportMedia::new(ten_second_video()));
        let media_id = created.first_media_asset_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddTrack::new(TrackKind::Video, TrackPosition::Top),
        );
        let track_id = created.first_track_id().unwrap();
        let mut project = project;
        let mut clip_ids = Vec::new();
        for (start, length) in [(0, 2), (2, 3), (5, 4)] {
            let (next, created) = apply_and_check_revert(
                &project,
                AddClip::media(
                    track_id,
                    media_id,
                    seconds(0),
                    seconds(length),
                    seconds(start),
                ),
            );
            project = next;
            clip_ids.push(created.first_clip_id().unwrap());
        }
        let (project, created) = apply_and_check_revert(
            &project,
            AddTrack::new(TrackKind::Subtitle, TrackPosition::Top),
        );
        let subtitle_track_id = created.first_track_id().unwrap();
        let cue = |start, end, text: &str| TimedSubtitleCue {
            start: seconds(start),
            end: seconds(end),
            text: text.to_string(),
        };
        let (project, _) = apply_and_check_revert(
            &project,
            AddSubtitleCues::new(
                subtitle_track_id,
                vec![cue(0, 2, "First"), cue(3, 5, "Second"), cue(6, 8, "Third")],
            ),
        );
        Fixture {
            project,
            track_id,
            subtitle_track_id,
            clip_ids: [clip_ids[0], clip_ids[1], clip_ids[2]],
        }
    }

    /// The clips of a track, as whole seconds, in time order.
    fn spans(project: &Project, track_id: TrackId) -> Vec<(u64, u64)> {
        let mut spans: Vec<(u64, u64)> = project
            .require_track(track_id)
            .unwrap()
            .clips()
            .iter()
            .map(|clip| {
                (
                    whole_seconds(clip.timeline_start),
                    whole_seconds(clip.timeline_end()),
                )
            })
            .collect();
        spans.sort_unstable();
        spans
    }

    fn clip_order(project: &Project, track_id: TrackId) -> Vec<ClipId> {
        let mut clips = project.require_track(track_id).unwrap().clips().to_vec();
        clips.sort_by_key(|clip| clip.timeline_start);
        clips.iter().map(|clip| clip.id).collect()
    }

    #[test]
    fn inserting_time_at_a_cut_pushes_the_later_clips_and_cues() {
        let fixture = fixture();
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            InsertTimeInTrack::new(
                fixture.track_id,
                seconds(2),
                TimeSpan::from_whole_seconds(3),
            ),
        );
        assert_eq!(
            spans(&project, fixture.track_id),
            vec![(0, 2), (5, 8), (8, 12)]
        );
        assert_eq!(
            spans(&project, fixture.subtitle_track_id),
            vec![(0, 2), (6, 8), (9, 11)],
            "the cues after the cut move with their clips"
        );
    }

    #[test]
    fn inserting_time_at_the_end_moves_nothing() {
        let fixture = fixture();
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            InsertTimeInTrack::new(
                fixture.track_id,
                seconds(9),
                TimeSpan::from_whole_seconds(3),
            ),
        );
        assert_eq!(
            spans(&project, fixture.track_id),
            vec![(0, 2), (2, 5), (5, 9)]
        );
        assert_eq!(
            spans(&project, fixture.subtitle_track_id),
            vec![(0, 2), (3, 5), (6, 8)]
        );
    }

    #[test]
    fn removing_an_empty_stretch_pulls_the_later_clips_and_cues_back() {
        let fixture = fixture();
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            InsertTimeInTrack::new(
                fixture.track_id,
                seconds(5),
                TimeSpan::from_whole_seconds(2),
            ),
        );
        assert_eq!(
            spans(&project, fixture.track_id),
            vec![(0, 2), (2, 5), (7, 11)]
        );
        let (project, _) = apply_and_check_revert(
            &project,
            RemoveTimeFromTrack::new(
                fixture.track_id,
                TimeRange::new(seconds(5), seconds(7)).unwrap(),
            ),
        );
        assert_eq!(
            spans(&project, fixture.track_id),
            spans(&fixture.project, fixture.track_id)
        );
        assert_eq!(
            spans(&project, fixture.subtitle_track_id),
            vec![(0, 2), (3, 5), (6, 8)],
            "the cue on the later clip moves back with it"
        );
    }

    #[test]
    fn removing_a_stretch_a_clip_runs_into_is_refused() {
        let fixture = fixture();
        let error = apply_expecting_error(
            &fixture.project,
            RemoveTimeFromTrack::new(
                fixture.track_id,
                TimeRange::new(seconds(4), seconds(6)).unwrap(),
            ),
        );
        assert!(
            matches!(error, EditError::RemovedTimeNotEmpty { clip_id, .. } if clip_id == fixture.clip_ids[1]),
            "{error:?}"
        );
    }

    #[test]
    fn inserting_time_inside_a_clip_is_refused() {
        let fixture = fixture();
        let error = apply_expecting_error(
            &fixture.project,
            InsertTimeInTrack::new(
                fixture.track_id,
                seconds(3),
                TimeSpan::from_whole_seconds(1),
            ),
        );
        assert!(
            matches!(error, EditError::TimeInsideClip { clip_id, .. } if clip_id == fixture.clip_ids[1])
        );
    }

    #[test]
    fn a_clip_moved_earlier_takes_its_place_and_its_cues() {
        let fixture = fixture();
        let [first, second, third] = fixture.clip_ids;
        let (project, _) =
            apply_and_check_revert(&fixture.project, MoveClipInTrackOrder::new(third, 0));
        assert_eq!(
            clip_order(&project, fixture.track_id),
            vec![third, first, second]
        );
        assert_eq!(
            spans(&project, fixture.track_id),
            vec![(0, 4), (4, 6), (6, 9)]
        );
        assert_eq!(
            spans(&project, fixture.subtitle_track_id),
            vec![(1, 3), (4, 6), (7, 9)],
            "each cue keeps its place in its clip"
        );
    }

    #[test]
    fn a_clip_moved_later_takes_its_place_and_its_cues() {
        let fixture = fixture();
        let [first, second, third] = fixture.clip_ids;
        let (project, _) =
            apply_and_check_revert(&fixture.project, MoveClipInTrackOrder::new(first, 5));
        assert_eq!(
            clip_order(&project, fixture.track_id),
            vec![second, third, first]
        );
        assert_eq!(
            spans(&project, fixture.subtitle_track_id),
            vec![(1, 3), (4, 6), (7, 9)]
        );
    }

    #[test]
    fn a_cue_running_past_its_clip_is_cut_at_its_end() {
        let fixture = fixture();
        let (project, created) = apply_and_check_revert(
            &fixture.project,
            AddTrack::new(TrackKind::Subtitle, TrackPosition::Top),
        );
        let track_id = created.first_track_id().unwrap();
        let long_cue = TimedSubtitleCue {
            start: seconds(1),
            end: seconds(4),
            text: "Across".to_string(),
        };
        let (project, _) =
            apply_and_check_revert(&project, AddSubtitleCues::new(track_id, vec![long_cue]));
        let (project, _) =
            apply_and_check_revert(&project, MoveClipInTrackOrder::new(fixture.clip_ids[0], 1));
        assert_eq!(
            spans(&project, track_id),
            vec![(4, 5)],
            "the cue follows the first clip, cut at its end"
        );
    }
}

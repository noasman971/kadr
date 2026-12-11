//! Removing parts of a clip and closing the gaps they leave ("ripple delete"),
//! and trimming a clip with the rest of its track following ("ripple trim").

use super::subtitle_commands::{
    replace_track_clips, subtitle_cues_with_time_inserted, subtitle_cues_without_time,
};
use super::{
    ClipEdge, CreatedObject, EditCommand, IdAllocatorRecord, object_vanished, revert_without_apply,
};
use crate::clip::{Clip, ClipContent};
use crate::error::EditError;
use crate::ids::{ClipId, TrackId};
use crate::project::Project;
use crate::time::{TimeRange, TimeSpan, Timestamp};
use crate::timeline::TrackKind;

/// Cuts parts out of a clip and closes the gaps: what is left of the clip is
/// placed end to end from its start, and the later clips of its track move
/// earlier by the time removed. Clips on other tracks do not move, except
/// subtitle cues: the same moments are removed from every subtitle track, so
/// the words stay under the voice that says them (decision record 0056).
///
/// This is how silences are removed: one command, so one undo step, however
/// many parts. [`Clip::without_parts`] says what each part left keeps.
/// Subtitle cues themselves cannot lose parts (trim or split them instead).
#[derive(Debug)]
pub struct RemoveClipParts {
    clip_id: ClipId,
    removed_parts: Vec<TimeRange>,
    previous_clips_of_track: Option<(TrackId, Vec<Clip>)>,
    previous_subtitle_cues: Vec<(TrackId, Vec<Clip>)>,
    id_allocator_record: IdAllocatorRecord,
}

impl RemoveClipParts {
    /// Prepares removing `removed_parts` (timeline times inside the clip, in
    /// any order, possibly overlapping) from the clip.
    pub fn new(clip_id: ClipId, removed_parts: Vec<TimeRange>) -> Self {
        Self {
            clip_id,
            removed_parts,
            previous_clips_of_track: None,
            previous_subtitle_cues: Vec::new(),
            id_allocator_record: IdAllocatorRecord::default(),
        }
    }
}

impl EditCommand for RemoveClipParts {
    fn label(&self) -> String {
        format!(
            "Remove {} part(s) of clip {} and close the gaps",
            self.removed_parts.len(),
            self.clip_id
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (track, clip) = project.require_clip(self.clip_id)?;
        if matches!(clip.content, ClipContent::Subtitle(_)) {
            return Err(EditError::PartsOfSubtitleCue {
                clip_id: self.clip_id,
            });
        }
        let track_id = track.id;
        let mut id_allocator_after_cuts = project.id_allocator();
        let pieces = clip.without_parts(&self.removed_parts, &mut id_allocator_after_cuts)?;
        let kept_duration = pieces
            .iter()
            .map(Clip::timeline_duration)
            .fold(TimeSpan::ZERO, |total, duration| total + duration);
        let removed_duration = clip
            .timeline_duration()
            .checked_sub(kept_duration)
            .unwrap_or(TimeSpan::ZERO);
        let clip_end = clip.timeline_end();
        let created_objects: Vec<CreatedObject> = pieces
            .iter()
            .skip(1)
            .map(|piece| CreatedObject::Clip(piece.id))
            .collect();

        let mut new_clips_of_track: Vec<Clip> = track
            .clips()
            .iter()
            .filter(|other| other.id != self.clip_id)
            .map(|other| {
                let mut placed = other.clone();
                if other.timeline_start >= clip_end {
                    // A later clip starts after the whole removed duration.
                    placed.timeline_start = other
                        .timeline_start
                        .checked_sub(removed_duration)
                        .unwrap_or(Timestamp::ZERO);
                }
                placed
            })
            .collect();
        new_clips_of_track.extend(pieces);
        let new_subtitle_cues = subtitle_cues_without_time(project, &self.removed_parts);

        self.id_allocator_record.remember(project);
        *project.id_allocator_mut() = id_allocator_after_cuts;
        let track = project
            .timeline_mut()
            .track_mut(track_id)
            .ok_or_else(|| object_vanished(format!("track {track_id}")))?;
        let previous_clips = track.replace_all_clips(new_clips_of_track);
        self.previous_clips_of_track = Some((track_id, previous_clips));
        self.previous_subtitle_cues = replace_track_clips(project, new_subtitle_cues)?;
        Ok(created_objects)
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        let (track_id, previous_clips) = self
            .previous_clips_of_track
            .take()
            .ok_or_else(|| revert_without_apply(&label))?;
        project
            .timeline_mut()
            .track_mut(track_id)
            .ok_or_else(|| object_vanished(format!("track {track_id}")))?
            .replace_all_clips(previous_clips);
        replace_track_clips(project, std::mem::take(&mut self.previous_subtitle_cues))?;
        self.id_allocator_record.restore(project, &label)
    }
}

/// Trims one edge of a clip and moves the rest of its track with it ("ripple
/// trim", decision record 0047): the clip keeps its start in place and lasts
/// `new_duration`, and every later clip of its track moves by the difference,
/// so no gap opens and none is filled. A phone's magnetic main track trims
/// this way.
///
/// Moving the **end** shows less or more of what follows in the file.
/// Moving the **start** changes which moment of the file the clip begins with
/// (a later one when shorter, an earlier one when longer), the clip staying
/// where it starts. Asking for a duration rather than an edge time lets the
/// first clip of a track grow at its start, which a time before zero could not
/// say.
///
/// Other tracks do not move, except subtitle tracks, which lose or gain the
/// same moments so their words stay on the voice, as with [`RemoveClipParts`]
/// and the freeze frame. A cue trimmed on its own subtitle track moves only
/// its track. One undo step.
#[derive(Debug)]
pub struct RippleTrimClip {
    clip_id: ClipId,
    edge: ClipEdge,
    new_duration: TimeSpan,
    previous_clips_of_tracks: Option<Vec<(TrackId, Vec<Clip>)>>,
}

impl RippleTrimClip {
    /// Prepares trimming `edge` of the clip so that it lasts `new_duration`.
    pub fn new(clip_id: ClipId, edge: ClipEdge, new_duration: TimeSpan) -> Self {
        Self {
            clip_id,
            edge,
            new_duration,
            previous_clips_of_tracks: None,
        }
    }

    /// The clip with its `edge` moved so it lasts `new_duration`, placed where
    /// `clip` starts.
    fn trimmed_clip(&self, clip: &Clip) -> Result<Clip, EditError> {
        let clip_start = clip.timeline_start;
        match self.edge {
            ClipEdge::End => clip.with_end_moved_to(clip_start + self.new_duration),
            ClipEdge::Start => {
                // Trim a copy placed late enough for its start to move earlier
                // by up to `new_duration`, then put it back where it started.
                let mut placed_late = clip.clone();
                placed_late.timeline_start = Timestamp::ZERO + self.new_duration;
                let new_start = Timestamp::ZERO + clip.timeline_duration();
                let mut trimmed = placed_late.with_start_moved_to(new_start)?;
                trimmed.timeline_start = clip_start;
                Ok(trimmed)
            }
        }
    }

    /// The cues of the subtitle tracks other than `trimmed_track_id`, losing
    /// or gaining the moments the trim removes from the edit or adds to it.
    fn subtitle_cues_after_trim(
        &self,
        project: &Project,
        clip: &Clip,
        trimmed_track_id: TrackId,
    ) -> Vec<(TrackId, Vec<Clip>)> {
        let old_duration = clip.timeline_duration();
        // Where the moments removed or added sit on the timeline.
        let changed_at = match self.edge {
            ClipEdge::Start => clip.timeline_start,
            ClipEdge::End => clip.timeline_start + self.new_duration.min(old_duration),
        };
        let changed_cues = if let Some(removed) = old_duration.checked_sub(self.new_duration) {
            TimeRange::new(changed_at, changed_at + removed)
                .map(|range| subtitle_cues_without_time(project, &[range]))
                .unwrap_or_default()
        } else {
            let added = self
                .new_duration
                .checked_sub(old_duration)
                .unwrap_or(TimeSpan::ZERO);
            subtitle_cues_with_time_inserted(project, changed_at, added)
        };
        changed_cues
            .into_iter()
            .filter(|(track_id, _)| *track_id != trimmed_track_id)
            .collect()
    }
}

impl EditCommand for RippleTrimClip {
    fn label(&self) -> String {
        format!(
            "Trim the {} of clip {} to last {} and move the rest of its track",
            self.edge.display_name(),
            self.clip_id,
            self.new_duration
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (track, clip) = project.require_clip(self.clip_id)?;
        if self.new_duration.is_zero() {
            return Err(EditError::TrimWouldEmptyClip {
                clip_id: self.clip_id,
                requested_time: clip.timeline_start,
            });
        }
        let track_id = track.id;
        let old_end = clip.timeline_end();
        let trimmed = self.trimmed_clip(clip)?;
        let new_end = trimmed.timeline_end();
        let new_clips_of_track: Vec<Clip> = track
            .clips()
            .iter()
            .map(|other| {
                if other.id == self.clip_id {
                    return trimmed.clone();
                }
                let mut placed = other.clone();
                if other.timeline_start >= old_end {
                    // Later clips keep their distance to the clip's end.
                    placed.timeline_start = match new_end.span_since(old_end) {
                        Some(added) => other.timeline_start + added,
                        None => other
                            .timeline_start
                            .checked_sub(old_end.span_since(new_end).unwrap_or(TimeSpan::ZERO))
                            .unwrap_or(Timestamp::ZERO),
                    };
                }
                placed
            })
            .collect();
        let mut new_clips_by_track = vec![(track_id, new_clips_of_track)];
        if track.kind != TrackKind::Subtitle {
            new_clips_by_track.extend(self.subtitle_cues_after_trim(project, clip, track_id));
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

    fn range(start_second: u64, end_second: u64) -> TimeRange {
        TimeRange::new(seconds(start_second), seconds(end_second)).unwrap()
    }

    /// A project with, on one video track, seconds 0–6 of a video at 0 s and a
    /// title from 10 s to 14 s; on a second track, a title from 2 s to 4 s.
    struct Fixture {
        project: Project,
        video_clip_id: ClipId,
        later_title_id: ClipId,
        other_track_title_id: ClipId,
    }

    fn fixture() -> Fixture {
        let project = Project::new(ProjectSettings::landscape_1080p());
        let (project, created) =
            apply_and_check_revert(&project, ImportMedia::new(ten_second_video()));
        let media_asset_id = created.first_media_asset_id().unwrap();
        let add_track = || AddTrack::new(TrackKind::Video, TrackPosition::Top);
        let (project, created) = apply_and_check_revert(&project, add_track());
        let track_id = created.first_track_id().unwrap();
        let (project, created) = apply_and_check_revert(&project, add_track());
        let other_track_id = created.first_track_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddClip::media(track_id, media_asset_id, seconds(0), seconds(6), seconds(0)),
        );
        let video_clip_id = created.first_clip_id().unwrap();
        let title = |track_id, start_second| {
            AddClip::text(
                track_id,
                "Title",
                TimeSpan::from_whole_seconds(2),
                seconds(start_second),
            )
        };
        let (project, created) = apply_and_check_revert(&project, title(track_id, 10));
        let later_title_id = created.first_clip_id().unwrap();
        let (project, created) = apply_and_check_revert(&project, title(other_track_id, 2));
        let other_track_title_id = created.first_clip_id().unwrap();
        Fixture {
            project,
            video_clip_id,
            later_title_id,
            other_track_title_id,
        }
    }

    fn start_of(project: &Project, clip_id: ClipId) -> Timestamp {
        project
            .timeline()
            .find_clip(clip_id)
            .unwrap()
            .1
            .timeline_start
    }

    #[test]
    fn removed_parts_close_up_and_later_clips_of_the_track_follow() {
        let fixture = fixture();

        let (project, created) = apply_and_check_revert(
            &fixture.project,
            RemoveClipParts::new(fixture.video_clip_id, vec![range(4, 5), range(1, 2)]),
        );

        let (track, _) = project.timeline().find_clip(fixture.video_clip_id).unwrap();
        let spans: Vec<(f64, f64)> = track
            .clips()
            .iter()
            .map(|clip| {
                (
                    clip.timeline_start.as_seconds(),
                    clip.timeline_end().as_seconds(),
                )
            })
            .collect();
        assert_eq!(
            spans,
            vec![(0.0, 1.0), (1.0, 3.0), (3.0, 4.0), (8.0, 10.0)],
            "three pieces end to end, then the title 2 s earlier"
        );
        assert_eq!(created.len(), 2);
        assert_eq!(start_of(&project, fixture.later_title_id), seconds(8));
        assert_eq!(
            start_of(&project, fixture.other_track_title_id),
            seconds(2),
            "other tracks do not move"
        );
    }

    #[test]
    fn parts_outside_the_clip_or_covering_it_are_refused_without_change() {
        let fixture = fixture();
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                RemoveClipParts::new(fixture.video_clip_id, vec![range(5, 8)])
            ),
            EditError::PartOutsideClip { .. }
        ));
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                RemoveClipParts::new(fixture.video_clip_id, vec![range(0, 6)])
            ),
            EditError::RemovalWouldEmptyClip { .. }
        ));
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                RemoveClipParts::new(ClipId::from_raw(99), vec![range(0, 1)])
            ),
            EditError::ClipNotFound { .. }
        ));
    }

    fn span_of_seconds(value: u64) -> TimeSpan {
        TimeSpan::from_whole_seconds(value)
    }

    fn clip_of(project: &Project, clip_id: ClipId) -> Clip {
        project.timeline().find_clip(clip_id).unwrap().1.clone()
    }

    fn source_start_of(project: &Project, clip_id: ClipId) -> Timestamp {
        match clip_of(project, clip_id).content {
            ClipContent::Media(segment) => segment.source_start,
            other => panic!("not a media clip: {other:?}"),
        }
    }

    fn ripple_trim(clip_id: ClipId, edge: ClipEdge, seconds: u64) -> RippleTrimClip {
        RippleTrimClip::new(clip_id, edge, span_of_seconds(seconds))
    }

    #[test]
    fn a_ripple_trim_of_the_end_moves_the_later_clips_of_the_track_only() {
        let fixture = fixture();

        let (shorter, created) = apply_and_check_revert(
            &fixture.project,
            ripple_trim(fixture.video_clip_id, ClipEdge::End, 4),
        );
        assert!(created.is_empty());
        let video = clip_of(&shorter, fixture.video_clip_id);
        assert_eq!(
            (video.timeline_start, video.timeline_end()),
            (seconds(0), seconds(4))
        );
        assert_eq!(source_start_of(&shorter, fixture.video_clip_id), seconds(0));
        assert_eq!(
            start_of(&shorter, fixture.later_title_id),
            seconds(8),
            "the gap before the title stays 4 s"
        );
        assert_eq!(
            start_of(&shorter, fixture.other_track_title_id),
            seconds(2),
            "other tracks do not move"
        );

        let (longer, _) = apply_and_check_revert(
            &shorter,
            ripple_trim(fixture.video_clip_id, ClipEdge::End, 9),
        );
        assert_eq!(
            clip_of(&longer, fixture.video_clip_id).timeline_end(),
            seconds(9)
        );
        assert_eq!(start_of(&longer, fixture.later_title_id), seconds(13));
    }

    #[test]
    fn a_ripple_trim_of_the_start_keeps_the_clip_in_place_and_begins_later_in_the_file() {
        let fixture = fixture();

        let (project, _) = apply_and_check_revert(
            &fixture.project,
            ripple_trim(fixture.video_clip_id, ClipEdge::Start, 4),
        );

        let video = clip_of(&project, fixture.video_clip_id);
        assert_eq!(
            (video.timeline_start, video.timeline_end()),
            (seconds(0), seconds(4)),
            "the clip still starts at 0 s, no gap before it"
        );
        assert_eq!(
            source_start_of(&project, fixture.video_clip_id),
            seconds(2),
            "the first 2 s of the file are cut"
        );
        assert_eq!(start_of(&project, fixture.later_title_id), seconds(8));
    }

    #[test]
    fn the_first_clip_grows_at_its_start_back_into_its_file_but_not_before_it() {
        let fixture = fixture();
        let (shortened, _) = apply_and_check_revert(
            &fixture.project,
            ripple_trim(fixture.video_clip_id, ClipEdge::Start, 4),
        );

        let (grown, _) = apply_and_check_revert(
            &shortened,
            ripple_trim(fixture.video_clip_id, ClipEdge::Start, 5),
        );

        let video = clip_of(&grown, fixture.video_clip_id);
        assert_eq!(
            (video.timeline_start, video.timeline_end()),
            (seconds(0), seconds(5))
        );
        assert_eq!(source_start_of(&grown, fixture.video_clip_id), seconds(1));
        assert_eq!(start_of(&grown, fixture.later_title_id), seconds(9));
        assert!(matches!(
            apply_expecting_error(
                &grown,
                ripple_trim(fixture.video_clip_id, ClipEdge::Start, 7)
            ),
            EditError::ExtendsBeforeSourceStart { .. }
        ));
    }

    #[test]
    fn subtitle_tracks_lose_the_moments_a_ripple_trim_removes_and_gain_those_it_adds() {
        let fixture = fixture();
        let (project, created) = apply_and_check_revert(
            &fixture.project,
            AddTrack::new(TrackKind::Subtitle, TrackPosition::Top),
        );
        let subtitle_track_id = created.first_track_id().unwrap();
        let cue = |start_second, end_second, text: &str| TimedSubtitleCue {
            start: seconds(start_second),
            end: seconds(end_second),
            text: text.to_string(),
        };
        let (project, _) = apply_and_check_revert(
            &project,
            AddSubtitleCues::new(
                subtitle_track_id,
                vec![cue(0, 1, "Cut"), cue(1, 3, "Shorter"), cue(7, 8, "Later")],
            ),
        );
        let cue_spans = |project: &Project| -> Vec<(u64, u64)> {
            project
                .require_track(subtitle_track_id)
                .unwrap()
                .clips()
                .iter()
                .map(|clip| {
                    (
                        clip.timeline_start.ticks() / Timestamp::from_whole_seconds(1).ticks(),
                        clip.timeline_end().ticks() / Timestamp::from_whole_seconds(1).ticks(),
                    )
                })
                .collect()
        };

        let (shortened, _) = apply_and_check_revert(
            &project,
            ripple_trim(fixture.video_clip_id, ClipEdge::Start, 4),
        );
        assert_eq!(
            cue_spans(&shortened),
            vec![(0, 1), (5, 6)],
            "the first 2 s are gone: the first cue with them, the second shorter, the third earlier"
        );

        let (lengthened, _) = apply_and_check_revert(
            &project,
            ripple_trim(fixture.video_clip_id, ClipEdge::End, 8),
        );
        assert_eq!(
            cue_spans(&lengthened),
            vec![(0, 1), (1, 3), (9, 10)],
            "2 s added at 6 s push the later cue"
        );
    }

    #[test]
    fn an_empty_or_unknown_clip_is_refused_without_change() {
        let fixture = fixture();
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                ripple_trim(fixture.video_clip_id, ClipEdge::End, 0)
            ),
            EditError::TrimWouldEmptyClip { .. }
        ));
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                ripple_trim(ClipId::from_raw(99), ClipEdge::Start, 1)
            ),
            EditError::ClipNotFound { .. }
        ));
    }
}

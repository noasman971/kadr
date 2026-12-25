//! Transitions on a phone's main track, without held pictures (decision record
//! 0154).
//!
//! During the transition at a cut, the clip before it goes on under the clip
//! after it. Its pictures come from two places:
//!
//! - what its file holds after its cut (its *handle*);
//! - when that is too short, pictures it **lends**: it ends earlier by the
//!   missing time and the later clips close up, so its last pictures play under
//!   the entering clip instead of alone before it. The edit gets shorter by as
//!   much: the two clips overlap.
//!
//! The clip remembers what it lent ([`Clip::lent_to_transition`]). Each change
//! starts by taking it back, then lends what the new duration needs, so a
//! transition changed ten times and removed leaves the clips as they were. What
//! cannot be taken back (the clip was trimmed meanwhile) is left out: giving
//! back never fails.
//!
//! Only the **main track**, the bottom video track, lends and closes up: the
//! other tracks of a phone, and every track of the computer, keep their clips
//! where they are. There, a transition is as long as the handle, and where
//! there is no handle at all the last picture is held as before (decision
//! record 0058).
//!
//! Moving the later clips follows the rule of a trim on the phone
//! ([`RippleTrimClip`]): the clips of the track and the subtitles move; titles
//! and music on other tracks stay.

use kadr_core::clip::{Clip, ClipContent};
use kadr_core::commands::{
    ClipEdge, RemoveTransitions, RippleTrimClip, SetClipTransition, SetLentPictures,
};
use kadr_core::cuts::{TransitionSelection, source_left_after_content, source_left_after_end};
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::timeline::{Track, TrackKind};
use kadr_core::transition::Transition;
use kadr_core::validation::reason_clip_takes_no_transition;
use kadr_engine::FramesNeverAnalysedByBlur;

use super::transitions::{
    EdgeChoice, TransitionChanges, TransitionSource, frames_never_analysed_notice,
    outcome_of_change, set_transition_at, transition_at_edge,
};
use super::{EditNotice, EditOutcome};

/// The longest transition the phone offers.
const LONGEST_TRANSITION: TimeSpan = TimeSpan::from_whole_seconds(5);
/// The shortest: with less room than that, there is no place for one.
const SHORTEST_TRANSITION: TimeSpan = TimeSpan::from_milliseconds(40);
/// What stays of a clip that lends pictures between its own two transitions.
const PART_KEPT_BETWEEN_TRANSITIONS: TimeSpan = TimeSpan::from_milliseconds(100);

/// `first` minus `second`, or nothing.
fn what_is_left(first: TimeSpan, second: TimeSpan) -> TimeSpan {
    first.checked_sub(second).unwrap_or(TimeSpan::ZERO)
}

/// Whether `track` is the phone's main track: the bottom video track.
pub(super) fn is_main_track(project: &Project, track: &Track) -> bool {
    project
        .timeline()
        .tracks()
        .iter()
        .find(|candidate| candidate.kind == TrackKind::Video)
        .is_some_and(|main_track| main_track.id == track.id)
}

/// What `clip` would show if it had `content` and ended at `end`; `None` when
/// it cannot end there ([`Clip::with_end_moved_to`]).
fn content_ending_at(clip: &Clip, content: &ClipContent, end: Timestamp) -> Option<ClipContent> {
    let duration = end
        .span_since(clip.timeline_start)
        .filter(|duration| !duration.is_zero())?;
    content.with_timeline_duration(duration)
}

/// The clip before a cut, and the pictures it can show past it.
struct ClipBeforeCut<'project> {
    project: &'project Project,
    clip: &'project Clip,
    /// What the clip shows once it has taken back what it lent. Only that: a
    /// whole clip can hold minutes of blur, and a view asks this of every clip.
    whole_content: ClipContent,
    /// The earliest moment it can end at by lending pictures: the end of
    /// `whole_content` when it cannot lend any.
    earliest_end: Timestamp,
}

impl<'project> ClipBeforeCut<'project> {
    /// The clip before a cut of `track`, keeping `kept_at_start` of its first
    /// moments (its own entry) out of what it lends.
    fn of(
        project: &'project Project,
        track: &Track,
        clip: &'project Clip,
        kept_at_start: TimeSpan,
    ) -> Self {
        let lends = is_main_track(project, track);
        let taken_back = if lends {
            source_left_after_end(project, clip).map_or(clip.lent_to_transition, |left| {
                clip.lent_to_transition.min(left)
            })
        } else {
            TimeSpan::ZERO
        };
        let whole_end = clip.timeline_end() + taken_back;
        let whole_content = content_ending_at(clip, &clip.content, whole_end)
            .unwrap_or_else(|| clip.content.clone());
        let whole_end = clip.timeline_start + whole_content.timeline_duration();
        let earliest_end = if lends {
            let kept_until = clip.timeline_start + kept_at_start + PART_KEPT_BETWEEN_TRANSITIONS;
            let frame_rate = project.settings().frame_rate;
            frame_rate
                .frame_start_at_or_after(kept_until)
                .min(whole_end)
        } else {
            whole_end
        };
        Self {
            project,
            clip,
            whole_content,
            earliest_end,
        }
    }

    fn whole_end(&self) -> Timestamp {
        self.clip.timeline_start + self.whole_content.timeline_duration()
    }

    /// How long it can go on past its cut if it ends at `end`; `None` without a
    /// limit (a photo, a freeze frame).
    fn pictures_after(&self, end: Timestamp) -> Option<TimeSpan> {
        content_ending_at(self.clip, &self.whole_content, end)
            .map_or(Some(TimeSpan::ZERO), |content| {
                source_left_after_content(self.project, &content)
            })
    }

    /// Whether, ending at `end`, it shows its own pictures for `duration`.
    fn has_pictures_for(&self, end: Timestamp, duration: TimeSpan) -> bool {
        self.pictures_after(end).is_none_or(|left| left >= duration)
    }

    /// The latest moment it can end at and still show `duration` of its
    /// pictures after it: its whole end, or the start of a frame before it.
    fn end_for(&self, duration: TimeSpan) -> Timestamp {
        if self.has_pictures_for(self.whole_end(), duration) {
            return self.whole_end();
        }
        let frame_rate = self.project.settings().frame_rate;
        let end_at = |frame: u64| {
            frame_rate
                .timestamp_of_frame(frame)
                .clamp(self.earliest_end, self.whole_end())
        };
        // The earlier it ends, the more pictures are left: the last frame that
        // is enough is between `enough` and `too_late`.
        let mut enough = frame_rate.frame_index_at(self.earliest_end);
        let mut too_late = frame_rate.frame_index_at(self.whole_end()) + 1;
        while enough + 1 < too_late {
            let middle = enough + (too_late - enough) / 2;
            if self.has_pictures_for(end_at(middle), duration) {
                enough = middle;
            } else {
                too_late = middle;
            }
        }
        end_at(enough)
    }
}

/// How long the entry of `clip` can last on its own side: its length, without
/// its exit nor, when it lends pictures to the next clip, the part it keeps.
fn room_for_entry(track: &Track, clip: &Clip) -> TimeSpan {
    let own_exit = if track.clip_touching_end_of(clip).is_some() {
        TimeSpan::ZERO
    } else {
        clip.exit_transition
            .map_or(TimeSpan::ZERO, |exit| exit.duration)
    };
    let kept = if clip.lent_to_transition.is_zero() {
        TimeSpan::ZERO
    } else {
        PART_KEPT_BETWEEN_TRANSITIONS
    };
    what_is_left(clip.timeline_duration(), own_exit + kept)
}

/// How long the entry of `clip` lasts.
fn entry_duration_of(clip: &Clip) -> TimeSpan {
    clip.entry_transition
        .map_or(TimeSpan::ZERO, |entry| entry.duration)
}

/// The longest transitions at the two edges of a clip that show only real
/// pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LongestTransitions {
    /// At its start: the cut before it, or a free start.
    pub(crate) at_start: TimeSpan,
    /// At its end: the cut after it (the start of the next clip), or a free end.
    pub(crate) at_end: TimeSpan,
}

impl LongestTransitions {
    /// Those of every clip of `track`, in order. At a cut, the longest one is
    /// the same seen from both clips: it is worked out once.
    pub(crate) fn of_track(project: &Project, track: &Track) -> Vec<Self> {
        let clips = track.clips();
        let takes_transition: Vec<bool> = clips
            .iter()
            .map(|clip| reason_clip_takes_no_transition(project, track, clip).is_none())
            .collect();
        let longest_entries: Vec<TimeSpan> = clips
            .iter()
            .map(|clip| longest_entry(project, track, clip))
            .collect();
        let is_cut_after = |index: usize| {
            clips
                .get(index + 1)
                .is_some_and(|next| next.timeline_start == clips[index].timeline_end())
        };
        (0..clips.len())
            .map(|index| Self {
                at_start: longest_entries[index],
                at_end: if is_cut_after(index) && takes_transition[index + 1] {
                    longest_entries[index + 1]
                } else if takes_transition[index] {
                    longest_exit(&clips[index])
                } else {
                    TimeSpan::ZERO
                },
            })
            .collect()
    }
}

/// The longest entry of `clip` showing only real pictures; zero when it takes
/// no transition.
fn longest_entry(project: &Project, track: &Track, clip: &Clip) -> TimeSpan {
    if reason_clip_takes_no_transition(project, track, clip).is_some() {
        return TimeSpan::ZERO;
    }
    let room = room_for_entry(track, clip).min(LONGEST_TRANSITION);
    let Some(clip_before) = track.clip_touching_start_of(clip) else {
        return room;
    };
    let before = ClipBeforeCut::of(project, track, clip_before, entry_duration_of(clip_before));
    before
        .pictures_after(before.earliest_end)
        .map_or(room, |pictures| room.min(pictures))
}

/// The longest exit of `clip` where nothing follows it.
fn longest_exit(clip: &Clip) -> TimeSpan {
    what_is_left(clip.timeline_duration(), entry_duration_of(clip)).min(LONGEST_TRANSITION)
}

/// What became of a transition asked for at one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// It is there, showing real pictures only.
    Placed,
    /// It is there; the clip before holds its last picture, having none left
    /// on a track that does not close up.
    PlacedWithHeldPicture,
    /// There is no room for one.
    NoRoom,
}

/// Puts `wanted` at the start of `clip_id`, shortened to `at_most` and to the
/// longest one showing only real pictures, borrowing from the clip before it
/// what its file does not have.
fn put_entry(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    wanted: Transition,
    at_most: TimeSpan,
) -> Result<Placement, EditError> {
    let project = transaction.project();
    let (track, clip) = project.require_clip(clip_id)?;
    let longest = longest_entry(project, track, clip);
    let clip_before = track.clip_touching_start_of(clip);
    // On a track that does not close up, a clip with nothing left holds its
    // last picture.
    let holds_picture =
        longest < SHORTEST_TRANSITION && clip_before.is_some() && !is_main_track(project, track);
    let longest = if holds_picture {
        room_for_entry(track, clip).min(LONGEST_TRANSITION)
    } else {
        longest
    };
    let duration = wanted.duration.min(at_most).min(longest);
    if longest < SHORTEST_TRANSITION || duration.is_zero() {
        return Ok(Placement::NoRoom);
    }
    if let Some(clip_before) = clip_before {
        let before = ClipBeforeCut::of(project, track, clip_before, entry_duration_of(clip_before));
        let new_end = before.end_for(duration);
        let lending = Lending::ending_at(&before, new_end);
        if is_main_track(project, track) {
            lending.apply(transaction)?;
        }
    }
    set_transition_at(
        transaction,
        clip_id,
        ClipEdge::Start,
        Transition { duration, ..wanted },
    )?;
    Ok(if holds_picture {
        Placement::PlacedWithHeldPicture
    } else {
        Placement::Placed
    })
}

/// A change of what a clip lends.
struct Lending {
    clip_id: ClipId,
    old_duration: TimeSpan,
    new_duration: TimeSpan,
    old_lent: TimeSpan,
    new_lent: TimeSpan,
}

impl Lending {
    /// The clip before the cut ends at `new_end`, lending the rest.
    fn ending_at(before: &ClipBeforeCut<'_>, new_end: Timestamp) -> Self {
        let span = |later: Timestamp, earlier| later.span_since(earlier).unwrap_or(TimeSpan::ZERO);
        Self {
            clip_id: before.clip.id,
            old_duration: before.clip.timeline_duration(),
            new_duration: span(new_end, before.clip.timeline_start),
            old_lent: before.clip.lent_to_transition,
            new_lent: span(before.whole_end(), new_end),
        }
    }

    fn apply(self, transaction: &mut Transaction<'_>) -> Result<(), EditError> {
        if self.new_duration != self.old_duration {
            transaction.execute(RippleTrimClip::new(
                self.clip_id,
                ClipEdge::End,
                self.new_duration,
            ))?;
        }
        if self.new_lent != self.old_lent || self.new_duration != self.old_duration {
            transaction.execute(SetLentPictures::new(self.clip_id, self.new_lent))?;
        }
        Ok(())
    }
}

/// Gives back to `clip_id` what it lent to the transition at its end, as far as
/// its file allows. Nothing on a track that does not close up.
fn take_back_lent_pictures(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
) -> Result<(), EditError> {
    let project = transaction.project();
    let (track, clip) = project.require_clip(clip_id)?;
    if clip.lent_to_transition.is_zero() || !is_main_track(project, track) {
        return Ok(());
    }
    let before = ClipBeforeCut::of(project, track, clip, TimeSpan::ZERO);
    let whole_end = before.whole_end();
    Lending::ending_at(&before, whole_end).apply(transaction)
}

/// The refusal when no transition fits.
fn no_room(selection: &TransitionSelection) -> EditError {
    EditError::NoPlaceForTransition {
        selection: selection.to_string(),
        reason: "the clips there are too short to show a transition".to_string(),
    }
}

/// Sets or changes the transition at one edge of a clip (at a cut, the cut's),
/// on real pictures only: the clip before the cut lends those its file does not
/// have, and the duration is shortened to the longest possible one.
///
/// # Errors
///
/// When the clip does not exist or takes no transition, or when there is no
/// room for one.
pub fn set_transition_at_cut(
    session: &mut EditSession,
    clip_id: ClipId,
    edge: EdgeChoice,
    changes: TransitionChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("setTransition", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let (holder_id, holder_edge, current) =
            transition_at_edge(transaction.project(), clip_id, edge.into())?;
        let wanted = changes.applied_to(current);
        let (track, holder) = transaction.project().require_clip(holder_id)?;
        if let Some(reason) = reason_clip_takes_no_transition(transaction.project(), track, holder)
        {
            return Err(EditError::NoPlaceForTransition {
                selection: TransitionSelection::Clips(vec![holder_id]).to_string(),
                reason,
            });
        }
        let has_room = match holder_edge {
            ClipEdge::Start => {
                put_entry(transaction, holder_id, wanted, LONGEST_TRANSITION)? != Placement::NoRoom
            }
            ClipEdge::End => {
                let longest = longest_exit(holder);
                let duration = wanted.duration.min(longest);
                let has_room = longest >= SHORTEST_TRANSITION;
                if has_room {
                    set_transition_at(
                        transaction,
                        holder_id,
                        ClipEdge::End,
                        Transition { duration, ..wanted },
                    )?;
                }
                has_room
            }
        };
        if !has_room {
            return Err(no_room(&TransitionSelection::ClipStarts(vec![holder_id])));
        }
        Ok(outcome_of_change(
            &never_analysed_before,
            transaction.project(),
        ))
    })
}

/// Removes the transition at one edge of a clip (at a cut, the cut's), and
/// gives the clip before the cut the pictures it lent.
///
/// # Errors
///
/// When the clip does not exist or has no transition there.
pub fn remove_transition_at_cut(
    session: &mut EditSession,
    clip_id: ClipId,
    edge: EdgeChoice,
) -> Result<EditOutcome, EditError> {
    session.transaction("removeTransition", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let (holder_id, holder_edge, _) =
            transition_at_edge(transaction.project(), clip_id, edge.into())?;
        match holder_edge {
            ClipEdge::Start => remove_entry(transaction, holder_id)?,
            ClipEdge::End => {
                let (_, holder) = transaction.project().require_clip(holder_id)?;
                if holder.exit_transition.is_none() {
                    return Err(EditError::NoTransitionToRemove {
                        selection: TransitionSelection::Clips(vec![holder_id]).to_string(),
                    });
                }
                transaction.execute(SetClipTransition::new(holder_id, ClipEdge::End, None))?;
            }
        }
        Ok(outcome_of_change(
            &never_analysed_before,
            transaction.project(),
        ))
    })
}

/// Removes the transition at the start of `clip_id`, if any, and gives back
/// what the clip before it lent.
fn remove_entry(transaction: &mut Transaction<'_>, clip_id: ClipId) -> Result<(), EditError> {
    let (track, clip) = transaction.project().require_clip(clip_id)?;
    let lender_id = track
        .clip_touching_start_of(clip)
        .filter(|before| !before.lent_to_transition.is_zero())
        .map(|before| before.id);
    // Without anything to give back, a missing transition is refused.
    if clip.entry_transition.is_some() || lender_id.is_none() {
        transaction.execute(RemoveTransitions::new(TransitionSelection::ClipStarts(
            vec![clip_id],
        )))?;
    }
    if let Some(lender_id) = lender_id {
        take_back_lent_pictures(transaction, lender_id)?;
    }
    Ok(())
}

/// The same where there may be no transition: nothing changes then.
pub(super) fn remove_entry_if_any(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
) -> Result<(), EditError> {
    let (track, clip) = transaction.project().require_clip(clip_id)?;
    let was_lent_pictures = track
        .clip_touching_start_of(clip)
        .is_some_and(|before| !before.lent_to_transition.is_zero());
    if clip.entry_transition.is_some() || was_lent_pictures {
        remove_entry(transaction, clip_id)?;
    }
    Ok(())
}

/// The clips of a track that start at a cut, in time order.
fn clips_after_cuts(track: &Track) -> Vec<ClipId> {
    track
        .clips()
        .iter()
        .filter(|clip| track.clip_touching_start_of(clip).is_some())
        .map(|clip| clip.id)
        .collect()
}

/// The longest entry a clip should take when the cut after it gets the same
/// transition: what the clip lends there is kept for it, up to half the clip.
fn share_of_entry(
    project: &Project,
    clip_id: ClipId,
    wanted: TimeSpan,
) -> Result<TimeSpan, EditError> {
    let (track, clip) = project.require_clip(clip_id)?;
    let next_takes_one = track
        .clip_touching_end_of(clip)
        .is_some_and(|next| reason_clip_takes_no_transition(project, track, next).is_none());
    if !next_takes_one || !is_main_track(project, track) {
        return Ok(LONGEST_TRANSITION);
    }
    let before = ClipBeforeCut::of(project, track, clip, TimeSpan::ZERO);
    let span_until = |end: Timestamp| {
        what_is_left(
            end.span_since(clip.timeline_start)
                .unwrap_or(TimeSpan::ZERO),
            PART_KEPT_BETWEEN_TRANSITIONS,
        )
    };
    let half = span_until(before.whole_end()).scaled_by_ratio(1, 2);
    let end_after_lending = before.end_for(wanted);
    if end_after_lending == before.whole_end() {
        return Ok(LONGEST_TRANSITION);
    }
    Ok(span_until(end_after_lending).max(half))
}

/// Puts the same transition at every cut of a track, each shortened to the
/// longest one its own clips allow; a cut with no room for one is skipped.
///
/// # Errors
///
/// When the track or the edge to copy does not exist, or no cut can take one.
pub fn apply_transition_at_every_cut(
    session: &mut EditSession,
    track_id: TrackId,
    source: TransitionSource,
) -> Result<EditOutcome, EditError> {
    let selection = TransitionSelection::Tracks(vec![track_id]);
    session.transaction("applyTransitionToCuts", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let wanted = source.transition_in(transaction.project(), &selection)?;
        let clip_ids = clips_after_cuts(transaction.project().require_track(track_id)?);
        let (mut cut_count, mut held_frame_cut_count, mut skipped_cut_count) = (0, 0, 0);
        for clip_id in clip_ids {
            let project = transaction.project();
            let (track, clip) = project.require_clip(clip_id)?;
            let placement = if reason_clip_takes_no_transition(project, track, clip).is_some() {
                Placement::NoRoom
            } else {
                let at_most = share_of_entry(project, clip_id, wanted.duration)?;
                put_entry(transaction, clip_id, wanted, at_most)?
            };
            match placement {
                Placement::Placed => cut_count += 1,
                Placement::PlacedWithHeldPicture => {
                    cut_count += 1;
                    held_frame_cut_count += 1;
                }
                Placement::NoRoom => skipped_cut_count += 1,
            }
        }
        if cut_count == 0 {
            return Err(no_room(&selection));
        }
        let mut notices = vec![EditNotice::TransitionsApplied {
            cut_count,
            held_frame_cut_count,
            skipped_cut_count,
        }];
        notices.extend(frames_never_analysed_notice(
            &never_analysed_before,
            transaction.project(),
        ));
        Ok(EditOutcome {
            notices,
            ..EditOutcome::default()
        })
    })
}

/// Removes the transitions at every cut of a track, giving back every picture
/// lent. Those at the free edges of the track stay.
///
/// # Errors
///
/// When the track does not exist or none of its cuts has a transition.
pub fn remove_transitions_at_every_cut(
    session: &mut EditSession,
    track_id: TrackId,
) -> Result<EditOutcome, EditError> {
    session.transaction("removeTransitions", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let track = transaction.project().require_track(track_id)?;
        let has_something_to_remove = |clip: &Clip| {
            clip.entry_transition.is_some()
                || track
                    .clip_touching_start_of(clip)
                    .is_some_and(|before| !before.lent_to_transition.is_zero())
        };
        let clip_ids: Vec<ClipId> = track
            .clips()
            .iter()
            .filter(|clip| track.clip_touching_start_of(clip).is_some())
            .filter(|clip| has_something_to_remove(clip))
            .map(|clip| clip.id)
            .collect();
        if clip_ids.is_empty() {
            return Err(EditError::NoTransitionToRemove {
                selection: TransitionSelection::Tracks(vec![track_id]).to_string(),
            });
        }
        for clip_id in clip_ids {
            remove_entry(transaction, clip_id)?;
        }
        Ok(outcome_of_change(
            &never_analysed_before,
            transaction.project(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::{EditRequest, apply_edit_request};
    use kadr_core::clip::{PlaybackDirection, PlaybackSpeed};
    use kadr_core::commands::{
        AddClip, AddSubtitleCues, AddTrack, CreatedObjectsExt, ImportMedia, SetClipDirection,
        SetClipSpeed, SetClipSpeedRamp, SplitClip, TrackPosition,
    };
    use kadr_core::cuts::find_cuts;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::speed_ramp::SpeedRampPreset;
    use kadr_core::subtitle::TimedSubtitleCue;
    use kadr_core::time::FrameRate;
    use kadr_core::transition::{TransitionKind, TransitionStyle};
    use serde_json::json;

    fn milliseconds(value: u64) -> TimeSpan {
        TimeSpan::from_milliseconds(value)
    }

    fn at(value: u64) -> Timestamp {
        Timestamp::from_milliseconds(value)
    }

    /// A timeline whose main track is filled clip after clip with parts of a
    /// four-second video, or with a photo.
    struct Timeline {
        session: EditSession,
        track_id: TrackId,
        video_id: kadr_core::ids::MediaAssetId,
        photo_id: kadr_core::ids::MediaAssetId,
    }

    impl Timeline {
        fn new() -> Self {
            let mut session =
                EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
            let mut import = |name: &str, kind, duration| {
                session
                    .execute(ImportMedia::new(MediaAssetDescription {
                        file_path: format!("C:/media/{name}").into(),
                        display_name: name.to_string(),
                        kind,
                        duration,
                        picture_size: Some(PictureSize {
                            width_in_pixels: 1920,
                            height_in_pixels: 1080,
                        }),
                        frame_rate: Some(FrameRate::FPS_30),
                        audio_format: None,
                    }))
                    .unwrap()
                    .first_media_asset_id()
                    .unwrap()
            };
            let video_id = import("video.mp4", MediaKind::Video, Some(milliseconds(4_000)));
            let photo_id = import("photo.jpg", MediaKind::Image, None);
            let track_id = add_video_track(&mut session);
            Self {
                session,
                track_id,
                video_id,
                photo_id,
            }
        }

        fn end_of_track(&self) -> Timestamp {
            let track = self.session.project().require_track(self.track_id).unwrap();
            track
                .clips()
                .last()
                .map_or(Timestamp::ZERO, Clip::timeline_end)
        }

        fn add(&mut self, media_id: kadr_core::ids::MediaAssetId, from: u64, to: u64) -> ClipId {
            let start = self.end_of_track();
            self.session
                .execute(AddClip::media(
                    self.track_id,
                    media_id,
                    at(from),
                    at(to),
                    start,
                ))
                .unwrap()
                .first_clip_id()
                .unwrap()
        }

        /// The video from `from` to `to` (milliseconds of the file), at the end.
        fn add_video(&mut self, from: u64, to: u64) -> ClipId {
            self.add(self.video_id, from, to)
        }

        fn clip(&self, clip_id: ClipId) -> &Clip {
            self.session.project().require_clip(clip_id).unwrap().1
        }

        /// Start and end of a clip, in milliseconds.
        fn range(&self, clip_id: ClipId) -> (u64, u64) {
            let clip = self.clip(clip_id);
            let in_milliseconds = |time: Timestamp| (time.as_seconds() * 1_000.0).round() as u64;
            (
                in_milliseconds(clip.timeline_start),
                in_milliseconds(clip.timeline_end()),
            )
        }

        fn lent(&self, clip_id: ClipId) -> TimeSpan {
            self.clip(clip_id).lent_to_transition
        }

        fn entry(&self, clip_id: ClipId) -> Option<TimeSpan> {
            self.clip(clip_id).entry_transition.map(|t| t.duration)
        }

        fn longest(&self, clip_id: ClipId) -> LongestTransitions {
            let project = self.session.project();
            let (track, clip) = project.require_clip(clip_id).unwrap();
            let index = track.clips().iter().position(|other| other.id == clip.id);
            LongestTransitions::of_track(project, track)[index.unwrap()]
        }

        fn set(&mut self, clip_id: ClipId, duration: TimeSpan) -> Result<EditOutcome, EditError> {
            set_transition_at_cut(
                &mut self.session,
                clip_id,
                EdgeChoice::Start,
                TransitionChanges {
                    duration_ticks: Some(duration.ticks()),
                    ..TransitionChanges::default()
                },
            )
        }

        fn remove(&mut self, clip_id: ClipId) {
            remove_transition_at_cut(&mut self.session, clip_id, EdgeChoice::Start).unwrap();
        }

        /// No transition of the timeline holds a picture.
        fn assert_no_picture_is_held(&self) {
            let project = self.session.project();
            for cut in find_cuts(project, &TransitionSelection::WholeTimeline).unwrap() {
                assert_eq!(cut.held_frame_duration(project), TimeSpan::ZERO, "{cut:?}");
            }
        }
    }

    fn add_video_track(session: &mut EditSession) -> TrackId {
        session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap()
    }

    /// The timeline without the counter of identifiers.
    fn timeline_of(session: &EditSession) -> kadr_core::timeline::Timeline {
        session.project().timeline().clone()
    }

    #[test]
    fn a_whole_clip_lends_its_last_pictures_and_gets_them_back() {
        let mut timeline = Timeline::new();
        let first = timeline.add_video(0, 4_000);
        let second = timeline.add_video(0, 4_000);
        let third = timeline.add_video(1_000, 2_000);
        let before = timeline_of(&timeline.session);
        // Nothing left in the file; 100 ms (three frames) stay.
        assert_eq!(timeline.longest(second).at_start, milliseconds(3_900));
        assert_eq!(timeline.longest(first).at_end, milliseconds(3_900));

        timeline.set(second, milliseconds(1_000)).unwrap();
        assert_eq!(timeline.entry(second), Some(milliseconds(1_000)));
        assert_eq!(timeline.range(first), (0, 3_000));
        assert_eq!(timeline.range(second), (3_000, 7_000));
        assert_eq!(timeline.range(third), (7_000, 8_000));
        assert_eq!(timeline.lent(first), milliseconds(1_000));
        // The longest does not depend on what is borrowed now.
        assert_eq!(timeline.longest(second).at_start, milliseconds(3_900));
        timeline.assert_no_picture_is_held();

        // Shorter: half is given back. The style alone: nothing moves.
        timeline.set(second, milliseconds(500)).unwrap();
        assert_eq!(timeline.range(first), (0, 3_500));
        assert_eq!(timeline.lent(first), milliseconds(500));
        set_transition_at_cut(
            &mut timeline.session,
            first,
            EdgeChoice::End,
            TransitionChanges {
                kind: Some(super::super::TransitionKindChoice(TransitionKind::Spin)),
                ..TransitionChanges::default()
            },
        )
        .unwrap();
        assert_eq!(timeline.range(first), (0, 3_500));
        assert_eq!(
            timeline.clip(second).entry_transition.unwrap().style,
            TransitionStyle::Spin
        );

        timeline.remove(second);
        assert_eq!(timeline_of(&timeline.session), before);
    }

    #[test]
    fn a_handle_is_used_before_anything_is_borrowed() {
        let mut timeline = Timeline::new();
        // Two seconds shown, two left in the file.
        let first = timeline.add_video(0, 2_000);
        let second = timeline.add_video(0, 4_000);
        timeline.set(second, milliseconds(1_500)).unwrap();
        assert_eq!(timeline.range(first), (0, 2_000));
        assert_eq!(timeline.lent(first), TimeSpan::ZERO);

        timeline.set(second, milliseconds(3_000)).unwrap();
        assert_eq!(timeline.range(first), (0, 1_000));
        assert_eq!(timeline.lent(first), milliseconds(1_000));
        timeline.assert_no_picture_is_held();

        // More than possible: the longest, which leaves 100 ms alone.
        timeline.set(second, milliseconds(60_000)).unwrap();
        assert_eq!(timeline.entry(second), Some(milliseconds(3_900)));
        assert_eq!(timeline.range(first), (0, 100));
        timeline.assert_no_picture_is_held();
    }

    #[test]
    fn speed_direction_and_speed_curves_are_followed() {
        type ClipChange = fn(&mut Timeline, ClipId);
        let changes: [(&str, ClipChange); 3] = [
            ("twice as fast", |timeline, clip_id| {
                let speed = PlaybackSpeed::from_multiplier(2.0).unwrap();
                timeline
                    .session
                    .execute(SetClipSpeed::new(clip_id, speed))
                    .unwrap();
            }),
            ("backwards", |timeline, clip_id| {
                timeline
                    .session
                    .execute(SetClipDirection::new(clip_id, PlaybackDirection::Reversed))
                    .unwrap();
            }),
            ("a speed curve", |timeline, clip_id| {
                let shape = SpeedRampPreset::Montage.shape();
                timeline
                    .session
                    .execute(SetClipSpeedRamp::new(clip_id, Some(shape)))
                    .unwrap();
            }),
        ];
        for (name, change) in changes {
            let mut timeline = Timeline::new();
            // The last clip is changed alone, then the next one is added after it.
            let first = timeline.add_video(0, 4_000);
            change(&mut timeline, first);
            let second = timeline.add_video(0, 4_000);
            let (_, old_end) = timeline.range(first);
            let source_before = timeline.clip(first).content.clone();

            timeline.set(second, milliseconds(500)).unwrap();
            let (_, new_end) = timeline.range(first);
            assert!(
                (490..=540).contains(&(old_end - new_end)),
                "{name}: {old_end} then {new_end}"
            );
            timeline.assert_no_picture_is_held();

            timeline.remove(second);
            assert_eq!(timeline.range(first).1, old_end, "{name}");
            assert_eq!(timeline.clip(first).content, source_before, "{name}");
        }
    }

    #[test]
    fn a_photo_is_shown_as_long_as_needed() {
        let mut timeline = Timeline::new();
        let photo = timeline.add(timeline.photo_id, 0, 3_000);
        let video = timeline.add_video(0, 4_000);
        let last_photo = timeline.add(timeline.photo_id, 0, 9_000);
        assert_eq!(timeline.longest(video).at_start, milliseconds(4_000));
        // Never more than five seconds, nor than the video before can show.
        assert_eq!(timeline.longest(last_photo).at_start, milliseconds(3_900));
        assert_eq!(timeline.longest(last_photo).at_end, milliseconds(5_000));

        timeline.set(video, milliseconds(2_000)).unwrap();
        assert_eq!(timeline.range(photo), (0, 3_000));
        assert_eq!(timeline.lent(photo), TimeSpan::ZERO);
    }

    #[test]
    fn a_clip_between_two_transitions_keeps_a_part_of_its_own() {
        let mut timeline = Timeline::new();
        let first = timeline.add_video(0, 4_000);
        let middle = timeline.add_video(3_000, 4_000);
        let last = timeline.add_video(0, 4_000);
        timeline.set(middle, milliseconds(500)).unwrap();
        // One second, 500 ms of entry and 100 ms kept.
        assert_eq!(timeline.longest(last).at_start, milliseconds(400));
        timeline.set(last, milliseconds(2_000)).unwrap();
        assert_eq!(timeline.entry(last), Some(milliseconds(400)));
        assert_eq!(timeline.range(middle), (3_500, 4_100));
        // The first cut is now limited by what the middle clip lent.
        assert_eq!(timeline.longest(middle).at_start, milliseconds(500));
        timeline.assert_no_picture_is_held();

        timeline.remove(middle);
        timeline.remove(last);
        assert_eq!(timeline.range(first), (0, 4_000));
        assert_eq!(timeline.range(middle), (4_000, 5_000));
        assert_eq!(timeline.range(last), (5_000, 9_000));
    }

    #[test]
    fn each_change_is_one_exact_undo_step() {
        let mut timeline = Timeline::new();
        let first = timeline.add_video(0, 4_000);
        let second = timeline.add_video(0, 4_000);
        let third = timeline.add_video(0, 4_000);
        let mut states = vec![timeline.session.project().clone()];
        timeline.set(second, milliseconds(1_200)).unwrap();
        states.push(timeline.session.project().clone());
        timeline.set(third, milliseconds(700)).unwrap();
        states.push(timeline.session.project().clone());
        timeline.set(second, milliseconds(300)).unwrap();
        states.push(timeline.session.project().clone());
        timeline.remove(second);
        states.push(timeline.session.project().clone());
        remove_transitions_at_every_cut(&mut timeline.session, timeline.track_id).unwrap();
        assert_eq!(timeline.range(first), (0, 4_000));
        assert_eq!(timeline.range(third), (8_000, 12_000));
        let last_state = timeline.session.project().clone();

        for state in states.iter().rev() {
            timeline.session.undo().unwrap();
            assert_eq!(timeline.session.project(), state);
        }
        for state in states.iter().skip(1).chain([&last_state]) {
            timeline.session.redo().unwrap();
            assert_eq!(timeline.session.project(), state);
        }
    }

    #[test]
    fn a_clip_changed_meanwhile_gets_back_what_its_file_has() {
        // Made longer again by hand: nothing more to give back.
        let mut timeline = Timeline::new();
        let first = timeline.add_video(0, 4_000);
        let second = timeline.add_video(0, 4_000);
        timeline.set(second, milliseconds(1_000)).unwrap();
        timeline
            .session
            .execute(RippleTrimClip::new(
                first,
                ClipEdge::End,
                milliseconds(4_000),
            ))
            .unwrap();
        timeline.remove(second);
        assert_eq!(timeline.range(first), (0, 4_000));

        // Cut in two: the second part, which touches the cut, gets it back.
        timeline.set(second, milliseconds(1_000)).unwrap();
        let second_part = timeline
            .session
            .execute(SplitClip::new(first, at(1_000)))
            .unwrap()
            .first_clip_id()
            .unwrap();
        timeline.remove(second);
        assert_eq!(timeline.range(first), (0, 1_000));
        assert_eq!(timeline.range(second_part), (1_000, 4_000));
        assert_eq!(timeline.range(second), (4_000, 8_000));

        // Shortened at its end: what was lent comes back, no more.
        timeline.set(second, milliseconds(1_000)).unwrap();
        timeline
            .session
            .execute(RippleTrimClip::new(
                second_part,
                ClipEdge::End,
                milliseconds(500),
            ))
            .unwrap();
        timeline.remove(second);
        assert_eq!(timeline.range(second_part), (1_000, 2_500));
    }

    #[test]
    fn free_edges_take_transitions_as_long_as_the_clip() {
        let mut timeline = Timeline::new();
        let only = timeline.add_video(0, 2_000);
        assert_eq!(timeline.longest(only).at_start, milliseconds(2_000));
        timeline.set(only, milliseconds(1_500)).unwrap();
        assert_eq!(timeline.longest(only).at_end, milliseconds(500));
        set_transition_at_cut(
            &mut timeline.session,
            only,
            EdgeChoice::End,
            TransitionChanges {
                duration_ticks: Some(milliseconds(3_000).ticks()),
                ..TransitionChanges::default()
            },
        )
        .unwrap();
        let exit = timeline.clip(only).exit_transition.unwrap();
        assert_eq!(exit.duration, milliseconds(500));
        assert_eq!(timeline.range(only), (0, 2_000));
        remove_transition_at_cut(&mut timeline.session, only, EdgeChoice::End).unwrap();
        assert_eq!(timeline.clip(only).exit_transition, None);
        assert!(remove_transition_at_cut(&mut timeline.session, only, EdgeChoice::End).is_err());
    }

    #[test]
    fn every_cut_gets_the_longest_its_clips_allow() {
        let mut timeline = Timeline::new();
        let first = timeline.add_video(0, 4_000);
        let short = timeline.add_video(3_400, 4_000);
        let tiny = timeline.add_video(3_900, 4_000);
        let last = timeline.add_video(0, 4_000);
        let before = timeline_of(&timeline.session);
        let apply = |timeline: &mut Timeline| {
            apply_transition_at_every_cut(
                &mut timeline.session,
                timeline.track_id,
                TransitionSource::Chosen {
                    kind: super::super::TransitionKindChoice(TransitionKind::WhipPan),
                    direction: None,
                    duration_ticks: milliseconds(800).ticks(),
                },
            )
            .unwrap()
        };
        let outcome = apply(&mut timeline);
        // The short clip shares itself between its two cuts; the tiny one has
        // nothing to lend to the last cut.
        assert_eq!(
            outcome.notices,
            vec![EditNotice::TransitionsApplied {
                cut_count: 2,
                held_frame_cut_count: 0,
                skipped_cut_count: 1,
            }]
        );
        assert_eq!(timeline.entry(short), Some(milliseconds(250)));
        assert!(timeline.entry(tiny).is_some());
        assert_eq!(timeline.entry(last), None);
        timeline.assert_no_picture_is_held();

        // Again: nothing changes. Removed: as before.
        let applied = timeline_of(&timeline.session);
        apply(&mut timeline);
        assert_eq!(timeline_of(&timeline.session), applied);
        remove_transitions_at_every_cut(&mut timeline.session, timeline.track_id).unwrap();
        assert_eq!(timeline_of(&timeline.session), before);
        assert!(remove_transitions_at_every_cut(&mut timeline.session, timeline.track_id).is_err());
        assert_eq!(timeline.range(first), (0, 4_000));
    }

    #[test]
    fn other_tracks_never_move_and_hold_a_picture_only_without_a_handle() {
        let mut timeline = Timeline::new();
        timeline.add_video(0, 4_000);
        timeline.track_id = add_video_track(&mut timeline.session);
        let first = timeline.add_video(0, 3_000);
        let second = timeline.add_video(0, 4_000);
        let third = timeline.add_video(0, 4_000);
        // One second left in the file, then nothing.
        assert_eq!(timeline.longest(second).at_start, milliseconds(1_000));
        assert_eq!(timeline.longest(third).at_start, TimeSpan::ZERO);
        timeline.set(second, milliseconds(2_000)).unwrap();
        timeline.set(third, milliseconds(2_000)).unwrap();
        assert_eq!(timeline.entry(second), Some(milliseconds(1_000)));
        assert_eq!(timeline.entry(third), Some(milliseconds(2_000)));
        assert_eq!(timeline.range(first), (0, 3_000));
        assert_eq!(timeline.range(third), (7_000, 11_000));
    }

    #[test]
    fn subtitles_follow_like_a_trim() {
        let mut timeline = Timeline::new();
        timeline.add_video(0, 4_000);
        let second = timeline.add_video(0, 4_000);
        let subtitles = timeline
            .session
            .execute(AddTrack::new(TrackKind::Subtitle, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        timeline
            .session
            .execute(AddSubtitleCues::new(
                subtitles,
                vec![TimedSubtitleCue {
                    start: at(5_000),
                    end: at(6_000),
                    text: "Hello".to_string(),
                }],
            ))
            .unwrap();
        let cue_start = |timeline: &Timeline| {
            let track = timeline.session.project().require_track(subtitles).unwrap();
            track.clips()[0].timeline_start
        };
        timeline.set(second, milliseconds(1_000)).unwrap();
        assert_eq!(cue_start(&timeline), at(4_000));
        timeline.remove(second);
        assert_eq!(cue_start(&timeline), at(5_000));
    }

    #[test]
    fn a_clip_too_short_for_a_transition_refuses_it() {
        let mut timeline = Timeline::new();
        timeline.add_video(3_900, 4_000);
        let second = timeline.add_video(0, 4_000);
        assert_eq!(timeline.longest(second).at_start, TimeSpan::ZERO);
        let before = timeline.session.project().clone();
        let error = timeline.set(second, milliseconds(500)).unwrap_err();
        assert!(matches!(error, EditError::NoPlaceForTransition { .. }));
        assert_eq!(timeline.session.project(), &before);
    }

    #[test]
    fn the_requests_are_read_as_the_front_end_sends_them() {
        let mut timeline = Timeline::new();
        let first = timeline.add_video(0, 4_000);
        let second = timeline.add_video(0, 4_000);
        let track_id = timeline.track_id;
        let mut send = |request: serde_json::Value| {
            let request: EditRequest = serde_json::from_value(request).unwrap();
            apply_edit_request(&mut timeline.session, &mut false, &request).unwrap();
            timeline.session.project().clone()
        };
        let project = send(json!({
            "type": "setTransitionAtCut", "clipId": second.raw(), "edge": "start",
            "changes": { "kind": "splitDoors", "direction": "vertical" }
        }));
        let (_, clip) = project.require_clip(second).unwrap();
        let transition = clip.entry_transition.unwrap();
        assert_eq!(transition.duration, milliseconds(500));
        assert_eq!(transition.style.kind(), TransitionKind::SplitDoors);
        send(json!({ "type": "removeTransitionAtCut", "clipId": first.raw(), "edge": "end" }));
        let project = send(json!({
            "type": "applyTransitionAtEveryCut", "trackId": track_id.raw(),
            "source": { "type": "chosen", "kind": "blink", "direction": null,
                        "durationTicks": milliseconds(400).ticks() }
        }));
        let (_, clip) = project.require_clip(first).unwrap();
        assert_eq!(clip.lent_to_transition, milliseconds(400));
        let project =
            send(json!({ "type": "removeTransitionsAtEveryCut", "trackId": track_id.raw() }));
        let (_, clip) = project.require_clip(second).unwrap();
        assert_eq!(clip.entry_transition, None);
    }
}

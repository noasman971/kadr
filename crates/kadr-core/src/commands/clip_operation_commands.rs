//! The clip operations of a modern editor (phase 8m): duplicate a clip, replace
//! what it shows, freeze one of its pictures, and remove clips closing the gaps
//! they leave.

use std::collections::{BTreeMap, HashSet};

use super::clip_commands::{insert_clip_on_track, remove_clip_from_its_track};
use super::subtitle_commands::{
    replace_track_clips, subtitle_cues_with_time_inserted, subtitle_cues_without_time,
};
use super::{
    ClipChangeRecord, CreatedObject, EditCommand, IdAllocatorRecord, object_vanished,
    revert_without_apply,
};
use crate::clip::{Clip, ClipContent, MediaSegment, PlaybackSpeed};
use crate::effect::{Effect, EffectKind};
use crate::error::EditError;
use crate::ids::{ClipId, MediaAssetId, TrackId};
use crate::media_asset::MediaKind;
use crate::project::Project;
use crate::sound_fades::SoundFades;
use crate::time::{TimeRange, TimeSpan, Timestamp};
use crate::timeline::{Track, TrackKind};

// ----- Duplicate -----

/// The earliest start at or after `earliest_start` where a clip lasting
/// `duration` fits on `track` without touching any other clip's time: right
/// there when it is free, otherwise after the first clip in the way that
/// leaves enough room, possibly after the track's last clip.
pub fn first_free_start_on_track(
    track: &Track,
    earliest_start: Timestamp,
    duration: TimeSpan,
) -> Timestamp {
    let mut candidate = earliest_start;
    for clip in track.clips() {
        if clip.timeline_end() <= candidate {
            continue;
        }
        if candidate + duration <= clip.timeline_start {
            break;
        }
        candidate = candidate.max(clip.timeline_end());
    }
    candidate
}

/// Copies a clip with everything it has (content, settings, keyframes,
/// effects with their analyses, transitions), as one undo step.
///
/// The copy goes on the **same track**, right after the original when that
/// place is free, otherwise at the first moment after it where it fits
/// ([`first_free_start_on_track`]): nothing else moves (decision record
/// 0095). The copy and its effects get new identifiers.
#[derive(Debug)]
pub struct DuplicateClip {
    clip_id: ClipId,
    id_allocator_record: IdAllocatorRecord,
    created_clip_id: Option<ClipId>,
}

impl DuplicateClip {
    /// Prepares the copy.
    pub fn new(clip_id: ClipId) -> Self {
        Self {
            clip_id,
            id_allocator_record: IdAllocatorRecord::default(),
            created_clip_id: None,
        }
    }
}

impl EditCommand for DuplicateClip {
    fn label(&self) -> String {
        format!("Duplicate clip {}", self.clip_id)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (track, clip) = project.require_clip(self.clip_id)?;
        let track_id = track.id;
        let start = first_free_start_on_track(track, clip.timeline_end(), clip.timeline_duration());
        let mut id_allocator_after_copy = project.id_allocator();
        let copy = clip.copy_with_new_identifiers(start, &mut id_allocator_after_copy);
        let copy_id = copy.id;

        self.id_allocator_record.remember(project);
        *project.id_allocator_mut() = id_allocator_after_copy;
        insert_clip_on_track(project, track_id, copy)?;
        self.created_clip_id = Some(copy_id);
        Ok(vec![CreatedObject::Clip(copy_id)])
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        let copy_id = self
            .created_clip_id
            .take()
            .ok_or_else(|| revert_without_apply(&label))?;
        remove_clip_from_its_track(project, copy_id)?;
        self.id_allocator_record.restore(project, &label)
    }
}

// ----- Replace the media -----

/// What replacing a clip's media changes, worked out before the change so that
/// interfaces can tell the user (decision record 0096).
///
/// The clip keeps its place, its settings (position, scale, rotation, crop,
/// flips, opacity, volume, keyframes, colour, LUT, speed and its pitch choice,
/// sound effects) and its transitions. It shows the new media from `source_start` (its beginning by
/// default) for as long as it lasts; when the new media ends sooner, the clip
/// gets shorter: its end moves earlier, nothing else moves. Tracked blurs and
/// stabilisations are **removed**: they were measured on the old pictures and
/// would hide or steady the wrong places. A new media without a picture (a
/// sound on an audio track) also drops the effects, transitions and flips that
/// need one; a new media without sound (a picture) drops the sound fades and
/// sound effects. Beat markers are always dropped: they were found in the old
/// media's sound.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaReplacement {
    /// The clip as it will be.
    pub new_version: Clip,
    /// The effects removed, in their order on the clip.
    pub removed_effects: Vec<Effect>,
    /// How long the clip lasted, when the new media ended sooner and the clip
    /// got shorter.
    pub shortened_from: Option<TimeSpan>,
}

impl MediaReplacement {
    /// What showing `media_asset_id` from `source_start` would make of clip
    /// `clip_id`.
    ///
    /// # Errors
    ///
    /// Fails when the clip or the media does not exist, the clip shows no
    /// media file (a text, a subtitle cue) or is a freeze frame, it already
    /// shows that media, the media cannot go on the clip's track, or the new
    /// media ends at or before `source_start`.
    pub fn plan(
        project: &Project,
        clip_id: ClipId,
        media_asset_id: MediaAssetId,
        source_start: Timestamp,
    ) -> Result<Self, EditError> {
        let (track, clip) = project.require_clip(clip_id)?;
        let new_media = project.require_media_asset(media_asset_id)?;
        let does_not_fit = |reason: &str| EditError::ReplacementDoesNotFit {
            clip_id,
            media_asset_id,
            reason: reason.to_string(),
        };
        let segment = match &clip.content {
            ClipContent::Media(segment) => segment,
            ClipContent::FrozenFrame(_) => {
                return Err(does_not_fit(
                    "the clip is a freeze frame, one picture of its video: freeze the new video instead",
                ));
            }
            ClipContent::Text(_) | ClipContent::Subtitle(_) => {
                return Err(EditError::NotAMediaClip { clip_id });
            }
        };
        if segment.media_asset_id == media_asset_id {
            return Err(EditError::SameMediaAlready {
                clip_id,
                media_asset_id,
            });
        }
        let description = &new_media.description;
        match track.kind {
            TrackKind::Video if !description.has_picture() => {
                return Err(does_not_fit(
                    "it has no picture, and the clip is on a video track",
                ));
            }
            TrackKind::Audio if !description.has_audio() => {
                return Err(does_not_fit(
                    "it has no sound, and the clip is on an audio track",
                ));
            }
            _ => {}
        }

        let shown_span = segment.source_span();
        let new_segment = if description.kind == MediaKind::Image {
            // A picture has no length and no motion: it is shown forwards, for
            // as long as before.
            let (span, speed) = if segment.has_constant_speed() {
                (shown_span, segment.speed)
            } else {
                (segment.timeline_duration(), PlaybackSpeed::NORMAL)
            };
            MediaSegment {
                speed,
                ..MediaSegment::new(media_asset_id, Timestamp::ZERO, Timestamp::ZERO + span)
            }
        } else {
            let media_end = description
                .duration
                .map_or(Timestamp::ZERO + shown_span, |duration| {
                    Timestamp::ZERO + duration
                });
            let too_short = || {
                does_not_fit(&format!(
                    "it lasts {}, and it was to be shown from {source_start}",
                    media_end.span_since(Timestamp::ZERO).unwrap_or_default()
                ))
            };
            // The clip keeps its speed or speed curve and its direction
            // (decision records 0115 and 0116).
            segment
                .moved_to_file(media_asset_id, source_start, media_end)
                .ok_or_else(too_short)?
        };

        let mut new_version = clip.clone();
        new_version.content = ClipContent::Media(new_segment);
        // The beats were found in the old media's sound, and the pictures lent
        // to a transition were the old media's.
        new_version.beat_markers = None;
        new_version.lent_to_transition = TimeSpan::ZERO;
        let keeps_effect = |effect: &Effect| {
            let followed_old_pictures = matches!(
                effect.kind,
                EffectKind::TrackedBlur(_) | EffectKind::Stabilization(_)
            );
            !followed_old_pictures
                && (description.has_picture() || !effect.kind.needs_picture())
                && (description.has_audio() || !effect.kind.is_sound_effect())
        };
        let (kept_effects, removed_effects): (Vec<Effect>, Vec<Effect>) =
            clip.effects.iter().cloned().partition(keeps_effect);
        new_version.effects = kept_effects;
        if !description.has_picture() {
            new_version.entry_transition = None;
            new_version.exit_transition = None;
            new_version.transform.is_flipped_horizontally = false;
            new_version.transform.is_flipped_vertically = false;
        }
        if !description.has_audio() {
            // A picture plays no sound: nothing to fade.
            new_version.sound_fades = SoundFades::NONE;
        }
        let shortened_from = (new_version.timeline_duration() < clip.timeline_duration())
            .then(|| clip.timeline_duration());
        Ok(Self {
            new_version,
            removed_effects,
            shortened_from,
        })
    }
}

/// Makes a clip show another media file, as [`MediaReplacement`] describes.
#[derive(Debug)]
pub struct ReplaceClipMedia {
    clip_id: ClipId,
    media_asset_id: MediaAssetId,
    source_start: Timestamp,
    change_record: ClipChangeRecord,
}

impl ReplaceClipMedia {
    /// Prepares showing `media_asset_id` from its beginning.
    pub fn new(clip_id: ClipId, media_asset_id: MediaAssetId) -> Self {
        Self {
            clip_id,
            media_asset_id,
            source_start: Timestamp::ZERO,
            change_record: ClipChangeRecord::default(),
        }
    }

    /// Shows the new media from `source_start` instead of its beginning.
    pub fn from_source_time(mut self, source_start: Timestamp) -> Self {
        self.source_start = source_start;
        self
    }
}

impl EditCommand for ReplaceClipMedia {
    fn label(&self) -> String {
        format!(
            "Replace the media of clip {} by media {}",
            self.clip_id, self.media_asset_id
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let replacement = MediaReplacement::plan(
            project,
            self.clip_id,
            self.media_asset_id,
            self.source_start,
        )?;
        self.change_record
            .replace_clip(project, self.clip_id, |_| Ok(replacement.new_version))?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

// ----- Freeze frame -----

/// Holds the picture a video clip shows at a moment for some time, as CapCut
/// does (decision record 0097): the clip is cut there and a freeze frame (a
/// [`FrozenFrame`](crate::clip::FrozenFrame) clip, made by
/// [`Clip::frozen_at`]) is inserted, then the rest of the clip.
///
/// The rest of the clip and **every later clip of its track move later** by
/// the freeze's duration; other tracks do not move, except subtitle tracks,
/// which get the same time inserted so their words stay on the voice (a cue
/// on screen at that moment stays longer). That is the reverse of
/// [`RemoveClipParts`](super::RemoveClipParts). One undo step.
///
/// At the clip's very start, nothing is cut: the freeze frame goes before
/// the clip and takes its entry transition. At its very end (the moment it
/// ends), the freeze frame holds its last picture after it and takes its exit
/// transition.
#[derive(Debug)]
pub struct FreezeFrame {
    clip_id: ClipId,
    at: Timestamp,
    duration: TimeSpan,
    previous_clips_of_track: Option<(TrackId, Vec<Clip>)>,
    previous_subtitle_cues: Vec<(TrackId, Vec<Clip>)>,
    id_allocator_record: IdAllocatorRecord,
}

impl FreezeFrame {
    /// Prepares holding the picture clip `clip_id` shows at `at` (on the
    /// timeline, from its start to its end included: at its end, its last
    /// picture) for `duration`.
    pub fn new(clip_id: ClipId, at: Timestamp, duration: TimeSpan) -> Self {
        Self {
            clip_id,
            at,
            duration,
            previous_clips_of_track: None,
            previous_subtitle_cues: Vec::new(),
            id_allocator_record: IdAllocatorRecord::default(),
        }
    }
}

impl EditCommand for FreezeFrame {
    fn label(&self) -> String {
        format!(
            "Freeze the picture of clip {} at {} for {}",
            self.clip_id, self.at, self.duration
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (track, clip) = project.require_clip(self.clip_id)?;
        let is_video = clip
            .media_asset_id()
            .and_then(|media_asset_id| project.media_asset(media_asset_id))
            .is_some_and(|asset| asset.description.kind == MediaKind::Video);
        if track.kind != TrackKind::Video || !is_video {
            return Err(EditError::NotAVideoClip {
                clip_id: self.clip_id,
            });
        }
        let track_id = track.id;
        let holds_last_picture = self.at == clip.timeline_end();
        // The last picture is the one shown just before the clip ends.
        let held_moment = if holds_last_picture {
            self.at
                .checked_sub(TimeSpan::from_ticks(1))
                .unwrap_or(self.at)
        } else {
            self.at
        };
        let mut id_allocator_after = project.id_allocator();
        let mut still = clip.frozen_at(held_moment, self.duration, &mut id_allocator_after)?;
        still.timeline_start = self.at;
        let mut created_objects = vec![CreatedObject::Clip(still.id)];
        let mut pieces = Vec::with_capacity(3);
        if self.at == clip.timeline_start {
            // Nothing to cut: the still goes first, entering as the clip did.
            let mut moved_clip = clip.clone();
            still.entry_transition = moved_clip.entry_transition.take();
            moved_clip.timeline_start = clip.timeline_start + self.duration;
            pieces.push(moved_clip);
        } else if holds_last_picture {
            // Nothing to cut: the still goes after, leaving as the clip did.
            let mut kept_clip = clip.clone();
            still.exit_transition = kept_clip.exit_transition.take();
            // The still follows the clip now.
            kept_clip.lent_to_transition = TimeSpan::ZERO;
            pieces.push(kept_clip);
        } else {
            let (first_part, mut second_part) = clip.split_at(self.at, &mut id_allocator_after)?;
            created_objects.push(CreatedObject::Clip(second_part.id));
            second_part.timeline_start = second_part.timeline_start + self.duration;
            pieces.push(first_part);
            pieces.push(second_part);
        }
        pieces.push(still);

        let mut new_clips_of_track: Vec<Clip> = track
            .clips()
            .iter()
            .filter(|other| other.id != self.clip_id)
            .map(|other| {
                let mut placed = other.clone();
                if other.timeline_start >= self.at {
                    placed.timeline_start = other.timeline_start + self.duration;
                }
                placed
            })
            .collect();
        new_clips_of_track.extend(pieces);
        let new_subtitle_cues = subtitle_cues_with_time_inserted(project, self.at, self.duration);

        self.id_allocator_record.remember(project);
        *project.id_allocator_mut() = id_allocator_after;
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

// ----- Remove and close the gaps -----

/// Removes clips and closes the gaps they leave ("ripple delete"), as one undo
/// step (decision record 0099).
///
/// On each track holding removed clips, every later clip moves earlier by the
/// length of the removed clips before it; gaps that were already there stay.
/// Other tracks do not move, except subtitle tracks: they lose the moments
/// of the removed videos, sounds and texts, so their words stay on the voice,
/// as with [`RemoveClipParts`](super::RemoveClipParts). A subtitle track with
/// removed cues of its own closes up around those instead.
#[derive(Debug)]
pub struct RemoveClipsAndCloseGaps {
    clip_ids: Vec<ClipId>,
    previous_clips_of_tracks: Option<Vec<(TrackId, Vec<Clip>)>>,
}

impl RemoveClipsAndCloseGaps {
    /// Prepares removing `clip_ids` (in any order; one named twice is removed
    /// once).
    pub fn new(clip_ids: Vec<ClipId>) -> Self {
        Self {
            clip_ids,
            previous_clips_of_tracks: None,
        }
    }
}

impl EditCommand for RemoveClipsAndCloseGaps {
    fn label(&self) -> String {
        let clip_names: Vec<String> = self.clip_ids.iter().map(ToString::to_string).collect();
        format!(
            "Remove clip(s) {} and close the gap(s)",
            clip_names.join(", ")
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        if self.clip_ids.is_empty() {
            return Err(EditError::NoClipGiven);
        }
        let removed_ids: HashSet<ClipId> = self.clip_ids.iter().copied().collect();
        // Removed clips by track, in timeline order.
        let mut removed_by_track: BTreeMap<TrackId, Vec<(Timestamp, Timestamp)>> = BTreeMap::new();
        let mut removed_time_for_subtitles = Vec::new();
        for clip_id in &removed_ids {
            let (track, clip) = project.require_clip(*clip_id)?;
            removed_by_track
                .entry(track.id)
                .or_default()
                .push((clip.timeline_start, clip.timeline_end()));
            if track.kind != TrackKind::Subtitle {
                removed_time_for_subtitles
                    .extend(TimeRange::new(clip.timeline_start, clip.timeline_end()));
            }
        }

        let mut new_clips_by_track = Vec::new();
        for (track_id, removed_ranges) in &removed_by_track {
            let track = project.require_track(*track_id)?;
            let new_clips = track
                .clips()
                .iter()
                .filter(|clip| !removed_ids.contains(&clip.id))
                .map(|clip| {
                    let removed_before = removed_ranges
                        .iter()
                        .filter(|(_, end)| *end <= clip.timeline_start)
                        .filter_map(|(start, end)| end.span_since(*start))
                        .fold(TimeSpan::ZERO, |total, span| total + span);
                    let mut placed = clip.clone();
                    placed.timeline_start = clip
                        .timeline_start
                        .checked_sub(removed_before)
                        .unwrap_or(Timestamp::ZERO);
                    placed
                })
                .collect();
            new_clips_by_track.push((*track_id, new_clips));
        }
        new_clips_by_track.extend(
            subtitle_cues_without_time(project, &removed_time_for_subtitles)
                .into_iter()
                .filter(|(track_id, _)| !removed_by_track.contains_key(track_id)),
        );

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
    use crate::animation::{AnimatedValue, Interpolation, Keyframe};
    use crate::beat_markers::{BeatMarker, BeatMarkers};
    use crate::clip::{AnimatableProperty, FrozenFrame, PlaybackDirection, PlaybackSpeed};
    use crate::commands::test_support::{apply_and_check_revert, apply_expecting_error};
    use crate::commands::{
        AddClip, AddEffect, AddSubtitleCues, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia,
        SetBeatMarkers, SetClipDirection, SetClipFlip, SetClipSpeed, SetClipSpeedRamp,
        SetClipTransition, SetKeyframe, SetSoundEffects, SetSoundFades, TrackPosition,
    };
    use crate::effect::{
        CameraPathSample, ColorAdjustment, PixelRegion, RegionSample, RegionSampleOrigin,
        Stabilization, TrackedBlur, TrackingConfidence,
    };
    use crate::media_asset::PictureSize;
    use crate::media_asset::test_samples::{logo_image, one_minute_music, ten_second_video};
    use crate::project::ProjectSettings;
    use crate::sound_effect::VoicePreset;
    use crate::speed_ramp::SpeedRampPreset;
    use crate::subtitle::TimedSubtitleCue;
    use crate::transition::{Transition, TransitionStyle};
    use crate::validation::ValidationError;

    fn seconds(value: u64) -> Timestamp {
        Timestamp::from_whole_seconds(value)
    }

    fn span_of_seconds(value: u64) -> TimeSpan {
        TimeSpan::from_whole_seconds(value)
    }

    /// A project with a 10-second video, a minute of music and a logo; on a
    /// video track, seconds 2–6 of the video at 0 s (blurred, steadied,
    /// graded, faded in and out, its opacity rising from 0 to 0.75 over 3 s),
    /// a title at 10–12 s; on a
    /// second video track, a title at 1–3 s; an audio track with the music at
    /// 0–20 s; a subtitle track with cues at 1–3 s and 5–7 s.
    struct Fixture {
        project: Project,
        video_track_id: TrackId,
        video_id: MediaAssetId,
        music_id: MediaAssetId,
        logo_id: MediaAssetId,
        video_clip_id: ClipId,
        title_id: ClipId,
        other_track_title_id: ClipId,
        music_clip_id: ClipId,
        subtitle_track_id: TrackId,
    }

    fn run(project: &Project, command: impl EditCommand) -> (Project, Vec<CreatedObject>) {
        apply_and_check_revert(project, command)
    }

    fn fixture() -> Fixture {
        let project = Project::new(ProjectSettings::landscape_1080p());
        let (project, created) = run(&project, ImportMedia::new(ten_second_video()));
        let video_id = created.first_media_asset_id().unwrap();
        let (project, created) = run(&project, ImportMedia::new(one_minute_music()));
        let music_id = created.first_media_asset_id().unwrap();
        let (project, created) = run(&project, ImportMedia::new(logo_image()));
        let logo_id = created.first_media_asset_id().unwrap();
        let add_track = |kind| AddTrack::new(kind, TrackPosition::Top);
        let (project, created) = run(&project, add_track(TrackKind::Video));
        let video_track_id = created.first_track_id().unwrap();
        let (project, created) = run(&project, add_track(TrackKind::Video));
        let other_track_id = created.first_track_id().unwrap();
        let (project, created) = run(&project, add_track(TrackKind::Audio));
        let audio_track_id = created.first_track_id().unwrap();
        let (project, created) = run(&project, add_track(TrackKind::Subtitle));
        let subtitle_track_id = created.first_track_id().unwrap();

        let (project, created) = run(
            &project,
            AddClip::media(video_track_id, video_id, seconds(2), seconds(6), seconds(0)),
        );
        let video_clip_id = created.first_clip_id().unwrap();
        let (project, _) = run(
            &project,
            AddEffect::new(video_clip_id, EffectKind::TrackedBlur(blur_from_2_to_6_s())),
        );
        let (project, _) = run(
            &project,
            AddEffect::new(video_clip_id, EffectKind::Stabilization(steadying())),
        );
        let (project, _) = run(
            &project,
            AddEffect::new(
                video_clip_id,
                EffectKind::ColorAdjustment(ColorAdjustment {
                    saturation_multiplier: 1.3,
                    ..ColorAdjustment::NEUTRAL
                }),
            ),
        );
        let fade = Some(Transition {
            style: TransitionStyle::Fade,
            duration: TimeSpan::from_milliseconds(500),
        });
        let (project, _) = run(
            &project,
            SetClipTransition::new(video_clip_id, ClipEdge::Start, fade),
        );
        let (project, _) = run(
            &project,
            SetClipTransition::new(video_clip_id, ClipEdge::End, fade),
        );
        let (project, _) = run(
            &project,
            SetKeyframe::new(
                video_clip_id,
                AnimatableProperty::Opacity,
                linear_keyframe(TimeSpan::ZERO, 0.0),
            ),
        );
        let (project, _) = run(
            &project,
            SetKeyframe::new(
                video_clip_id,
                AnimatableProperty::Opacity,
                linear_keyframe(span_of_seconds(3), 0.75),
            ),
        );
        let title = |track_id, start_second| {
            AddClip::text(track_id, "Title", span_of_seconds(2), seconds(start_second))
        };
        let (project, created) = run(&project, title(video_track_id, 10));
        let title_id = created.first_clip_id().unwrap();
        let (project, created) = run(&project, title(other_track_id, 1));
        let other_track_title_id = created.first_clip_id().unwrap();
        let (project, created) = run(
            &project,
            AddClip::media(
                audio_track_id,
                music_id,
                seconds(0),
                seconds(20),
                seconds(0),
            ),
        );
        let music_clip_id = created.first_clip_id().unwrap();
        let cue = |start_second, end_second, text: &str| TimedSubtitleCue {
            start: seconds(start_second),
            end: seconds(end_second),
            text: text.to_string(),
        };
        let (project, _) = run(
            &project,
            AddSubtitleCues::new(
                subtitle_track_id,
                vec![cue(1, 3, "First words"), cue(5, 7, "Later words")],
            ),
        );
        Fixture {
            project,
            video_track_id,
            video_id,
            music_id,
            logo_id,
            video_clip_id,
            title_id,
            other_track_title_id,
            music_clip_id,
            subtitle_track_id,
        }
    }

    fn linear_keyframe(time_offset: TimeSpan, value: f32) -> Keyframe {
        Keyframe {
            time_offset,
            value,
            interpolation_to_next: Interpolation::Linear,
        }
    }

    /// A blur following a face over seconds 2–6 of the video.
    fn blur_from_2_to_6_s() -> TrackedBlur {
        let sample = |second: u64, left_in_pixels: f32| RegionSample {
            source_time: seconds(second),
            region: PixelRegion {
                left_in_pixels,
                top_in_pixels: 100.0,
                width_in_pixels: 200.0,
                height_in_pixels: 240.0,
            },
            confidence: TrackingConfidence::Confident,
            origin: RegionSampleOrigin::Tracker,
        };
        TrackedBlur {
            region_samples: vec![sample(2, 400.0), sample(4, 500.0), sample(6, 600.0)].into(),
            ..TrackedBlur::with_default_style()
        }
    }

    /// A camera path over seconds 2–6 of the video.
    fn steadying() -> Stabilization {
        let sample = |second: u64, shift_x_in_pixels: f32| CameraPathSample {
            source_time: seconds(second),
            shift_x_in_pixels,
            shift_y_in_pixels: 0.0,
            rotation_in_degrees: 0.0,
            scale_factor: 1.0,
            motion_was_measured: true,
        };
        Stabilization {
            smoothing_in_seconds: Stabilization::DEFAULT_SMOOTHING_IN_SECONDS,
            zoom_factor: 1.05,
            analysed_picture_size: PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            },
            camera_path: vec![sample(2, 0.0), sample(4, 3.0), sample(6, 6.0)].into(),
        }
    }

    fn clip(project: &Project, clip_id: ClipId) -> &Clip {
        project.require_clip(clip_id).unwrap().1
    }

    fn clip_ranges(project: &Project, track_id: TrackId) -> Vec<(Timestamp, Timestamp)> {
        project
            .require_track(track_id)
            .unwrap()
            .clips()
            .iter()
            .map(|clip| (clip.timeline_start, clip.timeline_end()))
            .collect()
    }

    fn milliseconds(value: u64) -> Timestamp {
        Timestamp::from_milliseconds(value)
    }

    // ----- Duplicate -----

    #[test]
    fn a_copy_has_everything_with_new_identifiers_right_after_the_original() {
        let fixture = fixture();
        let (project, created) = run(&fixture.project, DuplicateClip::new(fixture.video_clip_id));

        let copy_id = created.first_clip_id().unwrap();
        let original = clip(&project, fixture.video_clip_id);
        let copy = clip(&project, copy_id);
        assert_ne!(copy_id, fixture.video_clip_id);
        assert_eq!(copy.timeline_start, original.timeline_end());
        assert_eq!(copy.content, original.content);
        assert_eq!(copy.opacity, original.opacity);
        assert_eq!(copy.transform, original.transform);
        assert_eq!(copy.entry_transition, original.entry_transition);
        assert_eq!(copy.exit_transition, original.exit_transition);
        let kinds = |clip: &Clip| -> Vec<EffectKind> {
            clip.effects
                .iter()
                .map(|effect| effect.kind.clone())
                .collect()
        };
        assert_eq!(kinds(copy), kinds(original));
        for (copied, first) in copy.effects.iter().zip(&original.effects) {
            assert_ne!(copied.id, first.id);
        }
    }

    #[test]
    fn a_copy_goes_to_the_first_free_place_after_the_original() {
        let fixture = fixture();
        // The title (2 s) at 10 s is followed by nothing: right after it.
        let (project, created) = run(&fixture.project, DuplicateClip::new(fixture.title_id));
        assert_eq!(
            clip(&project, created.first_clip_id().unwrap()).timeline_start,
            seconds(12)
        );
        // Another 4-second copy of the video would not fit at 8 s before the
        // title at 10 s: it goes after the title's copy, at 14 s.
        let (project, created) = run(&project, DuplicateClip::new(fixture.video_clip_id));
        let first_copy = created.first_clip_id().unwrap();
        assert_eq!(clip(&project, first_copy).timeline_start, seconds(4));
        let (project, created) = run(&project, DuplicateClip::new(fixture.video_clip_id));
        assert_eq!(
            clip(&project, created.first_clip_id().unwrap()).timeline_start,
            seconds(14)
        );
        assert_eq!(
            clip_ranges(&project, fixture.video_track_id),
            vec![
                (seconds(0), seconds(4)),
                (seconds(4), seconds(8)),
                (seconds(10), seconds(12)),
                (seconds(12), seconds(14)),
                (seconds(14), seconds(18)),
            ]
        );
    }

    #[test]
    fn subtitle_cues_and_text_can_be_duplicated() {
        let fixture = fixture();
        let cue_id = fixture
            .project
            .require_track(fixture.subtitle_track_id)
            .unwrap()
            .clips()[0]
            .id;
        let (project, created) = run(&fixture.project, DuplicateClip::new(cue_id));
        // 1–3 s is copied to 3–5 s, which ends right where the next cue starts.
        assert_eq!(
            clip(&project, created.first_clip_id().unwrap()).timeline_start,
            seconds(3)
        );
        assert!(matches!(
            apply_expecting_error(&project, DuplicateClip::new(ClipId::from_raw(999))),
            EditError::ClipNotFound { .. }
        ));
    }

    // ----- Replace the media -----

    #[test]
    fn a_replaced_media_keeps_the_settings_and_drops_the_analyses() {
        let fixture = fixture();
        let (project, created) = run(&fixture.project, ImportMedia::new(ten_second_video()));
        let other_video_id = created.first_media_asset_id().unwrap();

        let replacement =
            MediaReplacement::plan(&project, fixture.video_clip_id, other_video_id, seconds(0))
                .unwrap();
        let removed_kinds: Vec<&str> = replacement
            .removed_effects
            .iter()
            .map(|effect| effect.kind.display_name())
            .collect();
        assert_eq!(removed_kinds, ["tracked blur", "stabilisation"]);
        assert_eq!(replacement.shortened_from, None);

        let (project, _) = run(
            &project,
            ReplaceClipMedia::new(fixture.video_clip_id, other_video_id),
        );
        let before = clip(&fixture.project, fixture.video_clip_id);
        let after = clip(&project, fixture.video_clip_id);
        assert_eq!(
            after.content,
            ClipContent::Media(MediaSegment::new(other_video_id, seconds(0), seconds(4)))
        );
        assert_eq!(after.timeline_start, before.timeline_start);
        assert_eq!(after.opacity, before.opacity);
        assert_eq!(after.transform, before.transform);
        assert_eq!(after.entry_transition, before.entry_transition);
        assert_eq!(after.effects.len(), 1);
        assert_eq!(after.effects[0], before.effects[2]);
    }

    #[test]
    fn a_shorter_media_makes_the_clip_shorter_and_nothing_else_moves() {
        let fixture = fixture();
        // At twice the speed, the clip shows 4 s of its file in 2 s...
        let (project, _) = run(
            &fixture.project,
            SetClipSpeed::new(
                fixture.video_clip_id,
                PlaybackSpeed::from_fraction(2, 1).unwrap(),
            ),
        );
        // ...and from 9 s, the 10-second video has 1 s left: it lasts 0.5 s.
        let (project, created) = run(&project, ImportMedia::new(ten_second_video()));
        let other_video_id = created.first_media_asset_id().unwrap();
        let replacement =
            MediaReplacement::plan(&project, fixture.video_clip_id, other_video_id, seconds(9))
                .unwrap();
        assert_eq!(replacement.shortened_from, Some(span_of_seconds(2)));
        let (project, _) = run(
            &project,
            ReplaceClipMedia::new(fixture.video_clip_id, other_video_id)
                .from_source_time(seconds(9)),
        );
        assert_eq!(
            clip_ranges(&project, fixture.video_track_id),
            vec![(seconds(0), milliseconds(500)), (seconds(10), seconds(12))]
        );
    }

    #[test]
    fn a_picture_replaces_a_video_for_as_long() {
        let fixture = fixture();
        let (project, _) = run(
            &fixture.project,
            ReplaceClipMedia::new(fixture.video_clip_id, fixture.logo_id),
        );
        assert_eq!(
            clip_ranges(&project, fixture.video_track_id)[0],
            (seconds(0), seconds(4))
        );
    }

    /// The fixture's video clip played backwards along the *flash in* curve.
    fn reversed_along_a_curve(fixture: &Fixture) -> Project {
        let (project, _) = run(
            &fixture.project,
            SetClipDirection::new(fixture.video_clip_id, PlaybackDirection::Reversed),
        );
        let (project, _) = run(
            &project,
            SetClipSpeedRamp::new(
                fixture.video_clip_id,
                Some(SpeedRampPreset::FlashIn.shape()),
            ),
        );
        project
    }

    fn media_segment_of(project: &Project, clip_id: ClipId) -> &MediaSegment {
        match &clip(project, clip_id).content {
            ClipContent::Media(segment) => segment,
            other => panic!("expected a media clip, got {other:?}"),
        }
    }

    #[test]
    fn a_replaced_media_keeps_the_direction_and_the_speed_curve() {
        let fixture = fixture();
        let project = reversed_along_a_curve(&fixture);
        let before = media_segment_of(&project, fixture.video_clip_id).clone();
        let (project, created) = run(&project, ImportMedia::new(ten_second_video()));
        let other_video_id = created.first_media_asset_id().unwrap();
        let (project, _) = run(
            &project,
            ReplaceClipMedia::new(fixture.video_clip_id, other_video_id)
                .from_source_time(seconds(3)),
        );
        let after = media_segment_of(&project, fixture.video_clip_id);
        assert_eq!(after.media_asset_id, other_video_id);
        assert_eq!(
            (after.source_start, after.source_end),
            (seconds(3), seconds(7))
        );
        assert_eq!(after.direction, PlaybackDirection::Reversed);
        assert_eq!(after.speed_ramp, before.speed_ramp);
        assert_eq!(after.timeline_duration(), before.timeline_duration());
    }

    #[test]
    fn a_shorter_media_stops_a_reversed_curve_where_the_file_runs_out() {
        let fixture = fixture();
        let project = reversed_along_a_curve(&fixture);
        let before = clip(&project, fixture.video_clip_id).clone();
        let (project, created) = run(&project, ImportMedia::new(ten_second_video()));
        let other_video_id = created.first_media_asset_id().unwrap();
        // From 9 s, the 10-second video has 1 s of the 4 s the clip shows.
        let (project, _) = run(
            &project,
            ReplaceClipMedia::new(fixture.video_clip_id, other_video_id)
                .from_source_time(seconds(9)),
        );
        let after = clip(&project, fixture.video_clip_id);
        let segment = media_segment_of(&project, fixture.video_clip_id);
        assert_eq!(segment.direction, PlaybackDirection::Reversed);
        assert!(segment.speed_ramp.is_some());
        assert_eq!(segment.source_end, seconds(10));
        assert!(segment.source_start >= seconds(9));
        // Played backwards, it starts on the file's end, with the curve's
        // beginning: the same speed there as before.
        assert_eq!(
            after.source_time_at(after.timeline_start),
            Some(Timestamp::from_ticks(seconds(10).ticks() - 1))
        );
        let before_segment = match &before.content {
            ClipContent::Media(segment) => segment,
            _ => unreachable!(),
        };
        assert_eq!(
            segment.speed_at(TimeSpan::ZERO),
            before_segment.speed_at(TimeSpan::ZERO)
        );
        assert_eq!(after.timeline_start, before.timeline_start);
        assert!(after.timeline_duration() < before.timeline_duration());
    }

    #[test]
    fn a_picture_replacing_a_curve_plays_forwards_for_as_long() {
        let fixture = fixture();
        let project = reversed_along_a_curve(&fixture);
        let before = clip(&project, fixture.video_clip_id).timeline_duration();
        let (project, _) = run(
            &project,
            ReplaceClipMedia::new(fixture.video_clip_id, fixture.logo_id),
        );
        let segment = media_segment_of(&project, fixture.video_clip_id);
        assert_eq!(segment.direction, PlaybackDirection::Forward);
        assert_eq!(segment.speed_ramp, None);
        assert_eq!(
            clip(&project, fixture.video_clip_id).timeline_duration(),
            before
        );
    }

    /// The video clip with a one-second fade at each end.
    fn with_sound_fades(fixture: &Fixture) -> Project {
        let fades = SoundFades {
            fade_in: span_of_seconds(1),
            fade_out: span_of_seconds(1),
        };
        run(
            &fixture.project,
            SetSoundFades::new(fixture.video_clip_id, fades),
        )
        .0
    }

    #[test]
    fn a_picture_replacing_a_faded_video_drops_the_sound_fades() {
        let fixture = fixture();
        let (project, _) = run(
            &with_sound_fades(&fixture),
            ReplaceClipMedia::new(fixture.video_clip_id, fixture.logo_id),
        );
        assert!(clip(&project, fixture.video_clip_id).sound_fades.is_none());
    }

    #[test]
    fn a_freeze_frame_has_no_sound_fades_and_the_pieces_keep_theirs() {
        let fixture = fixture();
        let (project, created) = run(
            &with_sound_fades(&fixture),
            FreezeFrame::new(fixture.video_clip_id, seconds(2), span_of_seconds(1)),
        );
        let [
            CreatedObject::Clip(still_id),
            CreatedObject::Clip(second_part_id),
        ] = created.as_slice()
        else {
            panic!("expected the still and the second part, got {created:?}");
        };
        assert!(clip(&project, *still_id).sound_fades.is_none());
        let first_part = clip(&project, fixture.video_clip_id).sound_fades;
        let second_part = clip(&project, *second_part_id).sound_fades;
        assert_eq!(
            (first_part.fade_in, first_part.fade_out),
            (span_of_seconds(1), TimeSpan::ZERO)
        );
        assert_eq!(
            (second_part.fade_in, second_part.fade_out),
            (TimeSpan::ZERO, span_of_seconds(1))
        );
    }

    /// The video and music clips with a telephone voice and beats every second
    /// (phase 8p).
    fn with_sound_effects_and_beats(fixture: &Fixture) -> Project {
        let mut project = fixture.project.clone();
        for clip_id in [fixture.video_clip_id, fixture.music_clip_id] {
            project = run(
                &project,
                SetSoundEffects::new(clip_id, VoicePreset::Telephone.sound_effects()),
            )
            .0;
            let beats = BeatMarkers {
                analysed_source_start: Timestamp::ZERO,
                analysed_source_end: seconds(4),
                tempo_in_beats_per_minute: Some(60.0),
                beats: (1..4)
                    .map(|second| BeatMarker {
                        source_time: seconds(second),
                        strength_fraction: 1.0,
                    })
                    .collect(),
            };
            project = run(&project, SetBeatMarkers::new(clip_id, Some(beats))).0;
        }
        project
    }

    fn sound_effect_count(project: &Project, clip_id: ClipId) -> usize {
        clip(project, clip_id)
            .effects
            .iter()
            .filter(|effect| effect.kind.is_sound_effect())
            .count()
    }

    #[test]
    fn a_freeze_frame_has_no_sound_effects_nor_beats_and_the_pieces_keep_theirs() {
        let fixture = fixture();
        let project = with_sound_effects_and_beats(&fixture);
        let effect_count = sound_effect_count(&project, fixture.video_clip_id);
        assert!(effect_count > 0);
        let (project, created) = run(
            &project,
            FreezeFrame::new(fixture.video_clip_id, seconds(2), span_of_seconds(1)),
        );
        let [
            CreatedObject::Clip(still_id),
            CreatedObject::Clip(second_part_id),
        ] = created.as_slice()
        else {
            panic!("expected the still and the second part, got {created:?}");
        };
        assert_eq!(sound_effect_count(&project, *still_id), 0);
        assert_eq!(clip(&project, *still_id).beat_markers, None);
        for piece_id in [fixture.video_clip_id, *second_part_id] {
            assert_eq!(sound_effect_count(&project, piece_id), effect_count);
            assert!(clip(&project, piece_id).beat_markers.is_some());
        }
    }

    #[test]
    fn a_replaced_media_drops_the_beats_and_without_sound_the_sound_effects() {
        let fixture = fixture();
        let project = with_sound_effects_and_beats(&fixture);
        let effect_count = sound_effect_count(&project, fixture.video_clip_id);

        // A picture has no sound: no sound effects, no beats.
        let (with_picture, _) = run(
            &project,
            ReplaceClipMedia::new(fixture.video_clip_id, fixture.logo_id),
        );
        assert_eq!(sound_effect_count(&with_picture, fixture.video_clip_id), 0);
        assert_eq!(
            clip(&with_picture, fixture.video_clip_id).beat_markers,
            None
        );

        // A video has sound: the voice stays, the old music's beats go.
        let (with_video, _) = run(
            &project,
            ReplaceClipMedia::new(fixture.music_clip_id, fixture.video_id),
        );
        assert_eq!(
            sound_effect_count(&with_video, fixture.music_clip_id),
            effect_count
        );
        assert_eq!(clip(&with_video, fixture.music_clip_id).beat_markers, None);
    }

    #[test]
    fn a_replacement_that_cannot_fit_is_refused() {
        let fixture = fixture();
        let refused = |clip_id, media_asset_id| {
            apply_expecting_error(
                &fixture.project,
                ReplaceClipMedia::new(clip_id, media_asset_id),
            )
        };
        assert!(matches!(
            refused(fixture.video_clip_id, fixture.music_id),
            EditError::ReplacementDoesNotFit { .. }
        ));
        assert!(matches!(
            refused(fixture.music_clip_id, fixture.logo_id),
            EditError::ReplacementDoesNotFit { .. }
        ));
        assert!(matches!(
            refused(fixture.video_clip_id, fixture.video_id),
            EditError::SameMediaAlready { .. }
        ));
        assert!(matches!(
            refused(fixture.title_id, fixture.video_id),
            EditError::NotAMediaClip { .. }
        ));
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                ReplaceClipMedia::new(fixture.music_clip_id, fixture.video_id)
                    .from_source_time(seconds(10)),
            ),
            EditError::ReplacementDoesNotFit { .. }
        ));
    }

    #[test]
    fn a_sound_replaced_by_a_video_on_an_audio_track_plays_its_sound() {
        let fixture = fixture();
        let (project, _) = run(
            &fixture.project,
            ReplaceClipMedia::new(fixture.music_clip_id, fixture.video_id),
        );
        // The video lasts 10 s: the 20-second music clip gets shorter.
        let (_, music_clip) = project.require_clip(fixture.music_clip_id).unwrap();
        assert_eq!(music_clip.timeline_duration(), span_of_seconds(10));
    }

    // ----- Freeze frame -----

    #[test]
    fn a_freeze_frame_holds_the_picture_and_pushes_the_rest_of_the_track() {
        let fixture = fixture();
        let (project, created) = run(
            &fixture.project,
            FreezeFrame::new(fixture.video_clip_id, seconds(2), span_of_seconds(3)),
        );
        let [
            CreatedObject::Clip(still_id),
            CreatedObject::Clip(second_part_id),
        ] = created.as_slice()
        else {
            panic!("expected the still and the second part, got {created:?}");
        };
        // 0–2 s, the still at 2–5 s, the rest of the clip at 5–7 s, the title
        // pushed to 13–15 s.
        assert_eq!(
            clip_ranges(&project, fixture.video_track_id),
            vec![
                (seconds(0), seconds(2)),
                (seconds(2), seconds(5)),
                (seconds(5), seconds(7)),
                (seconds(13), seconds(15)),
            ]
        );
        let still = clip(&project, *still_id);
        assert_eq!(
            still.content,
            ClipContent::FrozenFrame(FrozenFrame {
                media_asset_id: fixture.video_id,
                source_time: seconds(4),
                duration: span_of_seconds(3),
            })
        );
        // The opacity rising from 0 to 0.75 over 3 s is held at its value at 2 s.
        assert_eq!(still.opacity, AnimatedValue::constant(0.5));
        assert_eq!(
            (still.entry_transition, still.exit_transition),
            (None, None)
        );
        assert_eq!(still.effects.len(), 3);
        // The blur keeps only the samples the moment held reads: it hides
        // the same area there.
        let blur_samples: Vec<_> = still
            .effects
            .iter()
            .filter_map(|effect| match &effect.kind {
                EffectKind::TrackedBlur(blur) => Some(&blur.region_samples),
                _ => None,
            })
            .flat_map(|samples| samples.iter())
            .map(|sample| sample.source_time)
            .collect();
        assert_eq!(blur_samples, vec![seconds(4), seconds(6)]);
        // The second part keeps the exit fade, and its source continues.
        let second_part = clip(&project, *second_part_id);
        assert!(second_part.exit_transition.is_some());
        assert_eq!(second_part.source_time_at(seconds(5)), Some(seconds(4)));
        // Other tracks do not move, but subtitles do: the cue on screen at 2 s
        // stays 3 s longer, the later one moves 3 s later.
        assert_eq!(
            clip(&project, fixture.other_track_title_id).timeline_start,
            seconds(1)
        );
        assert_eq!(
            clip_ranges(&project, fixture.subtitle_track_id),
            vec![(seconds(1), seconds(6)), (seconds(8), seconds(10))]
        );
    }

    #[test]
    fn a_freeze_frame_at_the_start_takes_the_entry_transition() {
        let fixture = fixture();
        let (project, created) = run(
            &fixture.project,
            FreezeFrame::new(fixture.video_clip_id, seconds(0), span_of_seconds(2)),
        );
        assert_eq!(created.len(), 1);
        let still = clip(&project, created.first_clip_id().unwrap());
        let moved = clip(&project, fixture.video_clip_id);
        assert!(still.entry_transition.is_some());
        assert_eq!(moved.entry_transition, None);
        assert_eq!(moved.timeline_start, seconds(2));
        assert_eq!(still.source_time_at(seconds(1)), Some(seconds(2)));
    }

    #[test]
    fn a_freeze_frame_at_the_end_holds_the_last_picture_after_the_clip() {
        let fixture = fixture();
        let (project, created) = run(
            &fixture.project,
            FreezeFrame::new(fixture.video_clip_id, seconds(4), span_of_seconds(2)),
        );
        assert_eq!(created.len(), 1);
        let still = clip(&project, created.first_clip_id().unwrap());
        let kept = clip(&project, fixture.video_clip_id);
        // The clip stays at 0–4 s with its entry; the still runs 4–6 s and
        // fades out as the clip did; the title moves 2 s later.
        assert_eq!(
            clip_ranges(&project, fixture.video_track_id),
            vec![
                (seconds(0), seconds(4)),
                (seconds(4), seconds(6)),
                (seconds(12), seconds(14)),
            ]
        );
        assert!(kept.entry_transition.is_some());
        assert_eq!(kept.exit_transition, None);
        assert_eq!(still.entry_transition, None);
        assert!(still.exit_transition.is_some());
        // The last picture shown, just before the clip's source end at 6 s.
        let ClipContent::FrozenFrame(frozen_frame) = &still.content else {
            panic!("a freeze frame was expected, got {:?}", still.content);
        };
        assert_eq!(
            frozen_frame.source_time,
            seconds(6).checked_sub(TimeSpan::from_ticks(1)).unwrap()
        );
        // The opacity reached 0.75 at 3 s and stays there.
        assert_eq!(still.opacity, AnimatedValue::constant(0.75));
    }

    #[test]
    fn only_a_video_can_be_frozen() {
        let fixture = fixture();
        let refused = |clip_id, at| {
            apply_expecting_error(
                &fixture.project,
                FreezeFrame::new(clip_id, at, span_of_seconds(2)),
            )
        };
        assert!(matches!(
            refused(fixture.title_id, seconds(11)),
            EditError::NotAVideoClip { .. }
        ));
        assert!(matches!(
            refused(fixture.music_clip_id, seconds(1)),
            EditError::NotAVideoClip { .. }
        ));
        assert!(matches!(
            refused(fixture.video_clip_id, seconds(5)),
            EditError::TimeOutsideClip { .. }
        ));
        let (project, created) = run(
            &fixture.project,
            FreezeFrame::new(fixture.video_clip_id, seconds(1), span_of_seconds(1)),
        );
        let still_id = created.first_clip_id().unwrap();
        assert!(matches!(
            apply_expecting_error(
                &project,
                FreezeFrame::new(still_id, seconds(1), span_of_seconds(1))
            ),
            EditError::NotAVideoClip { .. }
        ));
        assert!(matches!(
            apply_expecting_error(
                &project,
                SetClipSpeed::new(still_id, PlaybackSpeed::from_fraction(2, 1).unwrap())
            ),
            EditError::FrozenFrameHasNoSpeed { .. }
        ));
    }

    #[test]
    fn a_freeze_frame_can_be_cut_trimmed_duplicated_and_flipped() {
        let fixture = fixture();
        let (project, created) = run(
            &fixture.project,
            FreezeFrame::new(fixture.video_clip_id, seconds(1), span_of_seconds(2)),
        );
        let still_id = created.first_clip_id().unwrap();
        let (project, created) = run(
            &project,
            crate::commands::SplitClip::new(still_id, seconds(2)),
        );
        let second_still = clip(&project, created.first_clip_id().unwrap());
        assert_eq!(second_still.source_time_at(seconds(2)), Some(seconds(3)));
        let (project, _) = run(
            &project,
            crate::commands::TrimClip::new(still_id, ClipEdge::Start, milliseconds(1_500)),
        );
        assert_eq!(
            clip(&project, still_id).timeline_duration(),
            TimeSpan::from_milliseconds(500)
        );
        let (project, _) = run(&project, DuplicateClip::new(still_id));
        run(&project, SetClipFlip::new(still_id).horizontally(true));
    }

    #[test]
    fn a_freeze_frame_must_hold_a_moment_of_a_video() {
        let fixture = fixture();
        let frozen = |media_asset_id, source_second| {
            AddClip::new(
                fixture.video_track_id,
                ClipContent::FrozenFrame(FrozenFrame {
                    media_asset_id,
                    source_time: seconds(source_second),
                    duration: span_of_seconds(1),
                }),
                seconds(20),
            )
        };
        let mut session = crate::history::EditSession::new(fixture.project.clone()).unwrap();
        for (media_asset_id, source_second) in [(fixture.video_id, 10), (fixture.logo_id, 0)] {
            let error = session
                .execute(frozen(media_asset_id, source_second))
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    EditError::WouldMakeProjectInvalid(ValidationError::InvalidFrozenFrame { .. })
                ),
                "{error}"
            );
        }
        session.execute(frozen(fixture.video_id, 9)).unwrap();
    }

    // ----- Remove and close the gaps -----

    #[test]
    fn removed_clips_close_up_their_tracks_and_the_subtitles() {
        let fixture = fixture();
        let (project, created) = run(&fixture.project, DuplicateClip::new(fixture.video_clip_id));
        let copy_id = created.first_clip_id().unwrap();
        // Video track: 0–4 s and its copy at 4–8 s, then the title at 10–12 s.
        let (project, _) = run(
            &project,
            RemoveClipsAndCloseGaps::new(vec![fixture.video_clip_id, copy_id]),
        );
        // The title moves 8 s earlier; the 2 s gap before it stays.
        assert_eq!(
            clip_ranges(&project, fixture.video_track_id),
            vec![(seconds(2), seconds(4))]
        );
        // Other tracks stay, subtitles lose 0–8 s: the cue at 1–3 s goes, the
        // one at 5–7 s too.
        assert_eq!(
            clip(&project, fixture.other_track_title_id).timeline_start,
            seconds(1)
        );
        assert!(clip_ranges(&project, fixture.subtitle_track_id).is_empty());
    }

    #[test]
    fn removed_cues_close_up_their_own_track_only() {
        let fixture = fixture();
        let first_cue_id = fixture
            .project
            .require_track(fixture.subtitle_track_id)
            .unwrap()
            .clips()[0]
            .id;
        let (project, _) = run(
            &fixture.project,
            RemoveClipsAndCloseGaps::new(vec![first_cue_id, fixture.other_track_title_id]),
        );
        // The later cue moves 2 s earlier, by the removed cue only.
        assert_eq!(
            clip_ranges(&project, fixture.subtitle_track_id),
            vec![(seconds(3), seconds(5))]
        );
        assert!(
            apply_expecting_error(&fixture.project, RemoveClipsAndCloseGaps::new(Vec::new()))
                == EditError::NoClipGiven
        );
    }
}

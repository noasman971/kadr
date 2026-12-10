//! Commands for sound: the fades at a clip's edges, muting many tracks at once,
//! extracting a video's sound to an audio track, and scaling a clip's volume
//! (loudness normalisation).

use super::{
    ClipChangeRecord, CreatedObject, EditCommand, IdAllocatorRecord, object_vanished,
    revert_without_apply,
};
use crate::animation::AnimatedValue;
use crate::clip::{AnimatableProperty, Clip};
use crate::error::EditError;
use crate::ids::{ClipId, TrackId};
use crate::project::Project;
use crate::sound_fades::SoundFades;
use crate::timeline::{Track, TrackKind};
use crate::validation::reason_clip_has_no_sound;

/// Sets how a clip's sound rises at its start and falls at its end.
#[derive(Debug)]
pub struct SetSoundFades {
    clip_id: ClipId,
    fades: SoundFades,
    change_record: ClipChangeRecord,
}

impl SetSoundFades {
    /// Prepares the change: both fades are replaced (zero removes one).
    pub fn new(clip_id: ClipId, fades: SoundFades) -> Self {
        Self {
            clip_id,
            fades,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetSoundFades {
    fn label(&self) -> String {
        format!(
            "Fade the sound of clip {} in over {} and out over {}",
            self.clip_id, self.fades.fade_in, self.fades.fade_out
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (_, clip) = project.require_clip(self.clip_id)?;
        if !self.fades.is_none()
            && let Some(reason) = reason_clip_has_no_sound(project, clip)
        {
            return Err(EditError::ClipHasNoSound {
                clip_id: self.clip_id,
                reason,
            });
        }
        let fades = self.fades;
        self.change_record
            .replace_clip(project, self.clip_id, |current| {
                let mut new_version = current.clone();
                new_version.sound_fades = fades;
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Mutes or unmutes several tracks as one change (the editor's "mute all").
#[derive(Debug)]
pub struct SetTracksMuted {
    track_ids: Vec<TrackId>,
    is_muted: bool,
    previous_values: Option<Vec<(TrackId, bool)>>,
}

impl SetTracksMuted {
    /// Prepares the change. [`Project::track_ids_with_sound`] gives the tracks
    /// to mute for "mute all".
    pub fn new(track_ids: Vec<TrackId>, is_muted: bool) -> Self {
        Self {
            track_ids,
            is_muted,
            previous_values: None,
        }
    }
}

impl EditCommand for SetTracksMuted {
    fn label(&self) -> String {
        let action = if self.is_muted { "Mute" } else { "Unmute" };
        format!("{action} {} track(s)", self.track_ids.len())
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let previous_values = self
            .track_ids
            .iter()
            .map(|&track_id| Ok((track_id, project.require_track(track_id)?.is_muted)))
            .collect::<Result<Vec<_>, EditError>>()?;
        for &track_id in &self.track_ids {
            set_track_muted(project, track_id, self.is_muted)?;
        }
        self.previous_values = Some(previous_values);
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let previous_values = self
            .previous_values
            .take()
            .ok_or_else(|| revert_without_apply(&self.label()))?;
        for (track_id, was_muted) in previous_values.into_iter().rev() {
            set_track_muted(project, track_id, was_muted)?;
        }
        Ok(())
    }
}

fn set_track_muted(
    project: &mut Project,
    track_id: TrackId,
    is_muted: bool,
) -> Result<(), EditError> {
    project
        .timeline_mut()
        .track_mut(track_id)
        .ok_or_else(|| object_vanished(format!("track {track_id}")))?
        .is_muted = is_muted;
    Ok(())
}

/// Puts the sound of a video clip on an audio track, as a clip of its own, and
/// silences the video: the sound can then be moved, cut and adjusted apart from
/// the picture.
///
/// The new clip shows the same file, the same range of it and at the same speed,
/// starting at the same moment, so it stays in sync until one of them moves. It
/// takes the video's volume (keyframes included) and its sound fades; the video
/// keeps its picture with its volume at 0 and no fade. It goes on the lowest
/// audio track free at that time, or on a new audio track.
#[derive(Debug)]
pub struct ExtractClipSound {
    clip_id: ClipId,
    id_allocator_record: IdAllocatorRecord,
    created_track_id: Option<TrackId>,
    created_clip_id: Option<ClipId>,
    video_change_record: ClipChangeRecord,
}

impl ExtractClipSound {
    /// Prepares the extraction of `clip_id`'s sound.
    pub fn new(clip_id: ClipId) -> Self {
        Self {
            clip_id,
            id_allocator_record: IdAllocatorRecord::default(),
            created_track_id: None,
            created_clip_id: None,
            video_change_record: ClipChangeRecord::default(),
        }
    }

    /// Why the sound of `clip` on `track` cannot be extracted, if it cannot.
    fn find_refusal(project: &Project, track: &Track, clip: &Clip) -> Option<String> {
        if track.kind == TrackKind::Audio {
            return Some("it is already on an audio track".to_string());
        }
        if let Some(reason) = reason_clip_has_no_sound(project, clip) {
            return Some(reason);
        }
        let has_picture = clip
            .media_asset_id()
            .and_then(|media_asset_id| project.media_asset(media_asset_id))
            .is_some_and(|asset| asset.description.has_picture());
        if !has_picture {
            return Some("it has no picture to keep apart from its sound".to_string());
        }
        let is_silenced = clip
            .volume_multiplier
            .all_values()
            .all(|value| value == 0.0);
        is_silenced.then(|| {
            "its volume is 0 everywhere (was its sound extracted already?): raise it first"
                .to_string()
        })
    }

    /// The lowest audio track with nothing where the clip plays, if any.
    fn free_audio_track(project: &Project, clip: &Clip) -> Option<TrackId> {
        let (start, end) = (clip.timeline_start, clip.timeline_end());
        project
            .timeline()
            .tracks()
            .iter()
            .filter(|track| track.kind == TrackKind::Audio)
            .find(|track| {
                track
                    .clips()
                    .iter()
                    .all(|other| other.timeline_end() <= start || end <= other.timeline_start)
            })
            .map(|track| track.id)
    }
}

impl EditCommand for ExtractClipSound {
    fn label(&self) -> String {
        format!("Extract the sound of clip {}", self.clip_id)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (track, video_clip) = project.require_clip(self.clip_id)?;
        if let Some(reason) = Self::find_refusal(project, track, video_clip) {
            return Err(EditError::SoundCannotBeExtracted {
                clip_id: self.clip_id,
                reason,
            });
        }
        let video_clip = video_clip.clone();
        let free_track_id = Self::free_audio_track(project, &video_clip);
        let audio_track_count = project
            .timeline()
            .tracks()
            .iter()
            .filter(|track| track.kind == TrackKind::Audio)
            .count();

        self.id_allocator_record.remember(project);
        let mut created_objects = Vec::new();
        let track_id = match free_track_id {
            Some(track_id) => track_id,
            None => {
                let track_id = TrackId::from_raw(project.id_allocator_mut().allocate_raw_id());
                let name = format!("Audio {}", audio_track_count + 1);
                project
                    .timeline_mut()
                    .insert_track(usize::MAX, Track::new(track_id, TrackKind::Audio, name));
                self.created_track_id = Some(track_id);
                created_objects.push(CreatedObject::Track(track_id));
                track_id
            }
        };
        let clip_id = ClipId::from_raw(project.id_allocator_mut().allocate_raw_id());
        let mut sound_clip = Clip::new(
            clip_id,
            video_clip.content.clone(),
            video_clip.timeline_start,
        );
        sound_clip.volume_multiplier = video_clip.volume_multiplier.clone();
        sound_clip.sound_fades = video_clip.sound_fades;
        project
            .timeline_mut()
            .track_mut(track_id)
            .ok_or_else(|| object_vanished(format!("track {track_id}")))?
            .insert_clip(sound_clip);
        self.created_clip_id = Some(clip_id);
        created_objects.push(CreatedObject::Clip(clip_id));

        self.video_change_record
            .replace_clip(project, self.clip_id, |current| {
                let mut silenced = current.clone();
                silenced.volume_multiplier = AnimatedValue::constant(0.0);
                silenced.sound_fades = SoundFades::NONE;
                Ok(silenced)
            })?;
        Ok(created_objects)
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.video_change_record
            .restore_previous_version(project, &label)?;
        let clip_id = self
            .created_clip_id
            .take()
            .ok_or_else(|| revert_without_apply(&label))?;
        project
            .timeline_mut()
            .track_holding_clip_mut(clip_id)
            .and_then(|track| track.remove_clip(clip_id))
            .ok_or_else(|| object_vanished(format!("clip {clip_id}")))?;
        if let Some(track_id) = self.created_track_id.take() {
            project
                .timeline_mut()
                .remove_track(track_id)
                .ok_or_else(|| object_vanished(format!("track {track_id}")))?;
        }
        self.id_allocator_record.restore(project, &label)
    }
}

/// Multiplies a clip's volume by a factor: its constant value and every
/// keyframe, so an animated volume keeps its shape. Values stay within the
/// volume's range (0 to 4): a factor that would go past 4 stops there.
#[derive(Debug)]
pub struct ScaleClipVolume {
    clip_id: ClipId,
    factor: f32,
    change_record: ClipChangeRecord,
}

impl ScaleClipVolume {
    /// Prepares the change. A factor of 2 is about +6 dB, 0.5 about −6 dB.
    pub fn new(clip_id: ClipId, factor: f32) -> Self {
        Self {
            clip_id,
            factor,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for ScaleClipVolume {
    fn label(&self) -> String {
        format!(
            "Multiply the volume of clip {} by {}",
            self.clip_id, self.factor
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (_, clip) = project.require_clip(self.clip_id)?;
        if let Some(reason) = reason_clip_has_no_sound(project, clip) {
            return Err(EditError::ClipHasNoSound {
                clip_id: self.clip_id,
                reason,
            });
        }
        let factor = self.factor;
        let (lowest, highest) = AnimatableProperty::Volume.allowed_range();
        self.change_record
            .replace_clip(project, self.clip_id, |current| {
                let mut new_version = current.clone();
                new_version.volume_multiplier = current
                    .volume_multiplier
                    .with_values_scaled(factor, lowest, highest);
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{Interpolation, Keyframe};
    use crate::commands::test_support::{apply_and_check_revert, apply_expecting_error};
    use crate::commands::{
        AddClip, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, SetKeyframe, SplitClip,
        TrackPosition, TrimClip,
    };
    use crate::history::EditSession;
    use crate::ids::MediaAssetId;
    use crate::media_asset::test_samples::{one_minute_music, ten_second_video};
    use crate::project::ProjectSettings;
    use crate::time::{TimeSpan, Timestamp};

    struct Fixture {
        session: EditSession,
        video_track_id: TrackId,
        video_clip_id: ClipId,
        title_clip_id: ClipId,
        music_media_id: MediaAssetId,
    }

    /// A video track holding a 4 s video clip at 2 s and a title after it.
    fn fixture() -> Fixture {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let video_media_id = session
            .execute(ImportMedia::new(ten_second_video()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let music_media_id = session
            .execute(ImportMedia::new(one_minute_music()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let video_track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let video_clip_id = session
            .execute(AddClip::media(
                video_track_id,
                video_media_id,
                Timestamp::from_whole_seconds(1),
                Timestamp::from_whole_seconds(5),
                Timestamp::from_whole_seconds(2),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        let title_clip_id = session
            .execute(AddClip::text(
                video_track_id,
                "Hello",
                TimeSpan::from_whole_seconds(2),
                Timestamp::from_whole_seconds(6),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        Fixture {
            session,
            video_track_id,
            video_clip_id,
            title_clip_id,
            music_media_id,
        }
    }

    fn fades(fade_in_milliseconds: u64, fade_out_milliseconds: u64) -> SoundFades {
        SoundFades {
            fade_in: TimeSpan::from_milliseconds(fade_in_milliseconds),
            fade_out: TimeSpan::from_milliseconds(fade_out_milliseconds),
        }
    }

    fn clip(project: &Project, clip_id: ClipId) -> &Clip {
        project.require_clip(clip_id).unwrap().1
    }

    #[test]
    fn fades_are_set_and_removed_reversibly() {
        let fixture = fixture();
        let (project, _) = apply_and_check_revert(
            fixture.session.project(),
            SetSoundFades::new(fixture.video_clip_id, fades(500, 1_500)),
        );
        assert_eq!(
            clip(&project, fixture.video_clip_id).sound_fades,
            fades(500, 1_500)
        );
        let (project, _) = apply_and_check_revert(
            &project,
            SetSoundFades::new(fixture.video_clip_id, SoundFades::NONE),
        );
        assert!(clip(&project, fixture.video_clip_id).sound_fades.is_none());
    }

    #[test]
    fn clips_without_sound_take_no_fade() {
        let fixture = fixture();
        let error = apply_expecting_error(
            fixture.session.project(),
            SetSoundFades::new(fixture.title_clip_id, fades(500, 0)),
        );
        assert!(matches!(error, EditError::ClipHasNoSound { .. }), "{error}");
        // Removing fades that are not there is allowed on any clip.
        apply_and_check_revert(
            fixture.session.project(),
            SetSoundFades::new(fixture.title_clip_id, SoundFades::NONE),
        );
    }

    #[test]
    fn fades_longer_than_a_minute_are_refused() {
        let mut fixture = fixture();
        let error = fixture
            .session
            .execute(SetSoundFades::new(
                fixture.video_clip_id,
                SoundFades {
                    fade_in: TimeSpan::from_whole_seconds(61),
                    fade_out: TimeSpan::ZERO,
                },
            ))
            .unwrap_err();
        assert!(
            error.to_string().contains("longer than the maximum"),
            "{error}"
        );
    }

    #[test]
    fn fades_stay_at_the_edges_through_splits_and_trims() {
        let mut fixture = fixture();
        let clip_id = fixture.video_clip_id;
        fixture
            .session
            .execute(SetSoundFades::new(clip_id, fades(500, 1_000)))
            .unwrap();
        let second_part_id = fixture
            .session
            .execute(SplitClip::new(clip_id, Timestamp::from_whole_seconds(4)))
            .unwrap()
            .first_clip_id()
            .unwrap();
        let project = fixture.session.project();
        assert_eq!(clip(project, clip_id).sound_fades, fades(500, 0));
        assert_eq!(clip(project, second_part_id).sound_fades, fades(0, 1_000));

        fixture
            .session
            .execute(TrimClip::new(
                second_part_id,
                ClipEdge::End,
                Timestamp::from_milliseconds(5_500),
            ))
            .unwrap();
        let trimmed = clip(fixture.session.project(), second_part_id);
        assert_eq!(trimmed.sound_fades, fades(0, 1_000));
        // The fade-out now ends at the trimmed end.
        let duration = trimmed.timeline_duration();
        assert_eq!(trimmed.sound_fades.gain_at(duration, duration), 0.0);
    }

    #[test]
    fn muting_many_tracks_is_one_reversible_change() {
        let mut fixture = fixture();
        let audio_track_id = fixture
            .session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let project = fixture.session.project();
        let track_ids = project.track_ids_with_sound();
        assert_eq!(track_ids, vec![fixture.video_track_id, audio_track_id]);
        let (muted, _) =
            apply_and_check_revert(project, SetTracksMuted::new(track_ids.clone(), true));
        assert!(muted.timeline().tracks().iter().all(|track| track.is_muted));
        let (unmuted, _) = apply_and_check_revert(&muted, SetTracksMuted::new(track_ids, false));
        assert!(
            unmuted
                .timeline()
                .tracks()
                .iter()
                .all(|track| !track.is_muted)
        );

        let error = apply_expecting_error(
            &unmuted,
            SetTracksMuted::new(vec![audio_track_id, TrackId::from_raw(999)], true),
        );
        assert!(matches!(error, EditError::TrackNotFound { .. }));
    }

    #[test]
    fn video_tracks_of_titles_only_have_no_sound() {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        session
            .execute(AddClip::text(
                track_id,
                "Title",
                TimeSpan::from_whole_seconds(1),
                Timestamp::ZERO,
            ))
            .unwrap();
        assert!(session.project().track_ids_with_sound().is_empty());
    }

    #[test]
    fn extracting_the_sound_creates_an_audio_track_and_silences_the_video() {
        let mut fixture = fixture();
        let video_clip_id = fixture.video_clip_id;
        // An animated volume and fades go with the sound.
        fixture
            .session
            .execute(SetKeyframe::new(
                video_clip_id,
                AnimatableProperty::Volume,
                Keyframe {
                    time_offset: TimeSpan::ZERO,
                    value: 0.5,
                    interpolation_to_next: Interpolation::Linear,
                },
            ))
            .unwrap();
        fixture
            .session
            .execute(SetSoundFades::new(video_clip_id, fades(300, 700)))
            .unwrap();
        let before = clip(fixture.session.project(), video_clip_id).clone();

        let (project, created) = apply_and_check_revert(
            fixture.session.project(),
            ExtractClipSound::new(video_clip_id),
        );
        let track_id = created.first_track_id().unwrap();
        let sound_clip_id = created.first_clip_id().unwrap();
        let track = project.require_track(track_id).unwrap();
        assert_eq!(track.kind, TrackKind::Audio);
        assert_eq!(track.name, "Audio 1");

        let sound_clip = clip(&project, sound_clip_id);
        assert_eq!(sound_clip.content, before.content);
        assert_eq!(sound_clip.timeline_start, before.timeline_start);
        assert_eq!(sound_clip.volume_multiplier, before.volume_multiplier);
        assert_eq!(sound_clip.sound_fades, fades(300, 700));
        assert!(sound_clip.effects.is_empty());

        let video = clip(&project, video_clip_id);
        assert_eq!(video.volume_multiplier, AnimatedValue::constant(0.0));
        assert!(video.sound_fades.is_none());
        assert_eq!(video.content, before.content);

        // Its sound is gone: extracting it again is refused, with the reason.
        let error = apply_expecting_error(&project, ExtractClipSound::new(video_clip_id));
        assert!(error.to_string().contains("volume is 0"), "{error}");
        let error = apply_expecting_error(&project, ExtractClipSound::new(sound_clip_id));
        assert!(
            error.to_string().contains("already on an audio track"),
            "{error}"
        );
    }

    #[test]
    fn extracted_sound_goes_on_the_first_audio_track_free_at_that_time() {
        let mut fixture = fixture();
        let busy_track_id = fixture
            .session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        // Music from 4 s to 7 s overlaps the video (2 s to 6 s).
        fixture
            .session
            .execute(AddClip::media(
                busy_track_id,
                fixture.music_media_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(3),
                Timestamp::from_whole_seconds(4),
            ))
            .unwrap();
        let free_track_id = fixture
            .session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let (project, created) = apply_and_check_revert(
            fixture.session.project(),
            ExtractClipSound::new(fixture.video_clip_id),
        );
        assert_eq!(created.first_track_id(), None);
        let (track, _) = project
            .require_clip(created.first_clip_id().unwrap())
            .unwrap();
        assert_eq!(track.id, free_track_id);
    }

    #[test]
    fn only_videos_with_sound_give_their_sound() {
        let fixture = fixture();
        let error = apply_expecting_error(
            fixture.session.project(),
            ExtractClipSound::new(fixture.title_clip_id),
        );
        assert!(matches!(error, EditError::SoundCannotBeExtracted { .. }));
        assert!(error.to_string().contains("it is a text"), "{error}");
    }

    #[test]
    fn scaling_the_volume_keeps_its_shape_and_its_range() {
        let mut fixture = fixture();
        let clip_id = fixture.video_clip_id;
        for (offset_seconds, value) in [(0, 0.5), (2, 1.0)] {
            fixture
                .session
                .execute(SetKeyframe::new(
                    clip_id,
                    AnimatableProperty::Volume,
                    Keyframe {
                        time_offset: TimeSpan::from_whole_seconds(offset_seconds),
                        value,
                        interpolation_to_next: Interpolation::Linear,
                    },
                ))
                .unwrap();
        }
        let (project, _) = apply_and_check_revert(
            fixture.session.project(),
            ScaleClipVolume::new(clip_id, 3.0),
        );
        let values: Vec<f32> = clip(&project, clip_id)
            .volume_multiplier
            .keyframes()
            .iter()
            .map(|keyframe| keyframe.value)
            .collect();
        // 1.0 × 3 would be 3, 0.5 × 3 is 1.5; 4 is the most allowed.
        assert_eq!(values, vec![1.5, 3.0]);
        let (project, _) = apply_and_check_revert(&project, ScaleClipVolume::new(clip_id, 2.0));
        let values: Vec<f32> = clip(&project, clip_id)
            .volume_multiplier
            .keyframes()
            .iter()
            .map(|keyframe| keyframe.value)
            .collect();
        assert_eq!(values, vec![3.0, 4.0]);

        let error = apply_expecting_error(
            fixture.session.project(),
            ScaleClipVolume::new(fixture.title_clip_id, 2.0),
        );
        assert!(matches!(error, EditError::ClipHasNoSound { .. }));
    }
}

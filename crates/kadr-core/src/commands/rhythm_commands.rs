//! Commands for audio effects and rhythm: a clip's sound effects as a whole (a
//! voice preset), whether a speed change keeps the pitch, and the beats found in
//! a clip's sound.

use super::{ClipChangeRecord, CreatedObject, EditCommand, IdAllocatorRecord};
use crate::beat_markers::BeatMarkers;
use crate::clip::ClipContent;
use crate::effect::{Effect, EffectKind};
use crate::error::EditError;
use crate::ids::{ClipId, EffectId};
use crate::project::Project;
use crate::validation::reason_clip_has_no_sound;

/// The refusal for sound settings on a clip without sound.
fn require_sound(project: &Project, clip_id: ClipId) -> Result<(), EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    match reason_clip_has_no_sound(project, clip) {
        Some(reason) => Err(EditError::ClipHasNoSound { clip_id, reason }),
        None => Ok(()),
    }
}

/// Replaces every sound effect of a clip with a new list (for example a voice
/// preset's), in one step. Its picture effects stay as they are.
#[derive(Debug)]
pub struct SetSoundEffects {
    clip_id: ClipId,
    kinds: Vec<EffectKind>,
    change_record: ClipChangeRecord,
    id_allocator_record: IdAllocatorRecord,
}

impl SetSoundEffects {
    /// Prepares the change. Every kind must be a sound effect, at most one of
    /// each; an empty list removes the clip's sound effects. The new effects are
    /// enabled.
    pub fn new(clip_id: ClipId, kinds: Vec<EffectKind>) -> Self {
        Self {
            clip_id,
            kinds,
            change_record: ClipChangeRecord::default(),
            id_allocator_record: IdAllocatorRecord::default(),
        }
    }
}

impl EditCommand for SetSoundEffects {
    fn label(&self) -> String {
        if self.kinds.is_empty() {
            return format!("Remove the sound effects of clip {}", self.clip_id);
        }
        let names: Vec<&str> = self.kinds.iter().map(EffectKind::display_name).collect();
        format!(
            "Give clip {} the sound effects {}",
            self.clip_id,
            names.join(", ")
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        if let Some(picture_effect) = self.kinds.iter().find(|kind| !kind.is_sound_effect()) {
            return Err(EditError::NotASoundEffect {
                effect_name: picture_effect.display_name(),
            });
        }
        if !self.kinds.is_empty() {
            require_sound(project, self.clip_id)?;
        } else {
            project.require_clip(self.clip_id)?;
        }
        self.id_allocator_record.remember(project);
        let new_effects: Vec<Effect> = self
            .kinds
            .iter()
            .map(|kind| Effect {
                id: EffectId::from_raw(project.id_allocator_mut().allocate_raw_id()),
                is_enabled: true,
                kind: kind.clone(),
            })
            .collect();
        let created = new_effects
            .iter()
            .map(|effect| CreatedObject::Effect(effect.id))
            .collect();
        let result = self
            .change_record
            .replace_clip(project, self.clip_id, |current| {
                let mut new_version = current.clone();
                new_version
                    .effects
                    .retain(|effect| !effect.kind.is_sound_effect());
                new_version.effects.extend(new_effects);
                Ok(new_version)
            });
        if let Err(error) = result {
            let label = self.label();
            self.id_allocator_record.restore(project, &label)?;
            return Err(error);
        }
        Ok(created)
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record
            .restore_previous_version(project, &label)?;
        self.id_allocator_record.restore(project, &label)
    }
}

/// Chooses whether a media clip's sound keeps its pitch when its speed changes
/// (decision record 0111).
#[derive(Debug)]
pub struct SetSpeedKeepsPitch {
    clip_id: ClipId,
    keeps_pitch: bool,
    change_record: ClipChangeRecord,
}

impl SetSpeedKeepsPitch {
    /// Prepares the change: `true` keeps the pitch (the default), `false` plays
    /// higher when faster and lower when slower.
    pub fn new(clip_id: ClipId, keeps_pitch: bool) -> Self {
        Self {
            clip_id,
            keeps_pitch,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetSpeedKeepsPitch {
    fn label(&self) -> String {
        if self.keeps_pitch {
            format!("Keep the pitch of clip {} at any speed", self.clip_id)
        } else {
            format!("Let the pitch of clip {} follow its speed", self.clip_id)
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        require_sound(project, self.clip_id)?;
        let keeps_pitch = self.keeps_pitch;
        self.change_record
            .replace_clip(project, self.clip_id, |current| {
                let mut new_version = current.clone();
                if let ClipContent::Media(segment) = &mut new_version.content {
                    segment.keeps_pitch = keeps_pitch;
                }
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Stores (or removes) the beats found in a clip's sound.
#[derive(Debug)]
pub struct SetBeatMarkers {
    clip_id: ClipId,
    beat_markers: Option<BeatMarkers>,
    change_record: ClipChangeRecord,
}

impl SetBeatMarkers {
    /// Prepares the change: `None` removes the clip's beats.
    pub fn new(clip_id: ClipId, beat_markers: Option<BeatMarkers>) -> Self {
        Self {
            clip_id,
            beat_markers,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetBeatMarkers {
    fn label(&self) -> String {
        match &self.beat_markers {
            Some(markers) => format!(
                "Mark {} beats on clip {}",
                markers.beats.len(),
                self.clip_id
            ),
            None => format!("Remove the beat markers of clip {}", self.clip_id),
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        if self.beat_markers.is_some() {
            require_sound(project, self.clip_id)?;
        }
        let beat_markers = self.beat_markers.clone();
        self.change_record
            .replace_clip(project, self.clip_id, |current| {
                let mut new_version = current.clone();
                new_version.beat_markers = beat_markers;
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
    use crate::beat_markers::BeatMarker;
    use crate::commands::test_support::{apply_and_check_revert, apply_expecting_error};
    use crate::commands::{
        AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
    };
    use crate::effect::ColorAdjustment;
    use crate::history::EditSession;
    use crate::media_asset::test_samples::ten_second_video;
    use crate::project::ProjectSettings;
    use crate::sound_effect::{Echo, PitchShift, Reverb, VoicePreset};
    use crate::time::{TimeSpan, Timestamp};
    use crate::timeline::TrackKind;

    /// A project with a 4 s video clip and a title; returns both clip ids.
    fn fixture() -> (EditSession, ClipId, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_id = session
            .execute(ImportMedia::new(ten_second_video()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let video_clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::from_whole_seconds(1),
                Timestamp::from_whole_seconds(5),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        let title_clip_id = session
            .execute(AddClip::text(
                track_id,
                "Hello",
                TimeSpan::from_whole_seconds(2),
                Timestamp::from_whole_seconds(6),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, video_clip_id, title_clip_id)
    }

    fn effects_of(project: &Project, clip_id: ClipId) -> &[Effect] {
        &project.require_clip(clip_id).unwrap().1.effects
    }

    #[test]
    fn a_preset_replaces_the_sound_effects_and_keeps_the_picture_effects() {
        let (mut session, clip_id, _) = fixture();
        session
            .execute(AddEffect::new(
                clip_id,
                EffectKind::ColorAdjustment(ColorAdjustment::NEUTRAL),
            ))
            .unwrap();
        session
            .execute(AddEffect::new(clip_id, EffectKind::Echo(Echo::DEFAULT)))
            .unwrap();
        let project = session.project().clone();

        let (robot, created) = apply_and_check_revert(
            &project,
            SetSoundEffects::new(clip_id, VoicePreset::Robot.sound_effects()),
        );

        let effects = effects_of(&robot, clip_id);
        assert!(matches!(effects[0].kind, EffectKind::ColorAdjustment(_)));
        let sound_kinds: Vec<EffectKind> = effects[1..].iter().map(|e| e.kind.clone()).collect();
        assert_eq!(sound_kinds, VoicePreset::Robot.sound_effects());
        assert_eq!(created.len(), sound_kinds.len());
        assert!(effects.iter().all(|effect| effect.is_enabled));

        let (cleared, _) =
            apply_and_check_revert(&robot, SetSoundEffects::new(clip_id, Vec::new()));
        assert_eq!(effects_of(&cleared, clip_id).len(), 1);
    }

    #[test]
    fn sound_effects_need_sound_and_only_sound_effects_are_taken() {
        let (session, video_clip_id, title_clip_id) = fixture();
        let project = session.project();
        assert!(matches!(
            apply_expecting_error(
                project,
                SetSoundEffects::new(title_clip_id, vec![EffectKind::Reverb(Reverb::DEFAULT)]),
            ),
            EditError::ClipHasNoSound { .. }
        ));
        assert!(matches!(
            apply_expecting_error(
                project,
                SetSoundEffects::new(
                    video_clip_id,
                    vec![EffectKind::ColorAdjustment(ColorAdjustment::NEUTRAL)]
                ),
            ),
            EditError::NotASoundEffect { .. }
        ));
    }

    #[test]
    fn two_sound_effects_of_one_kind_are_refused() {
        let (mut session, clip_id, _) = fixture();
        let error = session
            .execute(SetSoundEffects::new(
                clip_id,
                vec![
                    EffectKind::PitchShift(PitchShift { semitones: 2.0 }),
                    EffectKind::PitchShift(PitchShift { semitones: 3.0 }),
                ],
            ))
            .unwrap_err();
        assert!(
            error.to_string().contains("at most one pitch shift"),
            "{error}"
        );
        session
            .execute(AddEffect::new(clip_id, EffectKind::Echo(Echo::DEFAULT)))
            .unwrap();
        assert!(
            session
                .execute(AddEffect::new(clip_id, EffectKind::Echo(Echo::DEFAULT)))
                .is_err()
        );
        let out_of_range = Echo {
            feedback_fraction: 1.5,
            ..Echo::DEFAULT
        };
        let error = session
            .execute(SetSoundEffects::new(
                clip_id,
                vec![EffectKind::Echo(out_of_range)],
            ))
            .unwrap_err();
        assert!(error.to_string().contains("feedback"), "{error}");
    }

    #[test]
    fn the_pitch_choice_is_kept_on_the_segment() {
        let (session, video_clip_id, title_clip_id) = fixture();
        let project = session.project();
        let (changed, _) =
            apply_and_check_revert(project, SetSpeedKeepsPitch::new(video_clip_id, false));
        let ClipContent::Media(segment) = &changed.require_clip(video_clip_id).unwrap().1.content
        else {
            panic!("not a media clip");
        };
        assert!(!segment.keeps_pitch);
        assert!(matches!(
            apply_expecting_error(project, SetSpeedKeepsPitch::new(title_clip_id, false)),
            EditError::ClipHasNoSound { .. }
        ));
    }

    #[test]
    fn beat_markers_are_stored_checked_and_removed() {
        let (session, clip_id, title_clip_id) = fixture();
        let project = session.project();
        let markers = BeatMarkers {
            analysed_source_start: Timestamp::from_whole_seconds(1),
            analysed_source_end: Timestamp::from_whole_seconds(5),
            tempo_in_beats_per_minute: Some(120.0),
            beats: (2..10)
                .map(|half_seconds| BeatMarker {
                    source_time: Timestamp::from_milliseconds(500 * half_seconds),
                    strength_fraction: 0.5,
                })
                .collect(),
        };
        let (marked, _) =
            apply_and_check_revert(project, SetBeatMarkers::new(clip_id, Some(markers.clone())));
        assert_eq!(
            marked.require_clip(clip_id).unwrap().1.beat_markers,
            Some(markers.clone())
        );
        let (cleared, _) = apply_and_check_revert(&marked, SetBeatMarkers::new(clip_id, None));
        assert_eq!(cleared.require_clip(clip_id).unwrap().1.beat_markers, None);
        assert!(matches!(
            apply_expecting_error(
                project,
                SetBeatMarkers::new(title_clip_id, Some(markers.clone()))
            ),
            EditError::ClipHasNoSound { .. }
        ));

        let mut session = EditSession::new(project.clone()).unwrap();
        let mut unsorted = markers;
        unsorted.beats.swap(0, 1);
        let error = session
            .execute(SetBeatMarkers::new(clip_id, Some(unsorted)))
            .unwrap_err();
        assert!(error.to_string().contains("out of order"), "{error}");
    }

    #[test]
    fn a_split_clip_keeps_its_beats_and_pitch_choice_on_both_parts() {
        let (mut session, clip_id, _) = fixture();
        session
            .execute(SetSpeedKeepsPitch::new(clip_id, false))
            .unwrap();
        let markers = BeatMarkers {
            analysed_source_start: Timestamp::from_whole_seconds(1),
            analysed_source_end: Timestamp::from_whole_seconds(5),
            tempo_in_beats_per_minute: None,
            beats: vec![BeatMarker {
                source_time: Timestamp::from_whole_seconds(4),
                strength_fraction: 1.0,
            }],
        };
        session
            .execute(SetBeatMarkers::new(clip_id, Some(markers.clone())))
            .unwrap();
        let second = session
            .execute(crate::commands::SplitClip::new(
                clip_id,
                Timestamp::from_whole_seconds(2),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        for part in [clip_id, second] {
            let clip = session.project().require_clip(part).unwrap().1;
            assert_eq!(clip.beat_markers, Some(markers.clone()));
            let ClipContent::Media(segment) = &clip.content else {
                panic!("not a media clip");
            };
            assert!(!segment.keeps_pitch);
        }
    }
}

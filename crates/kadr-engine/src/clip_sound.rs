//! A clip's sound before its volume: what to decode, then how to change it.
//!
//! The export ([`crate::export`]) and the preview's mixer
//! ([`crate::timeline_sound::TimelineSoundMixer`]) both make every clip's sound
//! from the same [`ClipSoundRecipe`], so they sound the same:
//!
//! 1. The backend decodes the clip's range of its file at the clip's speed,
//!    keeping the pitch, at exactly the clip's length.
//! 2. When the clip's pitch follows its speed (decision record 0111), the range
//!    is decoded at normal speed instead, then squeezed or stretched to the
//!    clip's length like a tape, in Rust
//!    ([`kadr_media::sound_processing::resampling`]): the same on every
//!    platform.
//! 3. The clip's enabled sound effects apply, in their fixed order
//!    ([`SoundEffectChain`], decision record 0110).
//!
//! Effects need the sound before them (an echo repeats what came earlier), so a
//! clip's sound is always made whole, from its start.

use kadr_core::clip::{Clip, ClipContent, PlaybackSpeed};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::sound_processing::SoundEffectChain;
use kadr_media::sound_processing::resampling::resample_to_length;
use kadr_media::{AudioBuffer, AudioSegmentRequest, MediaBackend, MediaError};

/// How one clip's sound is made, before its volume and fades. Two equal recipes
/// give the same sound, so a mixer can keep sounds by recipe.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClipSoundRecipe {
    /// What the backend decodes.
    pub(crate) decoding: AudioSegmentRequest,
    /// The clip's length in samples, when the decoded sound (at normal speed)
    /// is squeezed or stretched to it, its pitch following the speed. `None`
    /// when the backend already decoded it at the clip's speed and length.
    pub(crate) varispeed_samples_per_channel: Option<usize>,
    /// The clip's enabled sound effects.
    pub(crate) effects: SoundEffectChain,
}

impl ClipSoundRecipe {
    /// The sound's length in samples per channel: the clip's length.
    pub(crate) fn samples_per_channel(&self) -> usize {
        self.varispeed_samples_per_channel
            .unwrap_or(self.decoding.output_samples_per_channel)
    }

    /// Whether the decoded sound is changed afterwards (speed or effects).
    pub(crate) fn processes_the_decoded_sound(&self) -> bool {
        self.varispeed_samples_per_channel.is_some() || !self.effects.is_empty()
    }

    /// Decodes the clip's sound and processes it.
    ///
    /// # Errors
    ///
    /// Fails when the sound cannot be decoded.
    pub(crate) fn render(&self, backend: &dyn MediaBackend) -> Result<AudioBuffer, MediaError> {
        let decoded = backend.decode_audio_segment(&self.decoding)?;
        Ok(self.process(decoded))
    }

    /// Processes sound decoded with [`Self::decoding`].
    pub(crate) fn process(&self, decoded: AudioBuffer) -> AudioBuffer {
        let at_speed = match self.varispeed_samples_per_channel {
            Some(sample_count) => AudioBuffer::from_interleaved_stereo(
                decoded.sample_rate_in_hertz(),
                resample_to_length(decoded.interleaved_samples(), sample_count),
            ),
            None => decoded,
        };
        self.effects.apply(at_speed)
    }
}

/// How `clip`'s sound is made at `sample_rate`, or `None` if it has no sound.
pub(crate) fn clip_sound_recipe(
    project: &Project,
    clip: &Clip,
    sample_rate: u32,
) -> Option<ClipSoundRecipe> {
    let ClipContent::Media(segment) = &clip.content else {
        return None;
    };
    let media_asset = project.media_asset(segment.media_asset_id)?;
    if !media_asset.description.has_audio() {
        return None;
    }
    // Start and end positions are rounded the same way for every clip, so two
    // clips placed end to end leave no gap and no overlap between their sounds.
    let first_sample = sample_index_at(clip.timeline_start, sample_rate);
    let end_sample = sample_index_at(clip.timeline_end(), sample_rate);
    let clip_samples = end_sample.saturating_sub(first_sample);
    let follows_speed = !segment.keeps_pitch && segment.speed != PlaybackSpeed::NORMAL;
    let decoding = AudioSegmentRequest {
        file_path: media_asset.description.file_path.clone(),
        source_start: segment.source_start,
        source_end: segment.source_end,
        speed: if follows_speed {
            PlaybackSpeed::NORMAL
        } else {
            segment.speed
        },
        output_sample_rate_in_hertz: sample_rate,
        output_samples_per_channel: if follows_speed {
            source_samples(segment.source_span(), sample_rate)
        } else {
            clip_samples
        },
    };
    Some(ClipSoundRecipe {
        decoding,
        varispeed_samples_per_channel: follows_speed.then_some(clip_samples),
        effects: SoundEffectChain::of_enabled_effects(&clip.effects),
    })
}

/// The number of samples a span of the source lasts at normal speed.
fn source_samples(span: TimeSpan, sample_rate: u32) -> usize {
    sample_index_at(Timestamp::ZERO + span, sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_assembly::assemble_project_from_files;
    use crate::test_media::test_media_backend;
    use kadr_core::commands::{SetClipSpeed, SetSpeedKeepsPitch};
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::PictureSize;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::FrameRate;
    use kadr_media::test_patterns::{
        BeepPattern, TestVideoDescription, tone_strength, write_test_video,
    };

    /// A two-second video playing a continuous 1 kHz tone, at `speed`, keeping
    /// its pitch or not.
    fn tone_project(
        directory: &std::path::Path,
        speed: PlaybackSpeed,
        keeps_pitch: bool,
    ) -> Project {
        let backend = test_media_backend();
        let duration = TimeSpan::from_whole_seconds(2);
        let video = directory.join("tone.mp4");
        write_test_video(
            &backend,
            &TestVideoDescription {
                output_path: video.clone(),
                width_in_pixels: 64,
                height_in_pixels: 48,
                frame_rate: FrameRate::FPS_30,
                duration,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::continuous(1_000.0, 0.5, duration),
            },
        )
        .unwrap();
        let project = assemble_project_from_files(
            &backend,
            &[video],
            ProjectSettings {
                canvas_size: PictureSize {
                    width_in_pixels: 64,
                    height_in_pixels: 48,
                },
                ..ProjectSettings::landscape_1080p()
            },
            duration,
        )
        .unwrap();
        let mut session = EditSession::new(project).unwrap();
        let clip_id = session.project().timeline().clip_ids()[0];
        session.execute(SetClipSpeed::new(clip_id, speed)).unwrap();
        session
            .execute(SetSpeedKeepsPitch::new(clip_id, keeps_pitch))
            .unwrap();
        session.into_project()
    }

    fn rendered(project: &Project) -> (ClipSoundRecipe, Vec<f32>) {
        let clip = &project.timeline().tracks()[0].clips()[0];
        let recipe = clip_sound_recipe(project, clip, 48_000).unwrap();
        let sound = recipe.render(&test_media_backend()).unwrap();
        assert_eq!(sound.samples_per_channel(), recipe.samples_per_channel());
        (recipe, sound.to_mono())
    }

    #[test]
    fn a_speed_that_keeps_the_pitch_is_decoded_at_that_speed() {
        let directory = tempfile::tempdir().unwrap();
        let project = tone_project(
            directory.path(),
            PlaybackSpeed::from_fraction(3, 2).unwrap(),
            true,
        );

        let (recipe, mono) = rendered(&project);

        assert_eq!(recipe.varispeed_samples_per_channel, None);
        assert_eq!(
            recipe.decoding.speed,
            PlaybackSpeed::from_fraction(3, 2).unwrap()
        );
        assert_eq!(mono.len(), 64_000);
        let middle = &mono[16_000..48_000];
        assert!(tone_strength(middle, 48_000, 1_000.0) > 0.1);
    }

    #[test]
    fn a_speed_whose_pitch_follows_plays_higher_at_the_clip_length() {
        let directory = tempfile::tempdir().unwrap();
        let project = tone_project(
            directory.path(),
            PlaybackSpeed::from_fraction(3, 2).unwrap(),
            false,
        );

        let (recipe, mono) = rendered(&project);

        // Decoded whole at normal speed, then squeezed to the clip's 4/3 s.
        assert_eq!(recipe.decoding.speed, PlaybackSpeed::NORMAL);
        assert_eq!(recipe.decoding.output_samples_per_channel, 96_000);
        assert_eq!(recipe.varispeed_samples_per_channel, Some(64_000));
        assert_eq!(mono.len(), 64_000);
        let middle = &mono[16_000..48_000];
        assert!(tone_strength(middle, 48_000, 1_500.0) > 0.1);
        assert!(tone_strength(middle, 48_000, 1_000.0) < 0.001);
    }

    #[test]
    fn at_normal_speed_the_pitch_choice_changes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let project = tone_project(directory.path(), PlaybackSpeed::NORMAL, false);
        let clip = &project.timeline().tracks()[0].clips()[0];
        let recipe = clip_sound_recipe(&project, clip, 48_000).unwrap();
        assert!(!recipe.processes_the_decoded_sound());
    }
}

//! A clip's sound before its volume: what to decode, then how to change it.
//!
//! The export ([`crate::export`]) and the preview's mixer
//! ([`crate::timeline_sound::TimelineSoundMixer`]) both make every clip's sound
//! from the same [`ClipSoundRecipe`], so they sound the same:
//!
//! 1. The backend decodes the clip's range of its file. A clip played at one
//!    speed whose sound keeps its pitch is decoded at that speed, at exactly
//!    the clip's length; any other clip is decoded at normal speed.
//! 2. The decoded sound becomes the clip's, in Rust, the same on every
//!    platform:
//!    - played backwards (decision record 0116), its samples are reversed;
//!    - along a speed curve (decision record 0115), it is stretched along the
//!      curve's exact mapping, keeping its pitch
//!      ([`kadr_media::sound_processing::time_stretch`]);
//!    - at one speed whose pitch follows it (decision record 0111), it is
//!      squeezed or stretched to the clip's length like a tape
//!      ([`kadr_media::sound_processing::resampling`]).
//! 3. The clip's enabled sound effects apply, in their fixed order
//!    ([`SoundEffectChain`], decision record 0110).
//!
//! Effects need the sound before them (an echo repeats what came earlier), so
//! such a clip's sound is always made whole, from its start; one played as it is
//! decoded is made in parts for playback (`sound_parts.rs`). A clip played
//! backwards without sound has none.

use std::ops::ControlFlow;

use kadr_core::clip::{Clip, ClipContent, MediaSegment, PlaybackSpeed};
use kadr_core::project::Project;
use kadr_core::time::{TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_media::audio_buffer::{STEREO_CHANNEL_COUNT, sample_index_at};
use kadr_media::sound_processing::SoundEffectChain;
use kadr_media::sound_processing::resampling::resample_to_length;
use kadr_media::sound_processing::time_stretch::stretch_stereo_along;
use kadr_media::{AudioBuffer, AudioSegmentRequest, MediaBackend, MediaError};

/// How one clip's sound is made, before its volume and fades. Two equal recipes
/// give the same sound, so a mixer can keep sounds by recipe.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClipSoundRecipe {
    /// What the backend decodes.
    pub(crate) decoding: AudioSegmentRequest,
    /// How the decoded sound becomes the clip's, or `None` when the backend
    /// already decoded it as the clip plays it (forwards, at one speed, its
    /// pitch kept).
    pub(crate) retiming: Option<SoundRetiming>,
    /// The clip's enabled sound effects.
    pub(crate) effects: SoundEffectChain,
}

/// How a clip's decoded sound is turned into the clip's: its range, which way
/// it plays, at what speed or along which curve, its pitch choice, and the
/// exact length of the result.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SoundRetiming {
    /// The clip's range of its file and how it plays it.
    pub(crate) segment: MediaSegment,
    /// The clip's length, in samples per channel.
    pub(crate) output_samples_per_channel: usize,
}

impl ClipSoundRecipe {
    /// The sound's length in samples per channel: the clip's length.
    pub(crate) fn samples_per_channel(&self) -> usize {
        self.retiming
            .as_ref()
            .map_or(self.decoding.output_samples_per_channel, |retiming| {
                retiming.output_samples_per_channel
            })
    }

    /// Whether the decoded sound is changed afterwards (retimed or given effects).
    pub(crate) fn processes_the_decoded_sound(&self) -> bool {
        self.retiming.is_some() || !self.effects.is_empty()
    }

    /// Whether any part of the sound needs what comes before it: its effects do,
    /// and so does a speed change, which searches the sound for where to cut.
    /// Any other sound can be decoded from anywhere (`sound_parts.rs`).
    pub(crate) fn needs_the_whole_sound(&self) -> bool {
        self.processes_the_decoded_sound() || self.decoding.speed != PlaybackSpeed::NORMAL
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

    /// The sound [`Self::render`] makes, or `None` as soon as `keep_going` says
    /// no: it is asked at each piece decoded, then before each step of the
    /// processing.
    ///
    /// # Errors
    ///
    /// Fails when the sound cannot be decoded.
    pub(crate) fn render_while(
        &self,
        backend: &dyn MediaBackend,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<Option<AudioBuffer>, MediaError> {
        let length = self.decoding.output_samples_per_channel * STEREO_CHANNEL_COUNT;
        let mut samples = Vec::with_capacity(length);
        backend.stream_audio_segment_while(&self.decoding, &mut |decoded| {
            samples.extend_from_slice(decoded);
            if keep_going() {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        })?;
        if !keep_going() {
            return Ok(None);
        }
        let sample_rate = self.decoding.output_sample_rate_in_hertz;
        let as_played = self.retimed(AudioBuffer::from_interleaved_stereo(sample_rate, samples));
        Ok(keep_going().then(|| self.effects.apply(as_played)))
    }

    /// Processes sound decoded with [`Self::decoding`].
    pub(crate) fn process(&self, decoded: AudioBuffer) -> AudioBuffer {
        self.effects.apply(self.retimed(decoded))
    }

    /// The decoded sound as the clip plays it, before its effects.
    fn retimed(&self, decoded: AudioBuffer) -> AudioBuffer {
        match &self.retiming {
            Some(retiming) => retiming.apply(&decoded),
            None => decoded,
        }
    }
}

impl SoundRetiming {
    /// The clip's sound from the decoded one: reversed when it plays
    /// backwards, then stretched along its speed curve (pitch kept) or, at one
    /// speed whose pitch follows it, resampled to its length like a tape.
    fn apply(&self, decoded: &AudioBuffer) -> AudioBuffer {
        let sample_rate = decoded.sample_rate_in_hertz();
        let mut samples = decoded.interleaved_samples().to_vec();
        if self.segment.direction.is_reversed() {
            reverse_stereo_frames(&mut samples);
        }
        if !self.segment.has_constant_speed() {
            samples = stretch_stereo_along(
                &samples,
                sample_rate,
                self.output_samples_per_channel,
                |output_frame| decoded_frame_played_at(&self.segment, output_frame, sample_rate),
            );
        } else if self.segment.pitch_follows_speed() {
            samples = resample_to_length(&samples, self.output_samples_per_channel);
        }
        let mut sound = AudioBuffer::from_interleaved_stereo(sample_rate, samples);
        sound.resize(self.output_samples_per_channel);
        sound
    }
}

/// Where, in the sound decoded at normal speed from the start of the range
/// (reversed first when played backwards), the clip plays at its sample
/// `output_frame`: the file played so far, in samples.
fn decoded_frame_played_at(segment: &MediaSegment, output_frame: usize, sample_rate: u32) -> f64 {
    let time_in_clip =
        output_frame as i128 * i128::from(TICKS_PER_SECOND) / i128::from(sample_rate.max(1));
    let played_ticks = segment.played_offset_continued_at(time_in_clip);
    played_ticks as f64 * f64::from(sample_rate) / TICKS_PER_SECOND as f64
}

/// Reverses the order of interleaved stereo frames, keeping each frame's
/// left and right samples in place.
fn reverse_stereo_frames(samples: &mut [f32]) {
    let (frames, _) = samples.as_chunks_mut::<STEREO_CHANNEL_COUNT>();
    frames.reverse();
}

/// How `clip`'s sound is made at `sample_rate`, or `None` if it has no sound
/// (or plays backwards without it).
pub(crate) fn clip_sound_recipe(
    project: &Project,
    clip: &Clip,
    sample_rate: u32,
) -> Option<ClipSoundRecipe> {
    let ClipContent::Media(segment) = &clip.content else {
        return None;
    };
    if !segment.direction.plays_sound() {
        return None;
    }
    let media_asset = project.media_asset(segment.media_asset_id)?;
    if !media_asset.description.has_audio() {
        return None;
    }
    // Start and end positions are rounded the same way for every clip, so two
    // clips placed end to end leave no gap and no overlap between their sounds.
    let first_sample = sample_index_at(clip.timeline_start, sample_rate);
    let end_sample = sample_index_at(clip.timeline_end(), sample_rate);
    let clip_samples = end_sample.saturating_sub(first_sample);
    // The backend's own speed change keeps the pitch at one speed; anything
    // else is decoded at normal speed and retimed here.
    let decoded_at_speed = segment.has_constant_speed() && !segment.pitch_follows_speed();
    let decoding = AudioSegmentRequest {
        file_path: media_asset.description.file_path.clone(),
        source_start: segment.source_start,
        source_end: segment.source_end,
        speed: if decoded_at_speed {
            segment.speed
        } else {
            PlaybackSpeed::NORMAL
        },
        output_sample_rate_in_hertz: sample_rate,
        output_samples_per_channel: if decoded_at_speed {
            clip_samples
        } else {
            source_samples(segment.source_span(), sample_rate)
        },
    };
    let retiming = (segment.direction.is_reversed() || !decoded_at_speed).then(|| SoundRetiming {
        segment: segment.clone(),
        output_samples_per_channel: clip_samples,
    });
    Some(ClipSoundRecipe {
        decoding,
        retiming,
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
    use kadr_core::clip::PlaybackDirection;
    use kadr_core::commands::{
        SetClipDirection, SetClipSpeed, SetClipSpeedRamp, SetSpeedKeepsPitch,
    };
    use kadr_core::history::EditSession;
    use kadr_core::ids::ClipId;
    use kadr_core::media_asset::PictureSize;
    use kadr_core::project::ProjectSettings;
    use kadr_core::speed_ramp::SpeedRampPreset;
    use kadr_core::time::FrameRate;
    use kadr_media::test_patterns::{
        BeepPattern, TestVideoDescription, tone_strength, write_test_video,
    };

    /// A two-second video playing a continuous 1 kHz tone, as one clip, and
    /// that clip's id.
    fn tone_session(directory: &std::path::Path) -> (EditSession, ClipId) {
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
        let session = EditSession::new(project).unwrap();
        let clip_id = session.project().timeline().clip_ids()[0];
        (session, clip_id)
    }

    /// The tone clip at `speed`, keeping its pitch or not.
    fn tone_project(
        directory: &std::path::Path,
        speed: PlaybackSpeed,
        keeps_pitch: bool,
    ) -> Project {
        let (mut session, clip_id) = tone_session(directory);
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

        assert_eq!(recipe.retiming, None);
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
        assert_eq!(recipe.samples_per_channel(), 64_000);
        assert!(recipe.retiming.is_some());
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

    #[test]
    fn a_reversed_clip_whose_pitch_follows_its_speed_is_reversed_then_resampled() {
        let directory = tempfile::tempdir().unwrap();
        let mut session = EditSession::new(tone_project(
            directory.path(),
            PlaybackSpeed::from_fraction(3, 2).unwrap(),
            false,
        ))
        .unwrap();
        let clip_id = session.project().timeline().clip_ids()[0];
        session
            .execute(SetClipDirection::new(clip_id, PlaybackDirection::Reversed))
            .unwrap();

        let (recipe, mono) = rendered(session.project());

        assert_eq!(recipe.decoding.speed, PlaybackSpeed::NORMAL);
        assert_eq!(recipe.samples_per_channel(), 64_000);
        let middle = &mono[16_000..48_000];
        assert!(tone_strength(middle, 48_000, 1_500.0) > 0.1);
        assert!(tone_strength(middle, 48_000, 1_000.0) < 0.001);
    }

    #[test]
    fn a_speed_curve_keeps_the_pitch_whatever_the_choice() {
        let directory = tempfile::tempdir().unwrap();
        let (mut session, clip_id) = tone_session(directory.path());
        session
            .execute(SetSpeedKeepsPitch::new(clip_id, false))
            .unwrap();
        session
            .execute(SetClipSpeedRamp::new(
                clip_id,
                Some(SpeedRampPreset::Bullet.shape()),
            ))
            .unwrap();
        let segment_follows = match &session.project().timeline().tracks()[0].clips()[0].content {
            ClipContent::Media(segment) => segment.pitch_follows_speed(),
            _ => unreachable!(),
        };
        assert!(!segment_follows);

        let (recipe, mono) = rendered(session.project());

        // Decoded at normal speed and stretched along the curve: still 1 kHz.
        assert_eq!(recipe.decoding.speed, PlaybackSpeed::NORMAL);
        let quarter = mono.len() / 4;
        let middle = &mono[quarter..3 * quarter];
        assert!(tone_strength(middle, 48_000, 1_000.0) > 0.1);
    }
}

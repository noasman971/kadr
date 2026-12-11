//! The mixed sound of a part of the timeline, for playback in an interface.
//!
//! The export mixes the whole timeline at once. Playback needs a few seconds at a
//! time, starting anywhere, again and again while the user plays, stops and edits.
//! [`TimelineSoundMixer`] mixes any range **exactly like the export** (same
//! recipe per clip: decoding, speed and sound effects; same sample positions,
//! same volumes and sound fades), and keeps the sound of recent clips so
//! playing again does not decode again.
//!
//! Each clip's sound is made whole the first time it is heard: decoding a range
//! in the middle of a clip would restart the time-stretching filter at every chunk
//! and could click at the joins, and an echo or a reverb needs what came before.
//! When only a clip's effects change, its decoded sound is kept and processed
//! again: trying settings does not decode the file again.

use std::sync::Arc;

use kadr_core::project::Project;
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::{AudioBuffer, MediaBackend, MediaError};

use crate::clip_sound::{ClipSoundRecipe, clip_sound_recipe};
use crate::export::audio_mixer::clip_gain;

/// Samples per channel of decoded sound a mixer keeps: ten minutes at 48 kHz,
/// about 230 MB. Enough for every clip of a typical short edit.
const MAXIMUM_CACHED_SAMPLES_PER_CHANNEL: usize = 48_000 * 60 * 10;

/// The sound of one clip, and the recipe that made it.
struct CachedClipSound {
    recipe: ClipSoundRecipe,
    /// The sound as decoded, before any processing (the same as `sound` when
    /// the recipe processes nothing).
    decoded: Arc<AudioBuffer>,
    /// The clip's sound.
    sound: Arc<AudioBuffer>,
}

impl CachedClipSound {
    /// Samples per channel kept in memory.
    fn kept_samples_per_channel(&self) -> usize {
        if Arc::ptr_eq(&self.decoded, &self.sound) {
            self.sound.samples_per_channel()
        } else {
            self.decoded.samples_per_channel() + self.sound.samples_per_channel()
        }
    }
}

/// Mixes ranges of a project's sound, keeping recently decoded clips.
pub struct TimelineSoundMixer {
    /// Most recently used last.
    clip_sounds: Vec<CachedClipSound>,
    /// The most samples per channel kept, or `None` for no limit.
    maximum_cached_samples_per_channel: Option<usize>,
}

impl Default for TimelineSoundMixer {
    fn default() -> Self {
        Self {
            clip_sounds: Vec::new(),
            maximum_cached_samples_per_channel: Some(MAXIMUM_CACHED_SAMPLES_PER_CHANNEL),
        }
    }
}

impl TimelineSoundMixer {
    /// A mixer with nothing decoded yet, keeping about ten minutes of sound.
    pub fn new() -> Self {
        Self::default()
    }

    /// A mixer that keeps every clip it decodes until
    /// [`Self::forget_sounds_ending_before`] lets it go, for a caller that mixes
    /// a range once from start to end (speech recognition). With a size limit,
    /// long clips heard together push each other out and are decoded again for
    /// every range.
    pub fn without_cache_limit() -> Self {
        Self {
            clip_sounds: Vec::new(),
            maximum_cached_samples_per_channel: None,
        }
    }

    /// Forgets the decoded sound of every clip of `project` that ends at or
    /// before `sample` (at `sample_rate`, from the start of the timeline): a
    /// caller moving forward will not hear them again.
    pub fn forget_sounds_ending_before(
        &mut self,
        project: &Project,
        sample_rate: u32,
        sample: usize,
    ) {
        let still_heard: Vec<ClipSoundRecipe> = project
            .timeline()
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .filter_map(|clip| {
                let recipe = clip_sound_recipe(project, clip, sample_rate)?;
                let clip_end_sample = sample_index_at(clip.timeline_start, sample_rate)
                    + recipe.samples_per_channel();
                (clip_end_sample > sample).then_some(recipe)
            })
            .collect();
        self.clip_sounds
            .retain(|cached| still_heard.contains(&cached.recipe));
    }

    /// The sound of `project`'s timeline from sample `first_sample` (at the
    /// project's sample rate, counted from the start of the timeline), lasting
    /// `sample_count` samples. Past the end of the timeline, it is silence.
    ///
    /// # Errors
    ///
    /// Fails when the sound of a clip in the range cannot be decoded.
    pub fn mix_range(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        first_sample: usize,
        sample_count: usize,
    ) -> Result<AudioBuffer, MediaError> {
        let sample_rate = project.settings().audio_sample_rate_in_hertz;
        self.mix_range_at_sample_rate(project, backend, sample_rate, first_sample, sample_count)
    }

    /// Like [`Self::mix_range`], at `sample_rate` instead of the project's (16 kHz
    /// for speech recognition): `first_sample` and `sample_count` count samples
    /// at that rate. Each clip is decoded at that rate, as the export would.
    ///
    /// # Errors
    ///
    /// Fails when the sound of a clip in the range cannot be decoded.
    pub fn mix_range_at_sample_rate(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        sample_rate: u32,
        first_sample: usize,
        sample_count: usize,
    ) -> Result<AudioBuffer, MediaError> {
        let mut mix = AudioBuffer::silence(sample_rate, sample_count);
        let end_sample = first_sample + sample_count;
        let audible_tracks = project
            .timeline()
            .tracks()
            .iter()
            .filter(|track| !track.is_muted);
        for track in audible_tracks {
            for clip in track.clips() {
                let Some(recipe) = clip_sound_recipe(project, clip, sample_rate) else {
                    continue;
                };
                let clip_first_sample = sample_index_at(clip.timeline_start, sample_rate);
                let clip_end_sample = clip_first_sample + recipe.samples_per_channel();
                if clip_end_sample <= first_sample || clip_first_sample >= end_sample {
                    continue;
                }
                let clip_sound = self.clip_sound(backend, recipe)?;
                let first_sample_in_clip = first_sample.saturating_sub(clip_first_sample);
                let first_sample_in_mix = clip_first_sample.saturating_sub(first_sample);
                let mixed_sample_count =
                    (clip_end_sample.min(end_sample)) - (clip_first_sample.max(first_sample));
                let part = AudioBuffer::from_interleaved_stereo(
                    sample_rate,
                    clip_sound
                        .interleaved_range(first_sample_in_clip, mixed_sample_count)
                        .to_vec(),
                );
                let gain = clip_gain(clip, sample_rate);
                mix.mix_in(&part, first_sample_in_mix, |sample_index| {
                    gain(first_sample_in_clip + sample_index)
                });
            }
        }
        mix.clamp_to_full_scale();
        Ok(mix)
    }

    /// The sound made by `recipe`, made now if it is not kept already. When a
    /// kept sound was decoded the same way (only the effects differ), its decoded
    /// sound is processed again and replaces it.
    fn clip_sound(
        &mut self,
        backend: &dyn MediaBackend,
        recipe: ClipSoundRecipe,
    ) -> Result<Arc<AudioBuffer>, MediaError> {
        if let Some(position) = self
            .clip_sounds
            .iter()
            .position(|cached| cached.recipe == recipe)
        {
            let cached = self.clip_sounds.remove(position);
            let sound = Arc::clone(&cached.sound);
            self.clip_sounds.push(cached);
            return Ok(sound);
        }
        let same_decoding = self
            .clip_sounds
            .iter()
            .position(|cached| cached.recipe.decoding == recipe.decoding);
        let decoded = match same_decoding {
            Some(position) => self.clip_sounds.remove(position).decoded,
            None => Arc::new(backend.decode_audio_segment(&recipe.decoding)?),
        };
        let sound = if recipe.processes_the_decoded_sound() {
            Arc::new(recipe.process(AudioBuffer::clone(&decoded)))
        } else {
            Arc::clone(&decoded)
        };
        self.clip_sounds.push(CachedClipSound {
            recipe,
            decoded,
            sound: Arc::clone(&sound),
        });
        self.forget_oldest_sounds_beyond_the_limit();
        Ok(sound)
    }

    /// Drops the least recently used sounds until the cache fits its limit
    /// (the sound just decoded is always kept).
    fn forget_oldest_sounds_beyond_the_limit(&mut self) {
        let Some(maximum_sample_count) = self.maximum_cached_samples_per_channel else {
            return;
        };
        let mut cached_sample_count: usize = self
            .clip_sounds
            .iter()
            .map(CachedClipSound::kept_samples_per_channel)
            .sum();
        while cached_sample_count > maximum_sample_count && self.clip_sounds.len() > 1 {
            let forgotten = self.clip_sounds.remove(0);
            cached_sample_count -= forgotten.kept_samples_per_channel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::ExportCancellation;
    use crate::export::audio_mixer::mix_timeline_sound;
    use crate::quick_assembly::assemble_project_from_files;
    use crate::test_media::{TestMediaBackend, test_media_backend};
    use kadr_core::clip::{AnimatableProperty, PlaybackSpeed};
    use kadr_core::commands::{SetClipPropertyValue, SetClipSpeed, SetSoundFades};
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::PictureSize;
    use kadr_core::project::ProjectSettings;
    use kadr_core::sound_fades::SoundFades;
    use kadr_core::time::{FrameRate, TimeSpan};
    use kadr_media::AudioSegmentRequest;
    use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};

    /// Two beeping videos end to end, the second at 1.5× and half volume, each
    /// with sound fades.
    fn two_clip_project(backend: &TestMediaBackend, directory: &std::path::Path) -> Project {
        let duration = TimeSpan::from_whole_seconds(2);
        let video = directory.join("beeps.mp4");
        write_test_video(
            backend,
            &TestVideoDescription {
                output_path: video.clone(),
                width_in_pixels: 64,
                height_in_pixels: 48,
                frame_rate: FrameRate::FPS_30,
                duration,
                audio_sample_rate_in_hertz: 44_100,
                sound: BeepPattern::every_second(
                    880.0,
                    0.6,
                    duration,
                    TimeSpan::from_milliseconds(300),
                ),
            },
        )
        .unwrap();
        let project = assemble_project_from_files(
            backend,
            &[video.clone(), video],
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
        let first_clip = session.project().timeline().clip_ids()[0];
        let second_clip = session.project().timeline().clip_ids()[1];
        session
            .execute(SetSoundFades::new(
                first_clip,
                SoundFades {
                    fade_in: TimeSpan::from_milliseconds(300),
                    fade_out: TimeSpan::from_whole_seconds(1),
                },
            ))
            .unwrap();
        session
            .execute(SetSoundFades::new(
                second_clip,
                SoundFades {
                    fade_in: TimeSpan::ZERO,
                    fade_out: TimeSpan::from_milliseconds(400),
                },
            ))
            .unwrap();
        session
            .execute(SetClipSpeed::new(
                second_clip,
                PlaybackSpeed::from_fraction(3, 2).unwrap(),
            ))
            .unwrap();
        session
            .execute(SetClipPropertyValue::new(
                second_clip,
                AnimatableProperty::Volume,
                0.5,
            ))
            .unwrap();
        session.into_project()
    }

    #[test]
    fn ranges_mixed_one_after_another_equal_the_export_mix() {
        let directory = tempfile::tempdir().unwrap();
        let backend = test_media_backend();
        let project = two_clip_project(&backend, directory.path());
        let export_mix =
            mix_timeline_sound(&project, &backend, &ExportCancellation::new()).unwrap();

        let mut mixer = TimelineSoundMixer::new();
        let mut playback_samples = Vec::new();
        // An uneven chunk length, so chunk edges fall inside clips and at odd places.
        let chunk_length = 7_919;
        let mut first_sample = 0;
        while first_sample < export_mix.samples_per_channel() {
            let chunk = mixer
                .mix_range(&project, &backend, first_sample, chunk_length)
                .unwrap();
            playback_samples.extend_from_slice(chunk.interleaved_samples());
            first_sample += chunk_length;
        }
        playback_samples.truncate(export_mix.interleaved_samples().len());

        assert_eq!(playback_samples, export_mix.interleaved_samples());
        // Every clip was decoded once and kept.
        assert_eq!(mixer.clip_sounds.len(), 2);
    }

    /// The two-clip project with sound effects on both clips, and the second
    /// clip's pitch following its speed.
    fn two_clip_project_with_effects(
        backend: &TestMediaBackend,
        directory: &std::path::Path,
    ) -> Project {
        use kadr_core::commands::{SetSoundEffects, SetSpeedKeepsPitch};
        use kadr_core::effect::EffectKind;
        use kadr_core::sound_effect::{Reverb, VoicePreset};

        let project = two_clip_project(backend, directory);
        let clip_ids = project.timeline().clip_ids();
        let mut session = EditSession::new(project).unwrap();
        session
            .execute(SetSoundEffects::new(
                clip_ids[0],
                VoicePreset::Robot.sound_effects(),
            ))
            .unwrap();
        session
            .execute(SetSoundEffects::new(
                clip_ids[1],
                vec![EffectKind::Reverb(Reverb::DEFAULT)],
            ))
            .unwrap();
        session
            .execute(SetSpeedKeepsPitch::new(clip_ids[1], false))
            .unwrap();
        session.into_project()
    }

    /// The whole timeline mixed in uneven chunks, as playback asks for it.
    fn mixed_in_chunks(
        mixer: &mut TimelineSoundMixer,
        project: &Project,
        backend: &dyn MediaBackend,
        total_samples: usize,
    ) -> Vec<f32> {
        let chunk_length = 7_919;
        let mut samples = Vec::new();
        let mut first_sample = 0;
        while first_sample < total_samples {
            let chunk = mixer
                .mix_range(project, backend, first_sample, chunk_length)
                .unwrap();
            samples.extend_from_slice(chunk.interleaved_samples());
            first_sample += chunk_length;
        }
        samples.truncate(total_samples * 2);
        samples
    }

    #[test]
    fn with_sound_effects_and_a_pitch_following_the_speed_playback_equals_the_export() {
        let directory = tempfile::tempdir().unwrap();
        let backend = test_media_backend();
        let project = two_clip_project_with_effects(&backend, directory.path());
        let export_mix =
            mix_timeline_sound(&project, &backend, &ExportCancellation::new()).unwrap();
        let plain_mix = mix_timeline_sound(
            &two_clip_project(&backend, directory.path()),
            &backend,
            &ExportCancellation::new(),
        )
        .unwrap();

        let mut mixer = TimelineSoundMixer::new();
        let playback = mixed_in_chunks(
            &mut mixer,
            &project,
            &backend,
            export_mix.samples_per_channel(),
        );

        assert_eq!(playback, export_mix.interleaved_samples());
        assert_eq!(
            export_mix.samples_per_channel(),
            plain_mix.samples_per_channel()
        );
        assert_ne!(export_mix, plain_mix, "the effects change the sound");
    }

    #[test]
    fn changing_only_an_effect_processes_the_kept_sound_again_without_decoding() {
        use kadr_core::commands::SetSoundEffects;
        use kadr_core::effect::EffectKind;
        use kadr_core::sound_effect::Echo;

        let directory = tempfile::tempdir().unwrap();
        let backend = CountingBackend {
            inner: test_media_backend(),
            decoded_sounds: std::sync::atomic::AtomicUsize::new(0),
        };
        let project = two_clip_project(&backend.inner, directory.path());
        let total = 48_000 * 2 + 64_000;
        let mut mixer = TimelineSoundMixer::new();
        mixed_in_chunks(&mut mixer, &project, &backend, total);
        let decoded_before = backend
            .decoded_sounds
            .load(std::sync::atomic::Ordering::SeqCst);

        let mut session = EditSession::new(project).unwrap();
        let first_clip = session.project().timeline().clip_ids()[0];
        session
            .execute(SetSoundEffects::new(
                first_clip,
                vec![EffectKind::Echo(Echo::DEFAULT)],
            ))
            .unwrap();
        let with_echo = mixed_in_chunks(&mut mixer, session.project(), &backend, total);

        assert_eq!(
            backend
                .decoded_sounds
                .load(std::sync::atomic::Ordering::SeqCst),
            decoded_before
        );
        assert_eq!(
            mixer.clip_sounds.len(),
            2,
            "the echo's sound replaced the plain one"
        );
        let exported = mix_timeline_sound(
            session.project(),
            &backend.inner,
            &ExportCancellation::new(),
        )
        .unwrap();
        assert_eq!(with_echo, exported.interleaved_samples()[..total * 2]);
    }

    #[test]
    fn fades_multiply_the_sound_from_and_to_silence() {
        let directory = tempfile::tempdir().unwrap();
        let backend = test_media_backend();
        let project = two_clip_project(&backend, directory.path());
        let mut without_fades = EditSession::new(project.clone()).unwrap();
        for clip_id in project.timeline().clip_ids() {
            without_fades
                .execute(SetSoundFades::new(clip_id, SoundFades::NONE))
                .unwrap();
        }
        let cancellation = ExportCancellation::new();
        let faded = mix_timeline_sound(&project, &backend, &cancellation).unwrap();
        let plain = mix_timeline_sound(without_fades.project(), &backend, &cancellation).unwrap();
        let sample_rate = 48_000.0_f32;
        let gain_at = |seconds: f32| {
            let frame = (seconds * sample_rate) as usize;
            // The beep's samples cross zero: compare the frame with the most sound.
            let (faded_value, plain_value) = (frame..frame + 48)
                .map(|index| {
                    (
                        faded.interleaved_samples()[index * 2],
                        plain.interleaved_samples()[index * 2],
                    )
                })
                .max_by(|first, second| first.1.abs().total_cmp(&second.1.abs()))
                .unwrap();
            faded_value / plain_value
        };
        // The first clip fades in over 0.3 s and out over its last second (it
        // ends at 2 s); its beeps sound from 0 to 0.3 s and from 1 to 1.3 s.
        assert_eq!(faded.interleaved_samples()[0], 0.0);
        for (seconds, expected_gain) in
            [(0.15, 0.5), (0.25, 0.25 / 0.3), (1.15, 0.85), (1.25, 0.75)]
        {
            let gain = gain_at(seconds);
            assert!((gain - expected_gain).abs() < 0.01, "{gain} at {seconds} s");
        }
    }

    /// A backend that counts the sounds it decodes.
    struct CountingBackend {
        inner: TestMediaBackend,
        decoded_sounds: std::sync::atomic::AtomicUsize,
    }

    impl MediaBackend for CountingBackend {
        fn probe(
            &self,
            file_path: &std::path::Path,
        ) -> Result<kadr_core::media_asset::MediaAssetDescription, MediaError> {
            self.inner.probe(file_path)
        }

        fn open_video_source(
            &self,
            file_path: &std::path::Path,
        ) -> Result<Box<dyn kadr_media::VideoFrameSource>, MediaError> {
            self.inner.open_video_source(file_path)
        }

        fn decode_audio_segment(
            &self,
            request: &AudioSegmentRequest,
        ) -> Result<AudioBuffer, MediaError> {
            self.decoded_sounds
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.decode_audio_segment(request)
        }

        fn create_export_sink(
            &self,
            settings: &kadr_media::ExportSinkSettings,
        ) -> Result<Box<dyn kadr_media::ExportSink>, MediaError> {
            self.inner.create_export_sink(settings)
        }
    }

    #[test]
    fn a_mixer_without_limit_decodes_each_clip_once_and_forgets_it_after_its_end() {
        let directory = tempfile::tempdir().unwrap();
        let backend = CountingBackend {
            inner: test_media_backend(),
            decoded_sounds: std::sync::atomic::AtomicUsize::new(0),
        };
        let project = two_clip_project(&backend.inner, directory.path());
        let sample_rate = 16_000;
        let piece_length = 8_000;
        // The first clip lasts 2 s; the second, at 1.5×, 1.333 s after it.
        let total_length = 16_000 * 2 + 21_334;

        let mut limited = TimelineSoundMixer::new();
        let mut unlimited = TimelineSoundMixer::without_cache_limit();
        let mut first_sample = 0;
        while first_sample < total_length {
            let expected = limited
                .mix_range_at_sample_rate(
                    &project,
                    &backend.inner,
                    sample_rate,
                    first_sample,
                    piece_length,
                )
                .unwrap();
            let piece = unlimited
                .mix_range_at_sample_rate(
                    &project,
                    &backend,
                    sample_rate,
                    first_sample,
                    piece_length,
                )
                .unwrap();
            assert_eq!(piece.interleaved_samples(), expected.interleaved_samples());
            first_sample += piece_length;
            unlimited.forget_sounds_ending_before(&project, sample_rate, first_sample);
            // One clip is kept while the pieces cross it; none at the first
            // clip's end (the second is not heard yet) or past the last one.
            let expected_kept = if first_sample == 32_000 || first_sample >= total_length {
                0
            } else {
                1
            };
            assert_eq!(
                unlimited.clip_sounds.len(),
                expected_kept,
                "after sample {first_sample}"
            );
        }
        assert_eq!(
            backend
                .decoded_sounds
                .load(std::sync::atomic::Ordering::SeqCst),
            2,
            "each clip is decoded once"
        );
    }

    #[test]
    fn past_the_end_is_silence_and_muted_tracks_are_silent() {
        let directory = tempfile::tempdir().unwrap();
        let backend = test_media_backend();
        let project = two_clip_project(&backend, directory.path());
        let mut mixer = TimelineSoundMixer::new();

        let after_the_end = mixer
            .mix_range(&project, &backend, 48_000 * 60, 1_000)
            .unwrap();
        assert!(
            after_the_end
                .interleaved_samples()
                .iter()
                .all(|&sample| sample == 0.0)
        );

        let mut session = EditSession::new(project).unwrap();
        let track_id = session.project().timeline().track_ids()[0];
        session
            .execute(kadr_core::commands::SetTrackMuted::new(track_id, true))
            .unwrap();
        let muted = mixer
            .mix_range(session.project(), &backend, 0, 48_000)
            .unwrap();
        assert!(
            muted
                .interleaved_samples()
                .iter()
                .all(|&sample| sample == 0.0)
        );
    }
}

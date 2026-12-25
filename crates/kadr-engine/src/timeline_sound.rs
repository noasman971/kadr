//! The mixed sound of a part of the timeline, for playback in an interface.
//!
//! The export mixes the whole timeline at once. Playback needs a few seconds at a
//! time, starting anywhere, again and again while the user plays, stops and edits.
//! [`TimelineSoundMixer`] mixes any range **exactly like the export** (same
//! recipe per clip: decoding, speed and sound effects; same sample positions,
//! same volumes and sound fades), and keeps the sound of recent clips so
//! playing again does not decode again.
//!
//! A long clip played as it is decoded is decoded in parts of a few seconds,
//! around what is asked: Play starts at once and the memory used does not grow
//! with the clip. The parts are cut so that they give the same samples as the
//! whole (`sound_parts.rs`), which every backend allows by placing any range
//! exactly.
//!
//! Any other clip's sound is made whole the first time it is heard: decoding a
//! range in the middle of it would restart the time-stretching filter at every
//! chunk and could click at the joins, and an echo or a reverb needs what came
//! before. When only a clip's effects change, its decoded sound is kept and
//! processed again: trying settings does not decode the file again.
//!
//! What will be heard next can be made ahead, without holding the mixer
//! meanwhile: ask [`TimelineSoundMixer::sounds_to_prepare`], make each still
//! missing ([`TimelineSoundMixer::still_to_prepare`], [`SoundToPrepare::make`])
//! and hand it back ([`TimelineSoundMixer::keep`]).

use std::sync::Arc;

use kadr_core::clip::Clip;
use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_core::timeline::Track;
use kadr_media::audio_buffer::{STEREO_CHANNEL_COUNT, sample_index_at};
use kadr_media::{AudioBuffer, MediaBackend, MediaError};

use crate::clip_sound::{ClipSoundRecipe, clip_sound_recipe};
use crate::export::audio_mixer::clip_gain;
use crate::sound_parts::{SoundPart, SoundParts, parts_of};

/// Minutes of decoded sound a mixer keeps: 230 MB on the computer, enough for
/// every clip of a typical short edit; 70 MB on a phone.
const MINUTES_KEPT: usize = if cfg!(target_os = "android") { 3 } else { 10 };
/// Samples per channel of decoded sound a mixer keeps, at 48 kHz.
const MAXIMUM_CACHED_SAMPLES_PER_CHANNEL: usize = 48_000 * 60 * MINUTES_KEPT;

/// The length of a long clip's parts for playback: short enough to be decoded
/// before the user notices, long enough to open the file rarely.
const PLAYBACK_PART_IN_SECONDS: u64 = 10;
/// The same for a caller that reads the timeline from start to end: nobody
/// waits for the first part, and opening the file costs more in a long one.
const START_TO_END_PART_IN_SECONDS: u64 = 60;

/// The sound of one clip or of a part of it, and the recipe that made it.
struct CachedClipSound {
    recipe: ClipSoundRecipe,
    /// The sound as decoded, before any processing (the same as `sound` when
    /// the recipe processes nothing).
    decoded: Arc<AudioBuffer>,
    /// The clip's sound.
    sound: Arc<AudioBuffer>,
    /// The mixer's request that used it last.
    last_used_by_request: u64,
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

/// A sound of the timeline to make before it is asked for
/// ([`TimelineSoundMixer::sounds_to_prepare`]).
#[derive(Debug, Clone)]
pub struct SoundToPrepare {
    recipe: ClipSoundRecipe,
    /// The decoded sound, when the mixer already keeps it for other effects.
    decoded: Option<Arc<AudioBuffer>>,
}

/// A sound made ahead, for [`TimelineSoundMixer::keep`].
pub struct PreparedSound {
    recipe: ClipSoundRecipe,
    decoded: Arc<AudioBuffer>,
    sound: Arc<AudioBuffer>,
}

impl SoundToPrepare {
    /// Whether both make the same sound.
    pub fn is_same_sound_as(&self, other: &Self) -> bool {
        self.recipe == other.recipe
    }

    /// How much of its file the sound is made from: making it takes time and memory
    /// in proportion. A few seconds for a part of a long clip, the clip's whole range
    /// when it is made whole.
    pub fn length_read(&self) -> TimeSpan {
        let decoding = &self.recipe.decoding;
        decoding
            .source_end
            .span_since(decoding.source_start)
            .unwrap_or(TimeSpan::ZERO)
    }

    /// Decodes the sound and processes it. Takes as long as the clip needs: no
    /// mixer is held meanwhile.
    ///
    /// # Errors
    ///
    /// Fails when the sound cannot be decoded.
    pub fn make(self, backend: &dyn MediaBackend) -> Result<PreparedSound, MediaError> {
        let decoded = match self.decoded {
            Some(decoded) => decoded,
            None => Arc::new(backend.decode_audio_segment(&self.recipe.decoding)?),
        };
        let sound = if self.recipe.processes_the_decoded_sound() {
            Arc::new(self.recipe.process(AudioBuffer::clone(&decoded)))
        } else {
            Arc::clone(&decoded)
        };
        Ok(PreparedSound {
            recipe: self.recipe,
            decoded,
            sound,
        })
    }
}

/// Mixes ranges of a project's sound, keeping recently decoded clips.
pub struct TimelineSoundMixer {
    /// Most recently used last.
    clip_sounds: Vec<CachedClipSound>,
    /// The most samples per channel kept, or `None` for no limit.
    maximum_cached_samples_per_channel: Option<usize>,
    /// How long the parts of a long clip are.
    part_length_in_seconds: u64,
    /// Counts the ranges mixed: what the last one needs is never forgotten for
    /// lack of room, or clips heard together would push each other out and be
    /// decoded again for every range.
    request_count: u64,
}

impl Default for TimelineSoundMixer {
    fn default() -> Self {
        Self {
            clip_sounds: Vec::new(),
            maximum_cached_samples_per_channel: Some(MAXIMUM_CACHED_SAMPLES_PER_CHANNEL),
            part_length_in_seconds: PLAYBACK_PART_IN_SECONDS,
            request_count: 0,
        }
    }
}

impl TimelineSoundMixer {
    /// A mixer with nothing decoded yet, keeping about ten minutes of sound
    /// (three on a phone), and always what the last range needed.
    pub fn new() -> Self {
        Self::default()
    }

    /// A mixer that keeps every sound it decodes until
    /// [`Self::forget_sounds_ending_before`] lets it go, for a caller that mixes
    /// a range once from start to end (speech recognition).
    pub fn without_cache_limit() -> Self {
        Self {
            maximum_cached_samples_per_channel: None,
            part_length_in_seconds: START_TO_END_PART_IN_SECONDS,
            ..Self::default()
        }
    }

    /// Forgets the decoded sound of `project` that is only heard before `sample`
    /// (at `sample_rate`, from the start of the timeline): a caller moving
    /// forward will not hear it again.
    pub fn forget_sounds_ending_before(
        &mut self,
        project: &Project,
        sample_rate: u32,
        sample: usize,
    ) {
        let mut still_heard: Vec<ClipSoundRecipe> = Vec::new();
        for clip in project.timeline().tracks().iter().flat_map(Track::clips) {
            let Some(recipe) = clip_sound_recipe(project, clip, sample_rate) else {
                continue;
            };
            let clip_first_sample = sample_index_at(clip.timeline_start, sample_rate);
            let first_sample_in_clip = sample.saturating_sub(clip_first_sample);
            let needed_parts = parts_of(recipe, self.part_length_in_seconds)
                .needed_between(first_sample_in_clip, usize::MAX);
            still_heard.extend(needed_parts.into_iter().map(|part| part.recipe));
        }
        self.clip_sounds
            .retain(|cached| still_heard.contains(&cached.recipe));
    }

    /// Forgets every decoded sound: the project is left.
    pub fn forget_every_sound(&mut self) {
        self.clip_sounds.clear();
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
        self.request_count += 1;
        let mut mix = AudioBuffer::silence(sample_rate, sample_count);
        let clips_heard = self.clips_heard(project, sample_rate, first_sample, sample_count);
        // Before anything is made: making a clip's sound must not push out the one
        // of a clip mixed after it, which would be made again a moment later.
        for heard in &clips_heard {
            let end_sample = heard.first_sample_in_clip + heard.sample_count;
            for part in heard
                .parts
                .needed_between(heard.first_sample_in_clip, end_sample)
            {
                self.mark_as_used(&part.recipe);
            }
        }
        for heard in clips_heard {
            let samples = self.clip_samples(
                backend,
                &heard.parts,
                heard.first_sample_in_clip,
                heard.sample_count,
            )?;
            let part = AudioBuffer::from_interleaved_stereo(sample_rate, samples);
            let gain = clip_gain(heard.clip, sample_rate);
            mix.mix_in(&part, heard.first_sample_in_mix, |sample_index| {
                gain(heard.first_sample_in_clip + sample_index)
            });
        }
        mix.clamp_to_full_scale();
        Ok(mix)
    }

    /// The sounds [`Self::mix_range`] would have to make for this range, those
    /// kept already left out: making them ahead, on another thread, lets the
    /// range be mixed at once.
    pub fn sounds_to_prepare(
        &self,
        project: &Project,
        first_sample: usize,
        sample_count: usize,
    ) -> Vec<SoundToPrepare> {
        let sample_rate = project.settings().audio_sample_rate_in_hertz;
        let mut missing: Vec<SoundToPrepare> = Vec::new();
        for heard in self.clips_heard(project, sample_rate, first_sample, sample_count) {
            let end_sample = heard.first_sample_in_clip + heard.sample_count;
            for part in heard
                .parts
                .heard_between(heard.first_sample_in_clip, end_sample)
            {
                if !missing.iter().any(|sound| sound.recipe == part.recipe) {
                    missing.extend(self.sound_to_prepare(part.recipe));
                }
            }
        }
        missing
    }

    /// `sound` if it is still to be made, or `None` once it is kept: a range mixed
    /// since [`Self::sounds_to_prepare`] gave it may have needed it.
    pub fn still_to_prepare(&self, sound: SoundToPrepare) -> Option<SoundToPrepare> {
        self.sound_to_prepare(sound.recipe)
    }

    /// Keeps a sound made ahead, as if a range had just used it.
    pub fn keep(&mut self, prepared: PreparedSound) {
        let PreparedSound {
            recipe,
            decoded,
            sound,
        } = prepared;
        // It takes the place of the same sound, and of the same decoded one with
        // the effects the clip had before (unless another clip plays it).
        let request_count = self.request_count;
        self.clip_sounds.retain(|cached| {
            cached.recipe != recipe
                && (cached.recipe.decoding != recipe.decoding
                    || cached.last_used_by_request == request_count)
        });
        self.clip_sounds.push(CachedClipSound {
            recipe,
            decoded,
            sound,
            last_used_by_request: self.request_count,
        });
        self.forget_oldest_sounds_beyond_the_limit();
    }

    /// The clips of `project` heard in `sample_count` samples from
    /// `first_sample`, and where.
    fn clips_heard<'project>(
        &self,
        project: &'project Project,
        sample_rate: u32,
        first_sample: usize,
        sample_count: usize,
    ) -> Vec<HeardClip<'project>> {
        let end_sample = first_sample + sample_count;
        let audible_clips = project
            .timeline()
            .tracks()
            .iter()
            .filter(|track| !track.is_muted)
            .flat_map(Track::clips);
        audible_clips
            .filter_map(|clip| {
                let recipe = clip_sound_recipe(project, clip, sample_rate)?;
                let clip_first_sample = sample_index_at(clip.timeline_start, sample_rate);
                let clip_end_sample = clip_first_sample + recipe.samples_per_channel();
                if clip_end_sample <= first_sample || clip_first_sample >= end_sample {
                    return None;
                }
                Some(HeardClip {
                    clip,
                    parts: parts_of(recipe, self.part_length_in_seconds),
                    first_sample_in_clip: first_sample.saturating_sub(clip_first_sample),
                    first_sample_in_mix: clip_first_sample.saturating_sub(first_sample),
                    sample_count: clip_end_sample.min(end_sample)
                        - clip_first_sample.max(first_sample),
                })
            })
            .collect()
    }

    /// `sample_count` interleaved stereo samples of a clip's sound from its
    /// sample `first_sample`, before its volume.
    fn clip_samples(
        &mut self,
        backend: &dyn MediaBackend,
        parts: &SoundParts,
        first_sample: usize,
        sample_count: usize,
    ) -> Result<Vec<f32>, MediaError> {
        let end_sample = first_sample + sample_count;
        let mut samples = Vec::with_capacity(sample_count * STEREO_CHANNEL_COUNT);
        for part in parts.heard_between(first_sample, end_sample) {
            let sound = self.clip_sound(backend, &part.recipe)?;
            let from = first_sample.max(part.first_sample);
            let until = end_sample.min(part.end_sample);
            let start_in_samples = samples.len();
            samples.extend_from_slice(
                sound.interleaved_range(
                    part.samples_before + from - part.first_sample,
                    until - from,
                ),
            );
            if let Some(before) = parts.part_before(&part)
                && from < before.end_sample + before.overlap_in_samples
                && let Some(sound_before) = self.kept_sound(&before.recipe)
            {
                fade_from_part_before(
                    &before,
                    &sound_before,
                    from,
                    &mut samples[start_in_samples..],
                );
            }
        }
        Ok(samples)
    }

    /// The sound made by `recipe`, made now if it is not kept already. When a
    /// kept sound was decoded the same way (only the effects differ), its decoded
    /// sound is processed again and replaces it.
    fn clip_sound(
        &mut self,
        backend: &dyn MediaBackend,
        recipe: &ClipSoundRecipe,
    ) -> Result<Arc<AudioBuffer>, MediaError> {
        if let Some(sound) = self.kept_sound(recipe) {
            return Ok(sound);
        }
        let prepared = self
            .sound_to_prepare(recipe.clone())
            .unwrap_or_else(|| SoundToPrepare {
                recipe: recipe.clone(),
                decoded: None,
            })
            .make(backend)?;
        let sound = Arc::clone(&prepared.sound);
        self.keep(prepared);
        Ok(sound)
    }

    /// The sound made by `recipe` if it is kept, marked most recently used.
    fn kept_sound(&mut self, recipe: &ClipSoundRecipe) -> Option<Arc<AudioBuffer>> {
        self.mark_as_used(recipe)
            .map(|cached| Arc::clone(&cached.sound))
    }

    /// Marks the sound made by `recipe`, if it is kept, as used by this request:
    /// it is not forgotten before the next one.
    fn mark_as_used(&mut self, recipe: &ClipSoundRecipe) -> Option<&CachedClipSound> {
        let position = self
            .clip_sounds
            .iter()
            .position(|cached| cached.recipe == *recipe)?;
        let mut cached = self.clip_sounds.remove(position);
        cached.last_used_by_request = self.request_count;
        self.clip_sounds.push(cached);
        self.clip_sounds.last()
    }

    /// What making the sound of `recipe` takes, or `None` when it is kept.
    fn sound_to_prepare(&self, recipe: ClipSoundRecipe) -> Option<SoundToPrepare> {
        if self
            .clip_sounds
            .iter()
            .any(|cached| cached.recipe == recipe)
        {
            return None;
        }
        let decoded = self
            .clip_sounds
            .iter()
            .find(|cached| cached.recipe.decoding == recipe.decoding)
            .map(|cached| Arc::clone(&cached.decoded));
        Some(SoundToPrepare { recipe, decoded })
    }

    /// Drops the least recently used sounds until the cache fits its limit
    /// (those of the last range mixed are always kept).
    fn forget_oldest_sounds_beyond_the_limit(&mut self) {
        let Some(maximum_sample_count) = self.maximum_cached_samples_per_channel else {
            return;
        };
        let mut cached_sample_count: usize = self
            .clip_sounds
            .iter()
            .map(CachedClipSound::kept_samples_per_channel)
            .sum();
        while cached_sample_count > maximum_sample_count
            && let Some(oldest) = self.clip_sounds.first()
            && oldest.last_used_by_request != self.request_count
        {
            cached_sample_count -= oldest.kept_samples_per_channel();
            self.clip_sounds.remove(0);
        }
    }
}

/// A clip heard in a range being mixed.
struct HeardClip<'project> {
    clip: &'project Clip,
    parts: SoundParts,
    /// The clip's first sample heard.
    first_sample_in_clip: usize,
    /// Where it goes in the range.
    first_sample_in_mix: usize,
    sample_count: usize,
}

/// Fades from the end of the part `before` into `samples`, which start at the
/// clip's sample `first_sample`: over the overlap of the two parts, the sound
/// goes evenly from one to the other. Where they are equal, as they are when the
/// decoder gives the same samples wherever it starts, nothing changes.
fn fade_from_part_before(
    before: &SoundPart,
    sound_before: &AudioBuffer,
    first_sample: usize,
    samples: &mut [f32],
) {
    let overlap_end = before.end_sample + before.overlap_in_samples;
    let ending = sound_before.interleaved_range(
        before.samples_before + first_sample - before.first_sample,
        overlap_end - first_sample,
    );
    let first_step = first_sample - before.end_sample;
    let (samples, _) = samples.as_chunks_mut::<STEREO_CHANNEL_COUNT>();
    let (ending, _) = ending.as_chunks::<STEREO_CHANNEL_COUNT>();
    for (index, (sample_pair, ending_pair)) in samples.iter_mut().zip(ending).enumerate() {
        let share = (first_step + index + 1) as f32 / (before.overlap_in_samples + 1) as f32;
        for (sample, ending_sample) in sample_pair.iter_mut().zip(ending_pair) {
            *sample = ending_sample + (*sample - ending_sample) * share;
        }
    }
}

#[cfg(test)]
mod long_clip_tests;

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

//! Mixing the sound of the whole timeline, while the export goes on.
//!
//! Every audible clip (on a track that is not muted) has its sound made from
//! its [`ClipSoundRecipe`] (its range decoded, retimed as it plays: backwards,
//! along a speed curve or like a tape, at exactly the clip's length, then its
//! sound effects), then added into the stereo mix at the clip's position with
//! the clip's volume (animated if it has keyframes) and its sound fades. The
//! preview's mixer ([`crate::timeline_sound::TimelineSoundMixer`]) uses the same
//! recipes and gain.
//!
//! A few threads make the clips' sounds ahead, in the order of the timeline, and
//! [`TimelineSound::take_until`] mixes them a second at a time, waiting only for
//! the clips it needs (decision record 0075). The clips are added in the order
//! of their tracks, sample by sample: the sums, and so the sound, are the same
//! to the bit however the threads run. A clip's sound is always decoded whole:
//! an AAC file read in parts does not give exactly the same samples.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use kadr_core::clip::Clip;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_media::audio_buffer::{STEREO_CHANNEL_COUNT, sample_index_at, span_of_sample_count};
use kadr_media::{AudioBuffer, MediaBackend, MediaError};

use super::{ExportCancellation, ExportError};
use crate::clip_sound::{ClipSoundRecipe, clip_sound_recipe};

/// The most clips whose sound is made at once.
const MOST_SOUNDS_MADE_AT_ONCE: usize = if cfg!(target_os = "android") { 2 } else { 4 };

/// How far ahead of the mix the clips' sounds are made, in samples per channel.
#[derive(Clone, Copy)]
struct Lookahead {
    /// How long the sounds made and not mixed yet may last together.
    longest_sound_ahead: usize,
    /// A clip starting at most this long after what the mix waits for has its
    /// sound made whatever is ahead already: a long clip would otherwise only be
    /// decoded once the export stands still.
    needed_soon: usize,
}

impl Lookahead {
    /// Five minutes of sound on a computer (115 MB), one on a phone.
    fn at_rate(sample_rate: u32) -> Self {
        let minute = 60 * sample_rate as usize;
        Self {
            longest_sound_ahead: if cfg!(target_os = "android") {
                minute
            } else {
                5 * minute
            },
            needed_soon: minute,
        }
    }
}

/// How often a wait for a clip's sound looks at the cancellation.
const CANCELLATION_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// A clip that is heard.
struct HeardClip<'project> {
    clip: &'project Clip,
    recipe: ClipSoundRecipe,
    /// The sample of the timeline it starts at.
    first_sample: usize,
}

impl HeardClip<'_> {
    fn end_sample(&self) -> usize {
        self.first_sample + self.recipe.samples_per_channel()
    }
}

/// The clips heard in `project`, in the order they are added to the mix.
fn heard_clips(project: &Project) -> Vec<HeardClip<'_>> {
    let sample_rate = project.settings().audio_sample_rate_in_hertz;
    project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| !track.is_muted)
        .flat_map(|track| track.clips())
        .filter_map(|clip| {
            Some(HeardClip {
                clip,
                recipe: clip_sound_recipe(project, clip, sample_rate)?,
                first_sample: sample_index_at(clip.timeline_start, sample_rate),
            })
        })
        .collect()
}

/// Where the sound of a clip is.
#[derive(Clone)]
enum ClipSound {
    /// Not made yet, or being made.
    ToCome,
    Ready(Arc<AudioBuffer>),
    /// Mixed to its end, and forgotten.
    Mixed,
}

/// What the threads that make the sounds and the one that mixes them share.
struct Workshop<'project> {
    /// In the order they are mixed.
    clips: Vec<HeardClip<'project>>,
    /// The numbers of the clips in the order they start on the timeline, which
    /// is the order their sounds are made in.
    order_of_making: Vec<usize>,
    lookahead: Lookahead,
    state: Mutex<WorkshopState>,
    /// Told of every change of `state`.
    has_changed: Condvar,
}

struct WorkshopState {
    /// The sound of each clip.
    sounds: Vec<ClipSound>,
    /// How many clips of `order_of_making` were started.
    started_clip_count: usize,
    /// How many samples (per channel) the sounds started and not mixed yet last.
    samples_ahead: usize,
    /// The mix waits for the clips that start before this sample.
    needed_until_sample: usize,
    /// The first sound that could not be made.
    failure: Option<MediaError>,
    has_stopped: bool,
}

impl<'project> Workshop<'project> {
    fn new(clips: Vec<HeardClip<'project>>, lookahead: Lookahead) -> Self {
        let mut order_of_making: Vec<usize> = (0..clips.len()).collect();
        order_of_making.sort_by_key(|&index| clips[index].first_sample);
        Self {
            state: Mutex::new(WorkshopState {
                sounds: vec![ClipSound::ToCome; clips.len()],
                started_clip_count: 0,
                samples_ahead: 0,
                needed_until_sample: 0,
                failure: None,
                has_stopped: false,
            }),
            has_changed: Condvar::new(),
            clips,
            order_of_making,
            lookahead,
        }
    }

    /// The state. A thread that panicked holding it left it whole: every change
    /// is a plain assignment.
    fn state(&self) -> MutexGuard<'_, WorkshopState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes sounds until none is left to make or the mix stops: the work of one
    /// thread.
    fn make_sounds(&self, backend: &dyn MediaBackend) {
        // A sound that panics must not leave the mix waiting for it.
        let _stop_on_panic = StopWhenDropped {
            workshop: self,
            only_on_panic: true,
        };
        while let Some(clip_index) = self.start_next_clip() {
            let made = self.clips[clip_index].recipe.render(backend);
            let mut state = self.state();
            match made {
                Ok(sound) => state.sounds[clip_index] = ClipSound::Ready(Arc::new(sound)),
                Err(error) => {
                    state.failure.get_or_insert(error);
                    state.has_stopped = true;
                }
            }
            drop(state);
            self.has_changed.notify_all();
        }
    }

    /// The next clip to make the sound of, once there is room for it or the mix
    /// waits for it; `None` when there is nothing more to do.
    fn start_next_clip(&self) -> Option<usize> {
        let mut state = self.state();
        loop {
            if state.has_stopped {
                return None;
            }
            let &clip_index = self.order_of_making.get(state.started_clip_count)?;
            let clip = &self.clips[clip_index];
            let length = clip.recipe.samples_per_channel();
            if clip.first_sample < state.needed_until_sample + self.lookahead.needed_soon
                || state.samples_ahead + length <= self.lookahead.longest_sound_ahead
            {
                state.started_clip_count += 1;
                state.samples_ahead += length;
                return Some(clip_index);
            }
            state = self
                .has_changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Lets the threads end after the sounds they are making.
    fn stop(&self) {
        self.state().has_stopped = true;
        self.has_changed.notify_all();
    }

    /// The sounds of `clips_needed`, waited for. All the clips that start before
    /// `needed_until_sample` are among them, or already mixed.
    fn wait_for(
        &self,
        clips_needed: &[usize],
        needed_until_sample: usize,
        cancellation: &ExportCancellation,
    ) -> Result<Vec<Arc<AudioBuffer>>, ExportError> {
        let mut state = self.state();
        state.needed_until_sample = needed_until_sample;
        self.has_changed.notify_all();
        loop {
            if let Some(error) = state.failure.take() {
                return Err(error.into());
            }
            if cancellation.is_cancelled() {
                return Err(ExportError::Cancelled);
            }
            let ready: Vec<Arc<AudioBuffer>> = clips_needed
                .iter()
                .filter_map(|&index| match &state.sounds[index] {
                    ClipSound::Ready(sound) => Some(Arc::clone(sound)),
                    ClipSound::ToCome | ClipSound::Mixed => None,
                })
                .collect();
            if ready.len() == clips_needed.len() {
                return Ok(ready);
            }
            if state.has_stopped {
                // A thread panicked: its panic goes on where it is joined.
                return Err(ExportError::Cancelled);
            }
            (state, _) = self
                .has_changed
                .wait_timeout(state, CANCELLATION_CHECK_INTERVAL)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Forgets the sound of a clip mixed to its end, which makes room for others.
    fn forget(&self, clip_index: usize) {
        let mut state = self.state();
        state.sounds[clip_index] = ClipSound::Mixed;
        state.samples_ahead -= self.clips[clip_index].recipe.samples_per_channel();
        drop(state);
        self.has_changed.notify_all();
    }
}

/// Stops the workshop when a thread is done with it, however it ends, or only
/// when it panics.
struct StopWhenDropped<'workshop, 'project> {
    workshop: &'workshop Workshop<'project>,
    only_on_panic: bool,
}

impl Drop for StopWhenDropped<'_, '_> {
    fn drop(&mut self) {
        if !self.only_on_panic || thread::panicking() {
            self.workshop.stop();
        }
    }
}

/// The mixed sound of a timeline, taken in order from its start.
pub(crate) struct TimelineSound<'workshop, 'project> {
    workshop: &'workshop Workshop<'project>,
    cancellation: &'workshop ExportCancellation,
    sample_rate: u32,
    /// The length of the timeline.
    samples_per_channel: usize,
    /// The samples (interleaved) mixed and not taken yet.
    mixed: VecDeque<f32>,
    /// How many samples (per channel) were mixed since the start.
    mixed_until_sample: usize,
}

impl TimelineSound<'_, '_> {
    /// The samples from the last one taken to `end_sample`, or to the end of the
    /// timeline if it comes first.
    ///
    /// # Errors
    ///
    /// Fails when a clip's sound cannot be made, or when the export is cancelled.
    pub(crate) fn take_until(&mut self, end_sample: usize) -> Result<AudioBuffer, ExportError> {
        let end_sample = end_sample.min(self.samples_per_channel);
        while self.mixed_until_sample < end_sample {
            self.mix_next_second()?;
        }
        let first_sample = self.mixed_until_sample - self.mixed.len() / STEREO_CHANNEL_COUNT;
        let taken_length = end_sample.saturating_sub(first_sample) * STEREO_CHANNEL_COUNT;
        let samples = self.mixed.drain(..taken_length).collect();
        Ok(AudioBuffer::from_interleaved_stereo(
            self.sample_rate,
            samples,
        ))
    }

    fn mix_next_second(&mut self) -> Result<(), ExportError> {
        let first_sample = self.mixed_until_sample;
        let end_sample =
            (first_sample + self.sample_rate.max(1) as usize).min(self.samples_per_channel);
        let clips = &self.workshop.clips;
        let clips_needed: Vec<usize> = (0..clips.len())
            .filter(|&index| {
                clips[index].first_sample < end_sample && first_sample < clips[index].end_sample()
            })
            .collect();
        let sounds = self
            .workshop
            .wait_for(&clips_needed, end_sample, self.cancellation)?;
        let mut mix = vec![0.0; (end_sample - first_sample) * STEREO_CHANNEL_COUNT];
        for (&index, sound) in clips_needed.iter().zip(sounds) {
            add_clip_sound(
                &mut mix,
                first_sample,
                &clips[index],
                &sound,
                self.sample_rate,
            );
            drop(sound);
            if clips[index].end_sample() <= end_sample {
                self.workshop.forget(index);
            }
        }
        // Kept between −1 and 1, to avoid wrap-around noise when encoding.
        self.mixed
            .extend(mix.iter().map(|sample| sample.clamp(-1.0, 1.0)));
        self.mixed_until_sample = end_sample;
        Ok(())
    }
}

/// Adds the part of a clip's sound that plays during `mix` (interleaved, from
/// sample `first_sample` of the timeline) with its (possibly animated) volume.
fn add_clip_sound(
    mix: &mut [f32],
    first_sample: usize,
    heard_clip: &HeardClip<'_>,
    sound: &AudioBuffer,
    sample_rate: u32,
) {
    if sound.sample_rate_in_hertz() != sample_rate {
        return;
    }
    let gain = clip_gain(heard_clip.clip, sample_rate);
    let clip_start = heard_clip.first_sample;
    // Where the mix starts in the clip, and the clip in the mix: one is zero.
    let first_clip_sample = first_sample.saturating_sub(clip_start);
    let first_mix_sample = clip_start.saturating_sub(first_sample);
    let (mix_frames, _) = mix.as_chunks_mut::<STEREO_CHANNEL_COUNT>();
    let (sound_frames, _) = sound
        .interleaved_samples()
        .as_chunks::<STEREO_CHANNEL_COUNT>();
    let frames = mix_frames
        .iter_mut()
        .skip(first_mix_sample)
        .zip(sound_frames.iter().skip(first_clip_sample));
    for (offset, (mixed, samples)) in frames.enumerate() {
        let gain = gain(first_clip_sample + offset);
        for (mixed, sample) in mixed.iter_mut().zip(samples) {
            *mixed += sample * gain;
        }
    }
}

/// Mixes the timeline's sound while `use_sound` takes it. Its threads have ended
/// when this returns.
///
/// # Errors
///
/// The errors of `use_sound`, and at once those of a file that cannot be opened:
/// better before the export than at the clip's turn.
pub(crate) fn with_timeline_sound<Answer>(
    project: &Project,
    backend: &dyn MediaBackend,
    cancellation: &ExportCancellation,
    use_sound: impl FnOnce(&mut TimelineSound<'_, '_>) -> Result<Answer, ExportError>,
) -> Result<Answer, ExportError> {
    let lookahead = Lookahead::at_rate(project.settings().audio_sample_rate_in_hertz);
    with_sound_made_ahead(project, backend, cancellation, lookahead, use_sound)
}

fn with_sound_made_ahead<Answer>(
    project: &Project,
    backend: &dyn MediaBackend,
    cancellation: &ExportCancellation,
    lookahead: Lookahead,
    use_sound: impl FnOnce(&mut TimelineSound<'_, '_>) -> Result<Answer, ExportError>,
) -> Result<Answer, ExportError> {
    let sample_rate = project.settings().audio_sample_rate_in_hertz;
    let timeline_end = Timestamp::ZERO + project.timeline().duration();
    let workshop = Workshop::new(heard_clips(project), lookahead);
    refuse_missing_files(&workshop.clips, backend)?;
    let thread_count = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MOST_SOUNDS_MADE_AT_ONCE)
        .min(workshop.clips.len());
    thread::scope(|scope| {
        let _stop_at_the_end = StopWhenDropped {
            workshop: &workshop,
            only_on_panic: false,
        };
        for _ in 0..thread_count {
            scope.spawn(|| workshop.make_sounds(backend));
        }
        use_sound(&mut TimelineSound {
            workshop: &workshop,
            cancellation,
            sample_rate,
            samples_per_channel: sample_index_at(timeline_end, sample_rate),
            mixed: VecDeque::new(),
            mixed_until_sample: 0,
        })
    })
}

/// Fails as the export would at the clip's turn when a file is not there.
fn refuse_missing_files(
    clips: &[HeardClip<'_>],
    backend: &dyn MediaBackend,
) -> Result<(), MediaError> {
    let mut files_seen = HashSet::new();
    for clip in clips {
        let file_path = &clip.recipe.decoding.file_path;
        if files_seen.insert(file_path) && !file_path.exists() {
            clip.recipe.render(backend)?;
        }
    }
    Ok(())
}

/// The clip's gain at each of its samples (sample 0 is the clip's start): its
/// volume, animated or not, times its sound fades.
pub(crate) fn clip_gain(clip: &Clip, sample_rate: u32) -> impl Fn(usize) -> f32 + '_ {
    let volume = &clip.volume_multiplier;
    let is_animated = volume.is_animated();
    let constant_volume = volume.constant_value;
    let fades = clip.sound_fades.gain_curve(clip.timeline_duration());
    let has_fades = !fades.is_flat();
    let sample_rate_in_hertz = f64::from(sample_rate);
    move |sample_index| {
        let volume_gain = if is_animated {
            volume.value_at(span_of_sample_count(sample_index, sample_rate))
        } else {
            constant_volume
        };
        if has_fades {
            volume_gain * fades.gain_at_seconds(sample_index as f64 / sample_rate_in_hertz)
        } else {
            volume_gain
        }
    }
}

/// The mixed sound of the whole timeline, for the tests that compare it with
/// another way of making it.
#[cfg(test)]
pub(crate) fn mix_timeline_sound(
    project: &Project,
    backend: &dyn MediaBackend,
    cancellation: &ExportCancellation,
) -> Result<AudioBuffer, ExportError> {
    with_timeline_sound(project, backend, cancellation, |sound| {
        sound.take_until(usize::MAX)
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use kadr_core::animation::{Interpolation, Keyframe};
    use kadr_core::clip::AnimatableProperty;
    use kadr_core::commands::{
        AddClip, AddTrack, CreatedObjectsExt, ImportMedia, SetKeyframe, SetSoundFades,
        TrackPosition,
    };
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::sound_fades::SoundFades;
    use kadr_core::time::TimeSpan;
    use kadr_core::timeline::TrackKind;
    use kadr_media::{AudioSegmentRequest, ExportSink, ExportSinkSettings, VideoFrameSource};

    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    /// Sounds of noise, each file its own, made at once or after a moment.
    #[derive(Default)]
    struct NoiseFiles {
        /// The file that cannot be read.
        damaged: Option<&'static str>,
        /// The file whose decoder panics.
        panicking: Option<&'static str>,
        being_decoded: AtomicUsize,
        most_decoded_at_once: AtomicUsize,
        decoded: AtomicUsize,
    }

    /// A repeatable value between −1 and 1 for a sample of a file.
    fn noise_at(file_path: &Path, sample: usize) -> f32 {
        let name = file_path.file_name().unwrap().as_encoded_bytes();
        let name = u64::from(name[0]) * 1_000 + name.len() as u64;
        let mixed = (sample as u64 + name * 7_919).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        ((mixed >> 40) as f32 / 8_388_608.0) - 1.0
    }

    impl MediaBackend for NoiseFiles {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("the project is described by hand")
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sound only")
        }

        fn decode_audio_segment(
            &self,
            request: &AudioSegmentRequest,
        ) -> Result<AudioBuffer, MediaError> {
            let being_decoded = self.being_decoded.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_decoded_at_once
                .fetch_max(being_decoded, Ordering::SeqCst);
            let number = self.decoded.fetch_add(1, Ordering::SeqCst);
            // The first ones take longer: they end after those started later.
            thread::sleep(Duration::from_millis([20, 10, 5, 0][number % 4]));
            self.being_decoded.fetch_sub(1, Ordering::SeqCst);
            let is =
                |name: Option<&str>| name.is_some_and(|name| request.file_path.ends_with(name));
            assert!(!is(self.panicking), "this decoder panics");
            if is(self.damaged) {
                return Err(MediaError::DecodingFailed {
                    file_path: request.file_path.clone(),
                    reason: "damaged".to_string(),
                });
            }
            let first_sample = sample_index_at(request.source_start, SAMPLE_RATE);
            let samples = (0..request.output_samples_per_channel * STEREO_CHANNEL_COUNT)
                .map(|index| {
                    noise_at(
                        &request.file_path,
                        first_sample * STEREO_CHANNEL_COUNT + index,
                    )
                })
                .collect();
            Ok(AudioBuffer::from_interleaved_stereo(SAMPLE_RATE, samples))
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    /// A clip of `file`: the track it is on, its start and its length, in
    /// milliseconds.
    type SoundOnTrack = (&'static str, usize, u64, u64);

    fn milliseconds(count: u64) -> Timestamp {
        Timestamp::ZERO + TimeSpan::from_milliseconds(count)
    }

    /// `sounds` on audio tracks. The files are only named: none is on the disk,
    /// except to [`NoiseFiles`].
    fn project_playing(sounds: &[SoundOnTrack]) -> EditSession {
        project_playing_files_of(Path::new(""), sounds)
    }

    /// `sounds` on audio tracks, their files on the disk: they are only found
    /// damaged when they are decoded.
    fn project_with_files_in(folder: &Path, sounds: &[SoundOnTrack]) -> EditSession {
        for (file, ..) in sounds {
            std::fs::write(folder.join(file), b"sound").unwrap();
        }
        project_playing_files_of(folder, sounds)
    }

    fn project_playing_files_of(folder: &Path, sounds: &[SoundOnTrack]) -> EditSession {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_count = sounds.iter().map(|sound| sound.1 + 1).max().unwrap_or(0);
        let tracks: Vec<_> = (0..track_count)
            .map(|_| {
                session
                    .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
                    .unwrap()
                    .first_track_id()
                    .unwrap()
            })
            .collect();
        for &(file, track, start, length) in sounds {
            let media_id = session
                .execute(ImportMedia::new(MediaAssetDescription {
                    file_path: folder.join(file),
                    display_name: file.to_string(),
                    kind: MediaKind::Audio,
                    duration: Some(TimeSpan::from_whole_seconds(1_000)),
                    picture_size: None,
                    frame_rate: None,
                    audio_format: Some(AudioFormat {
                        sample_rate_in_hertz: SAMPLE_RATE,
                        channel_count: 2,
                    }),
                }))
                .unwrap()
                .first_media_asset_id()
                .unwrap();
            session
                .execute(AddClip::media(
                    tracks[track],
                    media_id,
                    milliseconds(start / 3),
                    milliseconds(start / 3 + length),
                    milliseconds(start),
                ))
                .unwrap();
        }
        session
    }

    /// The mix as it was made by one thread, clip after clip, into one buffer:
    /// what the streamed one must give, to the bit.
    fn mixed_clip_after_clip(project: &Project, backend: &dyn MediaBackend) -> AudioBuffer {
        let timeline_end = Timestamp::ZERO + project.timeline().duration();
        let mut mix = AudioBuffer::silence(SAMPLE_RATE, sample_index_at(timeline_end, SAMPLE_RATE));
        for track in project.timeline().tracks() {
            for clip in track.clips().iter().filter(|_| !track.is_muted) {
                let recipe = clip_sound_recipe(project, clip, SAMPLE_RATE).unwrap();
                mix.mix_in(
                    &recipe.render(backend).unwrap(),
                    sample_index_at(clip.timeline_start, SAMPLE_RATE),
                    clip_gain(clip, SAMPLE_RATE),
                );
            }
        }
        mix.clamp_to_full_scale();
        mix
    }

    fn bits_of(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    /// Clips over each other on three tracks, one across several seconds, some
    /// ending within a sample of the next one, and a hole.
    const OVERLAPPING_SOUNDS: [SoundOnTrack; 9] = [
        ("a.wav", 0, 0, 2_345),
        ("b.wav", 0, 2_345, 1_001),
        ("c.wav", 0, 3_400, 77),
        ("d.wav", 1, 500, 6_010),
        ("e.wav", 1, 6_510, 3),
        ("f.wav", 1, 9_999, 1_250),
        ("a.wav", 2, 1_000, 1_000),
        ("g.wav", 2, 2_000, 1_000),
        ("h.wav", 2, 3_000, 4_321),
    ];

    #[test]
    fn the_sound_mixed_as_it_is_taken_is_the_same_to_the_bit() {
        let mut session = project_playing(&OVERLAPPING_SOUNDS);
        let clip_ids = session.project().timeline().clip_ids();
        session
            .execute(SetSoundFades::new(
                clip_ids[3],
                SoundFades {
                    fade_in: TimeSpan::from_milliseconds(700),
                    fade_out: TimeSpan::from_milliseconds(1_300),
                },
            ))
            .unwrap();
        for (time, volume) in [(100, 0.2), (3_000, 1.7)] {
            session
                .execute(SetKeyframe::new(
                    clip_ids[8],
                    AnimatableProperty::Volume,
                    Keyframe {
                        time_offset: TimeSpan::from_milliseconds(time),
                        value: volume,
                        interpolation_to_next: Interpolation::Linear,
                    },
                ))
                .unwrap();
        }
        let project = session.project();
        let backend = NoiseFiles::default();
        let expected = mixed_clip_after_clip(project, &backend);

        // Taken a video frame at a time, in uneven pieces, and at once.
        for piece in [1_600, 1, 47_999, 48_001, usize::MAX / 4] {
            // One sample at a time takes too long over the whole timeline.
            let end = if piece == 1 {
                3_000
            } else {
                expected.samples_per_channel()
            };
            let taken =
                with_timeline_sound(project, &backend, &ExportCancellation::new(), |sound| {
                    let mut taken = Vec::new();
                    let mut sample = 0;
                    while sample < end {
                        sample = sample.saturating_add(piece).min(end);
                        taken.extend_from_slice(sound.take_until(sample)?.interleaved_samples());
                    }
                    Ok(taken)
                })
                .unwrap();
            assert!(
                bits_of(&taken) == bits_of(expected.interleaved_range(0, end)),
                "{piece} samples at a time"
            );
        }
        assert!(backend.most_decoded_at_once.load(Ordering::SeqCst) <= MOST_SOUNDS_MADE_AT_ONCE);
    }

    #[test]
    fn nothing_more_is_taken_past_the_end() {
        let session = project_playing(&[("a.wav", 0, 0, 100)]);
        let backend = NoiseFiles::default();
        with_timeline_sound(
            session.project(),
            &backend,
            &ExportCancellation::new(),
            |sound| {
                assert_eq!(sound.take_until(10_000)?.samples_per_channel(), 4_800);
                assert_eq!(sound.take_until(20_000)?.samples_per_channel(), 0);
                Ok(())
            },
        )
        .unwrap();
    }

    #[test]
    fn a_file_that_is_not_there_fails_before_the_sound_is_used() {
        let mut sounds = OVERLAPPING_SOUNDS.to_vec();
        sounds.push(("gone.wav", 0, 900_000, 1_000));
        let session = project_playing(&sounds);
        let backend = NoiseFiles {
            damaged: Some("gone.wav"),
            ..NoiseFiles::default()
        };
        let result = with_timeline_sound(
            session.project(),
            &backend,
            &ExportCancellation::new(),
            |_| -> Result<(), ExportError> { panic!("the export must not start") },
        );
        assert!(result.unwrap_err().to_string().contains("gone.wav"));
    }

    #[test]
    fn a_sound_that_cannot_be_decoded_stops_the_mix() {
        let folder = tempfile::tempdir().unwrap();
        let session = project_with_files_in(folder.path(), &OVERLAPPING_SOUNDS);
        let backend = NoiseFiles {
            damaged: Some("h.wav"),
            ..NoiseFiles::default()
        };
        let error = mix_timeline_sound(session.project(), &backend, &ExportCancellation::new())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("h.wav") && error.contains("damaged"),
            "{error}"
        );
    }

    #[test]
    fn a_decoder_that_panics_does_not_leave_the_mix_waiting() {
        let folder = tempfile::tempdir().unwrap();
        let session = project_with_files_in(folder.path(), &OVERLAPPING_SOUNDS);
        let backend = NoiseFiles {
            panicking: Some("h.wav"),
            ..NoiseFiles::default()
        };
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            mix_timeline_sound(session.project(), &backend, &ExportCancellation::new())
        }));
        assert!(panic.is_err());
    }

    #[test]
    fn a_cancelled_mix_stops_and_starts_no_other_sound() {
        let folder = tempfile::tempdir().unwrap();
        let sounds: Vec<SoundOnTrack> = (0..200)
            .map(|index| ("a.wav", 0, index * 400, 400))
            .collect();
        let session = project_with_files_in(folder.path(), &sounds);
        let backend = NoiseFiles::default();
        let cancellation = ExportCancellation::new();
        let result = with_timeline_sound(session.project(), &backend, &cancellation, |sound| {
            sound.take_until(1_000)?;
            cancellation.cancel();
            sound.take_until(usize::MAX)
        });
        assert!(matches!(result, Err(ExportError::Cancelled)));
        assert!(backend.decoded.load(Ordering::SeqCst) < sounds.len());
        assert_eq!(backend.being_decoded.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn sounds_far_ahead_wait_for_their_turn() {
        let sounds: Vec<SoundOnTrack> = (0..10)
            .map(|index| ("a.wav", 0, index * 100, 100))
            .collect();
        let session = project_playing(&sounds);
        // Room for three sounds, or two after what the mix waits for.
        let lookahead = Lookahead {
            longest_sound_ahead: 3 * 4_800,
            needed_soon: 2 * 4_800,
        };
        let workshop = Workshop::new(heard_clips(session.project()), lookahead);
        let start_all_there_is_room_for = || {
            let mut started = Vec::new();
            loop {
                let state = workshop.state();
                let next = state.started_clip_count;
                let has_room = state.samples_ahead + 4_800 <= lookahead.longest_sound_ahead
                    || next * 4_800 < state.needed_until_sample + lookahead.needed_soon;
                drop(state);
                if next == sounds.len() || !has_room {
                    return started;
                }
                started.extend(workshop.start_next_clip());
            }
        };
        assert_eq!(start_all_there_is_room_for(), [0, 1, 2]);
        workshop.state().needed_until_sample = 3 * 4_800;
        assert_eq!(start_all_there_is_room_for(), [3, 4]);
        workshop.forget(0);
        workshop.forget(1);
        assert!(start_all_there_is_room_for().is_empty());
        workshop.forget(2);
        assert_eq!(start_all_there_is_room_for(), [5]);
    }

    #[test]
    fn a_mix_with_nothing_ahead_still_ends() {
        let session = project_playing(&OVERLAPPING_SOUNDS);
        let backend = NoiseFiles::default();
        let nothing_ahead = Lookahead {
            longest_sound_ahead: 0,
            needed_soon: 0,
        };
        let taken = with_sound_made_ahead(
            session.project(),
            &backend,
            &ExportCancellation::new(),
            nothing_ahead,
            |sound| sound.take_until(usize::MAX),
        )
        .unwrap();
        let expected = mixed_clip_after_clip(session.project(), &backend);
        assert!(bits_of(taken.interleaved_samples()) == bits_of(expected.interleaved_samples()));
    }
}

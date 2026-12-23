//! The open project's sound while it plays (decision records 0022 and 0049).
//!
//! A front end plays the edit with the sound as its clock: it asks for the
//! timeline's sound a second at a time, a little ahead, and plays each piece
//! at an exact moment. Both apps answer those requests here, with the engine's
//! [`TimelineSoundMixer`], which mixes any range exactly as the export does
//! (each clip's decoding, speed and sound effects, its volume and fades) and
//! keeps recently decoded sound, so playing again does not decode again.
//!
//! A long clip is decoded in parts of a few seconds, around what is asked. Once
//! a request is answered, [`PlaybackSound::prepare_after`] makes what will be
//! heard next (the clip's next part, the next clip) without holding up the
//! requests that come meanwhile.
//!
//! An app that opens one project after the other keeps its [`PlaybackSound`] in
//! an [`OpenProjectSound`], which gives each project its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};

use kadr_core::project::Project;
use kadr_engine::timeline_sound::{SoundToPrepare, TimelineSoundMixer};
use kadr_media::MediaBackend;

use crate::binary_messages::encode_sound;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::lock_shared;

/// The most samples per channel one request is answered with: thirty seconds
/// at 48 kHz. Playback asks for a second at a time.
pub const LONGEST_SOUND_REQUEST_IN_SAMPLES: u32 = 48_000 * 30;

/// How far past a request [`PlaybackSound::prepare_after`] looks: long enough
/// for a phone to decode a clip's next part meanwhile.
const SECONDS_PREPARED_AHEAD: usize = 5;

/// Mixes ranges of the open project's sound, keeping decoded clips between
/// requests. Shared by the requests of one app, which take turns.
#[derive(Default)]
pub struct PlaybackSound {
    mixer: Mutex<TimelineSoundMixer>,
    /// Held while sounds are made ahead, one after the other.
    preparing: Mutex<()>,
    /// The one being made: a request that needs it waits for it instead of
    /// making it too.
    being_made: Mutex<Option<SoundToPrepare>>,
    /// Told when `being_made` changes.
    one_was_made: Condvar,
    /// Whether nothing more is to be made ahead: another one took its place.
    is_left: AtomicBool,
}

/// The sound of the open project, in an app that opens one after the other.
///
/// Leaving a project puts a new [`PlaybackSound`] in the place of its own, rather
/// than emptying it: nobody waits for the sound it may be decoding, and what is
/// made ahead for it, too late, neither fills the next one's memory nor takes its
/// turn. The old one's memory is freed with the last request that uses it.
#[derive(Default)]
pub struct OpenProjectSound {
    current: Mutex<Arc<PlaybackSound>>,
}

impl OpenProjectSound {
    /// The open project's sound. Taken together with the project: later, another
    /// one may be open.
    pub fn current(&self) -> Arc<PlaybackSound> {
        Arc::clone(&lock_shared(&self.current))
    }

    /// Forgets the sounds decoded, tens of megabytes, and makes no more of them
    /// ahead: the project is left, or an export needs the room. Never waits.
    pub fn forget_every_sound(&self) {
        let left = std::mem::take(&mut *lock_shared(&self.current));
        left.is_left.store(true, Ordering::SeqCst);
    }
}

/// Says that a sound is being made, until dropped: nobody waits for ever, even
/// after a panic.
struct BeingMade<'sound>(&'sound PlaybackSound);

impl<'sound> BeingMade<'sound> {
    fn start(playback_sound: &'sound PlaybackSound, sound: SoundToPrepare) -> Self {
        *lock_shared(&playback_sound.being_made) = Some(sound);
        Self(playback_sound)
    }
}

impl Drop for BeingMade<'_> {
    fn drop(&mut self) {
        *lock_shared(&self.0.being_made) = None;
        self.0.one_was_made.notify_all();
    }
}

impl PlaybackSound {
    /// A mixer with nothing decoded yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// `sample_count` samples per channel of `project`'s mixed sound from
    /// sample `first_sample` (at the project's sample rate, counted from the
    /// start of the timeline), encoded as the front ends read it
    /// ([`crate::binary_messages`]: interleaved stereo `f32`). Past the end of
    /// the timeline it is silence. At most
    /// [`LONGEST_SOUND_REQUEST_IN_SAMPLES`] are answered.
    ///
    /// Blocks while the sound heard for the first time is decoded: call it
    /// from a blocking task.
    ///
    /// # Errors
    ///
    /// When the sound of a clip in the range cannot be decoded.
    pub fn mix_range(
        &self,
        project: &Project,
        backend: &dyn MediaBackend,
        first_sample: u64,
        sample_count: u32,
    ) -> CommandResult<Vec<u8>> {
        let first_sample = usize::try_from(first_sample).map_err(CommandError::internal)?;
        let sample_count = sample_count.min(LONGEST_SOUND_REQUEST_IN_SAMPLES) as usize;
        let sound = self
            .mixer_once_nothing_needed_is_being_made(project, first_sample, sample_count)
            .mix_range(project, backend, first_sample, sample_count)
            .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error))?;
        Ok(encode_sound(&sound))
    }

    /// Makes what will be heard in the seconds after the request that asked for
    /// `sample_count` samples from `first_sample`, unless it is kept already.
    /// Call it from another blocking task once that request is answered: the
    /// requests that follow are answered meanwhile. Does nothing while an earlier
    /// call is still at work, and stops once the project is left
    /// ([`OpenProjectSound::forget_every_sound`]).
    ///
    /// A sound that cannot be decoded is left for the request that needs it,
    /// which says so.
    pub fn prepare_after(
        &self,
        project: &Project,
        backend: &dyn MediaBackend,
        first_sample: u64,
        sample_count: u32,
    ) {
        let _turn = match self.preparing.try_lock() {
            Ok(turn) => turn,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        let Ok(first_sample) = usize::try_from(first_sample) else {
            return;
        };
        let sample_rate = project.settings().audio_sample_rate_in_hertz as usize;
        let sounds = lock_shared(&self.mixer).sounds_to_prepare(
            project,
            first_sample.saturating_add(sample_count as usize),
            sample_rate * SECONDS_PREPARED_AHEAD,
        );
        for sound in sounds {
            // Until the sound is said to be being made, the mixer is held: no
            // request makes it too.
            let mixer = lock_shared(&self.mixer);
            if self.is_left.load(Ordering::SeqCst) {
                return;
            }
            // A request answered meanwhile may have needed it, and made it.
            let Some(sound) = mixer.still_to_prepare(sound) else {
                continue;
            };
            let _being_made = BeingMade::start(self, sound.clone());
            drop(mixer);
            if let Ok(made) = sound.make(backend) {
                lock_shared(&self.mixer).keep(made);
            }
        }
    }

    /// Forgets the sounds kept, tens of megabytes: the project is left.
    pub fn forget_every_sound(&self) {
        lock_shared(&self.mixer).forget_every_sound();
    }

    /// The mixer, once no sound the range needs is being made ahead: making it a
    /// second time would take longer than waiting for it.
    fn mixer_once_nothing_needed_is_being_made(
        &self,
        project: &Project,
        first_sample: usize,
        sample_count: usize,
    ) -> MutexGuard<'_, TimelineSoundMixer> {
        loop {
            let mixer = lock_shared(&self.mixer);
            let needed = mixer.sounds_to_prepare(project, first_sample, sample_count);
            let is_needed = |made: &mut Option<SoundToPrepare>| {
                made.as_ref()
                    .is_some_and(|made| needed.iter().any(|sound| sound.is_same_sound_as(made)))
            };
            let mut being_made = lock_shared(&self.being_made);
            if !is_needed(&mut being_made) {
                return mixer;
            }
            // The sound made is handed to the mixer: it must be free meanwhile.
            drop(mixer);
            drop(
                self.one_was_made
                    .wait_while(being_made, is_needed)
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread;
    use std::time::Duration;

    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{TimeSpan, Timestamp};
    use kadr_core::timeline::TrackKind;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaError,
        VideoFrameSource,
    };

    use super::*;

    const SECOND: u32 = 48_000;
    const CLIP_SECONDS: u64 = 8;
    /// Far longer than any step of these tests takes.
    const TIMEOUT: Duration = Duration::from_secs(30);

    /// A constant sound, whose second file is decoded only once the test allows it.
    struct SlowSecondFile {
        decoded: AtomicUsize,
        /// Told when the second file starts being decoded.
        second_started: Sender<()>,
        /// Waited for before it ends; an error when the message is `false`.
        second_may_end: Mutex<Receiver<bool>>,
    }

    impl MediaBackend for SlowSecondFile {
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
            self.decoded.fetch_add(1, Ordering::SeqCst);
            if request.file_path == Path::new("second.m4a") {
                self.second_started.send(()).unwrap();
                let succeeds = self
                    .second_may_end
                    .lock()
                    .unwrap()
                    .recv_timeout(TIMEOUT)
                    .unwrap();
                if !succeeds {
                    return Err(MediaError::NoAudioStream {
                        file_path: request.file_path.clone(),
                    });
                }
            }
            Ok(AudioBuffer::from_interleaved_stereo(
                request.output_sample_rate_in_hertz,
                vec![0.25; request.output_samples_per_channel * 2],
            ))
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    /// The backend, what tells that the second file started, and what ends it.
    fn slow_second_file() -> (SlowSecondFile, Receiver<()>, Sender<bool>) {
        let (second_started, started) = mpsc::channel();
        let (end_second, second_may_end) = mpsc::channel();
        let backend = SlowSecondFile {
            decoded: AtomicUsize::new(0),
            second_started,
            second_may_end: Mutex::new(second_may_end),
        };
        (backend, started, end_second)
    }

    /// Two sounds of eight seconds, one after the other.
    fn two_sounds() -> Project {
        project_playing(&[&[("first.m4a", 0), ("second.m4a", CLIP_SECONDS)]])
    }

    /// A project with an audio track for each of `tracks`, the lowest first,
    /// playing eight seconds of each file from the second given.
    fn project_playing(tracks: &[&[(&str, u64)]]) -> Project {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        for sounds in tracks {
            add_track_playing(&mut session, sounds);
        }
        session.into_project()
    }

    fn add_track_playing(session: &mut EditSession, sounds: &[(&str, u64)]) {
        let track_id = session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        for &(file, start_second) in sounds {
            let media_id = session
                .execute(ImportMedia::new(MediaAssetDescription {
                    file_path: file.into(),
                    display_name: file.to_string(),
                    kind: MediaKind::Audio,
                    duration: Some(TimeSpan::from_whole_seconds(CLIP_SECONDS)),
                    picture_size: None,
                    frame_rate: None,
                    audio_format: Some(AudioFormat {
                        sample_rate_in_hertz: SECOND,
                        channel_count: 2,
                    }),
                }))
                .unwrap()
                .first_media_asset_id()
                .unwrap();
            session
                .execute(AddClip::media(
                    track_id,
                    media_id,
                    Timestamp::ZERO,
                    Timestamp::from_whole_seconds(CLIP_SECONDS),
                    Timestamp::from_whole_seconds(start_second),
                ))
                .unwrap();
        }
    }

    fn sample_at(second: u32) -> u64 {
        u64::from(second * SECOND)
    }

    #[test]
    fn the_next_sound_is_made_ahead_while_the_requests_are_answered() {
        let (backend, started, end_second) = slow_second_file();
        let project = two_sounds();
        let sound = PlaybackSound::new();
        let ask = |second: u32| sound.mix_range(&project, &backend, sample_at(second), SECOND);
        ask(1).unwrap();
        // The next sound is too far away.
        sound.prepare_after(&project, &backend, sample_at(1), SECOND);
        assert_eq!(backend.decoded.load(Ordering::SeqCst), 1);

        thread::scope(|scope| {
            scope.spawn(|| sound.prepare_after(&project, &backend, sample_at(4), SECOND));
            started.recv_timeout(TIMEOUT).unwrap();
            // The second sound is being made: what is playing is still answered,
            // and a second preparation gives up at once.
            ask(5).unwrap();
            sound.prepare_after(&project, &backend, sample_at(5), SECOND);
            let next = scope.spawn(|| ask(8));
            thread::sleep(Duration::from_millis(50));
            assert!(!next.is_finished(), "it waits for the sound being made");
            end_second.send(true).unwrap();
            let bytes = next.join().unwrap().unwrap();
            assert_eq!(bytes[..4], 0.25_f32.to_le_bytes());
        });
        assert_eq!(backend.decoded.load(Ordering::SeqCst), 2, "each once");

        sound.forget_every_sound();
        ask(1).unwrap();
        assert_eq!(backend.decoded.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_sound_a_request_needed_meanwhile_is_not_made_ahead_again() {
        let (backend, started, end_second) = slow_second_file();
        // The third sound starts before the second one, on a higher track: it is
        // the last one made ahead, and the first one heard.
        let project =
            project_playing(&[&[("first.m4a", 0), ("second.m4a", 10)], &[("third.m4a", 8)]]);
        let sound = PlaybackSound::new();
        let ask = |second: u32| sound.mix_range(&project, &backend, sample_at(second), SECOND);
        ask(5).unwrap();

        thread::scope(|scope| {
            scope.spawn(|| sound.prepare_after(&project, &backend, sample_at(5), SECOND));
            started.recv_timeout(TIMEOUT).unwrap();
            ask(8).unwrap();
            assert_eq!(
                backend.decoded.load(Ordering::SeqCst),
                3,
                "the request does not wait for the second sound, which it does not need"
            );
            end_second.send(true).unwrap();
        });
        ask(10).unwrap();
        assert_eq!(backend.decoded.load(Ordering::SeqCst), 3, "each once");
    }

    #[test]
    fn leaving_a_project_waits_for_no_sound_and_what_comes_late_for_it_does_nothing() {
        let (backend, started, end_second) = slow_second_file();
        let project = two_sounds();
        let decoded_count = || backend.decoded.load(Ordering::SeqCst);
        let open_project_sound = OpenProjectSound::default();
        let left = open_project_sound.current();
        thread::scope(|scope| {
            let late = scope.spawn(|| left.mix_range(&project, &backend, sample_at(8), SECOND));
            started.recv_timeout(TIMEOUT).unwrap();
            // Its mixer is busy: neither leaving nor the next project waits for it.
            open_project_sound.forget_every_sound();
            let next = open_project_sound.current();
            next.mix_range(&project, &backend, sample_at(1), SECOND)
                .unwrap();
            assert!(!late.is_finished());
            end_second.send(true).unwrap();
            assert!(late.join().unwrap().is_ok(), "it is still answered");
        });
        assert_eq!(decoded_count(), 2);

        left.prepare_after(&project, &backend, sample_at(2), SECOND);
        assert_eq!(decoded_count(), 2, "nothing is made ahead for it");
        assert_eq!(Arc::strong_count(&left), 1, "nobody else keeps its sounds");
    }

    #[test]
    fn a_sound_that_cannot_be_made_ahead_is_tried_again_when_it_is_needed() {
        let (backend, _started, end_second) = slow_second_file();
        let project = two_sounds();
        let sound = PlaybackSound::new();
        end_second.send(false).unwrap();
        sound.prepare_after(&project, &backend, sample_at(6), SECOND);
        end_second.send(false).unwrap();
        assert!(
            sound
                .mix_range(&project, &backend, sample_at(8), SECOND)
                .is_err()
        );
        end_second.send(true).unwrap();
        assert!(
            sound
                .mix_range(&project, &backend, sample_at(8), SECOND)
                .is_ok()
        );
    }
}

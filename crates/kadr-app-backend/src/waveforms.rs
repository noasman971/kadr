//! The waveforms the timelines draw on sound clips: each file's is computed
//! once, then kept while the app runs, and on disk for the next time when the app
//! gives an [`OverviewCache`] ([`Waveforms::keeping_in`], decision record 0077). A
//! file that changes gets a new one.
//!
//! An app that opens one project after the other stops the ones still being made
//! when it leaves a project ([`Waveforms::stop_all`]): an hour of sound takes a
//! phone a while to read, and the next project's would wait for it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kadr_core::media_asset::MediaAssetDescription;
use kadr_core::time::TimeSpan;
use kadr_engine::MediaBackend;
use kadr_engine::media_overview::{WaveformPeaks, compute_waveform_peaks_while};
use kadr_engine::overview_cache::OverviewCache;
use kadr_engine::proxies::SourceFingerprint;

use crate::binary_messages::encode_waveform;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::lock_shared;

/// Waveforms describe each second with this many peaks: one per 10 ms.
const WAVEFORM_PEAKS_PER_SECOND: u32 = 100;

/// The encoded waveforms made so far, by file.
#[derive(Debug, Default)]
pub struct Waveforms {
    encoded_by_file: Mutex<HashMap<PathBuf, KeptWaveform>>,
    /// The ones asked since the last [`Self::stop_all`].
    current: Mutex<Arc<WaveformsAsked>>,
    /// Where they are kept between sessions.
    overviews: Option<Arc<OverviewCache>>,
}

/// An encoded waveform, and what it was made from.
#[derive(Debug)]
struct KeptWaveform {
    /// The version of the file; `None` when it could not be told.
    version: Option<SourceFingerprint>,
    /// How much of the file was read: a file replaced by a longer one is still read as
    /// far as each project's description says, and two may say different lengths.
    length_read: TimeSpan,
    encoded: Arc<Vec<u8>>,
}

/// How much of the file `description` describes its waveform shows; `None` without
/// sound.
fn length_read_of(description: &MediaAssetDescription) -> Option<TimeSpan> {
    description.duration.filter(|_| description.has_audio())
}

/// The waveforms asked for one project.
#[derive(Debug, Default)]
struct WaveformsAsked {
    /// Held while a waveform is made: reading several whole files at once would
    /// take the processor from the preview, and a file asked twice is read once.
    making: Mutex<()>,
    are_stopped: AtomicBool,
}

/// The right to ask for a waveform, until [`Waveforms::stop_all`]. Taken while
/// the project it is for is surely the open one.
#[derive(Debug, Clone)]
pub struct WaveformTicket(Arc<WaveformsAsked>);

impl WaveformTicket {
    fn is_still_wanted(&self) -> bool {
        !self.0.are_stopped.load(Ordering::SeqCst)
    }
}

impl Waveforms {
    /// Waveforms also kept in `overviews`, for the next session.
    pub fn keeping_in(overviews: Arc<OverviewCache>) -> Self {
        Self {
            overviews: Some(overviews),
            ..Self::default()
        }
    }

    /// A ticket for a waveform asked now.
    pub fn ticket(&self) -> WaveformTicket {
        WaveformTicket(Arc::clone(&lock_shared(&self.current)))
    }

    /// Stops the waveforms asked so far, the project they were for being left:
    /// they are answered [`ErrorCode::Superseded`]. The one being made ends
    /// within a few minutes of its sound, and the ones asked from now on do not
    /// wait for it.
    pub fn stop_all(&self) {
        let left = std::mem::take(&mut *lock_shared(&self.current));
        left.are_stopped.store(true, Ordering::SeqCst);
    }

    /// The waveform of the file `description` describes, as
    /// [`encode_waveform`] writes it. Reads the whole sound the first time:
    /// call it from a blocking task.
    ///
    /// # Errors
    ///
    /// When the file has no sound or cannot be read.
    pub fn encoded_waveform_of(
        &self,
        backend: &dyn MediaBackend,
        description: &MediaAssetDescription,
    ) -> CommandResult<Arc<Vec<u8>>> {
        self.encoded_waveform_for(&self.ticket(), backend, description)
    }

    /// The waveform [`Self::encoded_waveform_of`] gives, as long as `ticket`
    /// holds.
    ///
    /// # Errors
    ///
    /// When the file has no sound or cannot be read, and with
    /// [`ErrorCode::Superseded`] once [`Self::stop_all`] was called.
    pub fn encoded_waveform_for(
        &self,
        ticket: &WaveformTicket,
        backend: &dyn MediaBackend,
        description: &MediaAssetDescription,
    ) -> CommandResult<Arc<Vec<u8>>> {
        if let Some(encoded) = self.kept(description) {
            return Ok(encoded);
        }
        let _one_at_a_time = lock_shared(&ticket.0.making);
        if let Some(encoded) = self.kept(description) {
            return Ok(encoded);
        }
        let (waveform, version) =
            SourceFingerprint::reading_one_version(&description.file_path, |_| {
                let is_wanted = || ticket.is_still_wanted();
                compute_waveform_peaks_while(
                    backend,
                    description,
                    WAVEFORM_PEAKS_PER_SECOND,
                    is_wanted,
                )
            });
        let waveform = waveform
            .map_err(|error| {
                CommandError::new(ErrorCode::PreviewFailed, error)
                    .about_file(&description.file_path)
            })?
            .ok_or_else(|| {
                CommandError::new(
                    ErrorCode::Superseded,
                    "the project this waveform was for is left",
                )
            })?;
        let length_read = length_read_of(description).unwrap_or(TimeSpan::ZERO);
        if let (Some(overviews), Some(version)) = (&self.overviews, &version) {
            overviews.keep_waveform(version, length_read, &waveform);
        }
        Ok(self.keep(description, version, length_read, &waveform))
    }

    /// The waveform kept of a file, as long as the file is the one it was made from
    /// (or cannot be looked at any more), read as far as `description` says.
    fn kept(&self, description: &MediaAssetDescription) -> Option<Arc<Vec<u8>>> {
        let length_read = length_read_of(description)?;
        let version = SourceFingerprint::of(&description.file_path).ok();
        if let Some(kept) = lock_shared(&self.encoded_by_file).get(&description.file_path)
            && kept.length_read == length_read
            && (version.is_none() || kept.version == version)
        {
            return Some(Arc::clone(&kept.encoded));
        }
        let version = version?;
        let overviews = self.overviews.as_ref()?;
        let waveform = overviews.waveform_of(&version, length_read, WAVEFORM_PEAKS_PER_SECOND)?;
        Some(self.keep(description, Some(version), length_read, &waveform))
    }

    /// Keeps the waveform of a file in memory, and gives it encoded.
    fn keep(
        &self,
        description: &MediaAssetDescription,
        version: Option<SourceFingerprint>,
        length_read: TimeSpan,
        waveform: &WaveformPeaks,
    ) -> Arc<Vec<u8>> {
        let encoded = Arc::new(encode_waveform(waveform));
        let kept = KeptWaveform {
            version,
            length_read,
            encoded: Arc::clone(&encoded),
        };
        lock_shared(&self.encoded_by_file).insert(description.file_path.clone(), kept);
        encoded
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread;
    use std::time::Duration;

    use kadr_core::media_asset::{AudioFormat, MediaKind};
    use kadr_core::time::TimeSpan;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaError,
        VideoFrameSource,
    };

    use super::*;

    /// Far longer than any step of these tests takes.
    const TIMEOUT: Duration = Duration::from_secs(30);

    /// Silent sounds, given at once; each range of "long.m4a" waits for the test.
    struct SlowLongSound {
        range_started: Sender<()>,
        range_may_end: Mutex<Receiver<()>>,
    }

    impl MediaBackend for SlowLongSound {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("the sounds are described by hand")
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sound only")
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("a waveform reads the sound as it is decoded")
        }

        fn stream_audio_segment(
            &self,
            request: &AudioSegmentRequest,
            _: &mut dyn FnMut(&[f32]),
        ) -> Result<(), MediaError> {
            if request.file_path == Path::new("long.m4a") {
                self.range_started.send(()).unwrap();
                self.range_may_end
                    .lock()
                    .unwrap()
                    .recv_timeout(TIMEOUT)
                    .unwrap();
            }
            Ok(())
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    fn sound(file: &str, seconds: u64) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: file.into(),
            display_name: file.to_string(),
            kind: MediaKind::Audio,
            duration: Some(TimeSpan::from_whole_seconds(seconds)),
            picture_size: None,
            frame_rate: None,
            audio_format: Some(AudioFormat {
                sample_rate_in_hertz: 48_000,
                channel_count: 2,
            }),
        }
    }

    #[test]
    fn the_waveforms_of_a_project_left_stop_and_the_next_one_s_do_not_wait_for_them() {
        let (range_started, started) = mpsc::channel();
        let (end_range, range_may_end) = mpsc::channel();
        let backend = SlowLongSound {
            range_started,
            range_may_end: Mutex::new(range_may_end),
        };
        let waveforms = Waveforms::default();
        let long = sound("long.m4a", 3_600);
        let code_of = |answer: CommandResult<Arc<Vec<u8>>>| answer.unwrap_err().code;

        thread::scope(|scope| {
            let ticket = waveforms.ticket();
            let being_made = scope.spawn(|| waveforms.encoded_waveform_of(&backend, &long));
            started.recv_timeout(TIMEOUT).unwrap();

            waveforms.stop_all();
            // The next project's is made while the other one still reads.
            let next = waveforms.encoded_waveform_of(&backend, &sound("next.m4a", 10));
            assert!(next.is_ok());
            assert!(!being_made.is_finished());

            end_range.send(()).unwrap();
            assert_eq!(code_of(being_made.join().unwrap()), ErrorCode::Superseded);
            // Asked just before the project was left, and too late: not read at all.
            let late = waveforms.encoded_waveform_for(&ticket, &backend, &sound("late.m4a", 10));
            assert_eq!(code_of(late), ErrorCode::Superseded);
        });
        assert!(started.try_recv().is_err(), "no other range of it was read");
        assert!(waveforms.kept(&long).is_none());
        assert!(waveforms.kept(&sound("next.m4a", 10)).is_some());
    }

    /// Sounds as loud as the first byte of their file says; counts its readings.
    #[derive(Default)]
    struct LoudnessInTheFile {
        readings: Mutex<usize>,
        /// Written in the file while it is read the next time.
        replacement: Mutex<Option<Vec<u8>>>,
    }

    impl MediaBackend for LoudnessInTheFile {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("the sounds are described by hand")
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sound only")
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("a waveform reads the sound as it is decoded")
        }

        fn stream_audio_segment(
            &self,
            request: &AudioSegmentRequest,
            on_samples: &mut dyn FnMut(&[f32]),
        ) -> Result<(), MediaError> {
            *self.readings.lock().unwrap() += 1;
            let loudness = std::fs::read(&request.file_path).unwrap()[0];
            if let Some(replacement) = self.replacement.lock().unwrap().take() {
                std::fs::write(&request.file_path, replacement).unwrap();
            }
            on_samples(&[f32::from(loudness) / 255.0; 2_000]);
            Ok(())
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    impl LoudnessInTheFile {
        /// How many times a sound was read since the last call.
        fn readings(&self) -> usize {
            std::mem::take(&mut *self.readings.lock().unwrap())
        }
    }

    #[test]
    fn a_waveform_is_read_once_for_every_session_until_its_file_changes() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join("sound.wav");
        let sound = sound(&file_path.to_string_lossy(), 1);
        let new_session = || {
            let cache = OverviewCache::start(folder.path().join("overviews"), 1_000_000);
            Waveforms::keeping_in(Arc::new(cache.unwrap()))
        };
        let backend = LoudnessInTheFile::default();
        // The first peak, after the four bytes of the peaks per second.
        let first_peak =
            |waveforms: &Waveforms| waveforms.encoded_waveform_of(&backend, &sound).unwrap()[4];

        std::fs::write(&file_path, [100]).unwrap();
        let waveforms = new_session();
        assert_eq!((first_peak(&waveforms), first_peak(&waveforms)), (100, 100));
        assert_eq!(backend.readings(), 1);
        drop(waveforms);

        let waveforms = new_session();
        assert_eq!(first_peak(&waveforms), 100);
        assert_eq!(backend.readings(), 0, "found on disk");

        // Another sound under the same name, the app open, then in a new session.
        std::fs::write(&file_path, [200, 0]).unwrap();
        assert_eq!(first_peak(&waveforms), 200);
        assert_eq!(backend.readings(), 1);
        drop(waveforms);
        std::fs::write(&file_path, [50, 0, 0]).unwrap();
        assert_eq!(first_peak(&new_session()), 50);
    }

    #[test]
    fn two_projects_that_know_a_file_by_other_lengths_each_get_its_whole_waveform() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join("music.wav");
        std::fs::write(&file_path, [100]).unwrap();
        let new_session = || {
            let cache = OverviewCache::start(folder.path().join("overviews"), 1_000_000);
            Waveforms::keeping_in(Arc::new(cache.unwrap()))
        };
        let backend = LoudnessInTheFile::default();
        let peak_count = |waveforms: &Waveforms, seconds| {
            let described = sound(&file_path.to_string_lossy(), seconds);
            let encoded = waveforms.encoded_waveform_of(&backend, &described);
            encoded.unwrap().len() - 4
        };
        // One project imported the file when it lasted a second, the other one after
        // it was replaced by a longer version: in one session, then in another.
        let waveforms = new_session();
        assert_eq!(peak_count(&waveforms, 1), 100);
        assert_eq!(peak_count(&waveforms, 3), 300);
        assert_eq!(peak_count(&waveforms, 1), 100);
        assert_eq!(backend.readings(), 2);
        drop(waveforms);
        let waveforms = new_session();
        assert_eq!(peak_count(&waveforms, 3), 300);
        assert_eq!(peak_count(&waveforms, 1), 100);
        assert_eq!(backend.readings(), 0, "both found on disk");
    }

    #[test]
    fn a_file_replaced_while_its_waveform_is_made_is_read_again() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join("sound.wav");
        std::fs::write(&file_path, [100]).unwrap();
        let backend = LoudnessInTheFile::default();
        *backend.replacement.lock().unwrap() = Some(vec![200, 0]);
        let waveforms = Waveforms::default();
        let sound = sound(&file_path.to_string_lossy(), 1);
        let encoded = waveforms.encoded_waveform_of(&backend, &sound).unwrap();
        assert_eq!(encoded[4], 200);
        assert_eq!(backend.readings(), 2);
        waveforms.encoded_waveform_of(&backend, &sound).unwrap();
        assert_eq!(backend.readings(), 0, "kept as the new version's");
    }
}

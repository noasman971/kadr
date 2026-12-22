//! The waveforms the timelines draw on sound clips: each file's is computed
//! once, then kept while the app runs.
//!
//! An app that opens one project after the other stops the ones still being made
//! when it leaves a project ([`Waveforms::stop_all`]): an hour of sound takes a
//! phone a while to read, and the next project's would wait for it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kadr_core::media_asset::MediaAssetDescription;
use kadr_engine::MediaBackend;
use kadr_engine::media_overview::compute_waveform_peaks_while;

use crate::binary_messages::encode_waveform;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::lock_shared;

/// Waveforms describe each second with this many peaks: one per 10 ms.
const WAVEFORM_PEAKS_PER_SECOND: u32 = 100;

/// The encoded waveforms made so far, by file.
#[derive(Debug, Default)]
pub struct Waveforms {
    encoded_by_file: Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>,
    /// The ones asked since the last [`Self::stop_all`].
    current: Mutex<Arc<WaveformsAsked>>,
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
        let waveform =
            compute_waveform_peaks_while(backend, description, WAVEFORM_PEAKS_PER_SECOND, || {
                ticket.is_still_wanted()
            })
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
        let encoded = Arc::new(encode_waveform(&waveform));
        lock_shared(&self.encoded_by_file)
            .insert(description.file_path.clone(), Arc::clone(&encoded));
        Ok(encoded)
    }

    fn kept(&self, description: &MediaAssetDescription) -> Option<Arc<Vec<u8>>> {
        lock_shared(&self.encoded_by_file)
            .get(&description.file_path)
            .cloned()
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
}

//! The media backend the engine's unit tests read and write files with, the one
//! Kadr uses on the platform the tests run on (decision record 0045): FFmpeg on
//! the development machine (a dev-dependency, whatever features the engine is
//! built with), MediaCodec on Android (the `mediacodec` feature). The integration
//! tests make the same choice in `tests/support/mod.rs`.

//!
//! [`UnreliableVideos`] stands for a phone short of decoders, which no real file
//! can show on the computer; [`DrawnVideo`] is a video a test draws frame by
//! frame, errors included.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::expect_used)]

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaBackend, MediaError,
    VideoFrame, VideoFrameSource,
};

/// The media backend the unit tests use: FFmpeg on the development machine.
#[cfg(not(target_os = "android"))]
pub(crate) use kadr_media::FfmpegBackend as TestMediaBackend;

/// The media backend the unit tests use: MediaCodec on Android.
#[cfg(all(target_os = "android", feature = "mediacodec"))]
pub(crate) use kadr_media::MediaCodecBackend as TestMediaBackend;

/// A media backend for a test: FFmpeg on the development machine.
#[cfg(not(target_os = "android"))]
pub(crate) fn test_media_backend() -> TestMediaBackend {
    TestMediaBackend::new().expect("FFmpeg can be started")
}

/// A media backend for a test: MediaCodec on Android.
#[cfg(all(target_os = "android", feature = "mediacodec"))]
pub(crate) fn test_media_backend() -> TestMediaBackend {
    TestMediaBackend::new()
}

/// Videos of plain pictures, whose decoders stop working when the test says so
/// ([`Self::take_decoders_back`]), as Android's do when it needs them elsewhere:
/// they then fail for ever, and a new one works.
#[derive(Default)]
pub(crate) struct UnreliableVideos {
    /// The file no decoder can read, if any.
    unreadable: Option<PathBuf>,
    opened: Mutex<Vec<PathBuf>>,
    decoders: Arc<DecoderCounts>,
}

#[derive(Default)]
struct DecoderCounts {
    /// How many times the decoders were taken back.
    times_taken_back: AtomicUsize,
    open: AtomicUsize,
    most_open: AtomicUsize,
    quick_pictures: AtomicUsize,
    /// The decoders told that nobody steps back in their pictures.
    without_steps_back: AtomicUsize,
}

impl UnreliableVideos {
    /// Videos of which no decoder can read `file_path`.
    pub(crate) fn with_unreadable(file_path: &Path) -> Self {
        Self {
            unreadable: Some(file_path.to_path_buf()),
            ..Self::default()
        }
    }

    /// Makes every open decoder fail from now on.
    pub(crate) fn take_decoders_back(&self) {
        self.decoders
            .times_taken_back
            .fetch_add(1, Ordering::SeqCst);
    }

    /// The files opened since the last call, in order.
    pub(crate) fn files_opened(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.opened.lock().expect("no test thread panicked"))
    }

    /// The most decoders open at once so far.
    pub(crate) fn most_decoders_open(&self) -> usize {
        self.decoders.most_open.load(Ordering::SeqCst)
    }

    /// How many pictures were asked to be quick rather than exact so far.
    pub(crate) fn quick_pictures_asked(&self) -> usize {
        self.decoders.quick_pictures.load(Ordering::SeqCst)
    }

    /// How many decoders were told that nobody steps back in their pictures so far.
    pub(crate) fn decoders_without_steps_back(&self) -> usize {
        self.decoders.without_steps_back.load(Ordering::SeqCst)
    }

    /// The description of a one-minute video of this backend.
    pub(crate) fn description_of(file_path: &Path) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: file_path.to_path_buf(),
            display_name: "a video".to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(60)),
            picture_size: Some(PictureSize {
                width_in_pixels: 16,
                height_in_pixels: 8,
            }),
            frame_rate: Some(FrameRate::FPS_30),
            audio_format: None,
        }
    }
}

struct UnreliableDecoder {
    file_path: PathBuf,
    is_readable: bool,
    opened_after: usize,
    decoders: Arc<DecoderCounts>,
}

impl VideoFrameSource for UnreliableDecoder {
    fn frame_at(&mut self, _: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        let times_taken_back = self.decoders.times_taken_back.load(Ordering::SeqCst);
        if !self.is_readable || times_taken_back != self.opened_after {
            return Err(MediaError::DecodingFailed {
                file_path: self.file_path.clone(),
                reason: "the decoder was taken back".to_string(),
            });
        }
        Ok(Arc::new(VideoFrame::Rgba(image::RgbaImage::from_pixel(
            16,
            8,
            image::Rgba([200, 100, 50, 255]),
        ))))
    }

    fn quick_frame_near(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        self.decoders.quick_pictures.fetch_add(1, Ordering::SeqCst);
        self.frame_at(source_time)
    }

    fn expect_no_step_back(&mut self) {
        self.decoders
            .without_steps_back
            .fetch_add(1, Ordering::SeqCst);
    }
}

impl Drop for UnreliableDecoder {
    fn drop(&mut self) {
        self.decoders.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl MediaBackend for UnreliableVideos {
    fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
        Ok(Self::description_of(file_path))
    }

    fn open_video_source(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        self.opened
            .lock()
            .expect("no test thread panicked")
            .push(file_path.to_path_buf());
        let open_now = self.decoders.open.fetch_add(1, Ordering::SeqCst) + 1;
        self.decoders
            .most_open
            .fetch_max(open_now, Ordering::SeqCst);
        Ok(Box::new(UnreliableDecoder {
            file_path: file_path.to_path_buf(),
            is_readable: self.unreadable.as_deref() != Some(file_path),
            opened_after: self.decoders.times_taken_back.load(Ordering::SeqCst),
            decoders: Arc::clone(&self.decoders),
        }))
    }

    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError> {
        Err(MediaError::NoAudioStream {
            file_path: request.file_path.clone(),
        })
    }

    fn create_export_sink(
        &self,
        _: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError> {
        Err(MediaError::InvalidRequest {
            reason: "nothing is exported".to_string(),
        })
    }
}

/// Draws a frame of a [`DrawnVideo`], or says why it cannot be read.
type DrawFrame = dyn Fn(u64) -> Result<VideoFrame, MediaError> + Send + Sync;

/// A video at 30 frames per second whose frames are drawn by the test as they are
/// read, for the analyses that read a video on several threads: it tells whether
/// they closed it, and how many decoding threads they asked for.
pub(crate) struct DrawnVideo {
    draw: Arc<DrawFrame>,
    /// Whether opening it fails.
    is_missing: bool,
    counts: Arc<DrawnVideoCounts>,
}

#[derive(Default)]
struct DrawnVideoCounts {
    open: AtomicUsize,
    frames_read: AtomicUsize,
    decoding_threads: Mutex<Vec<usize>>,
}

impl DrawnVideo {
    /// The video whose frame number `index` is `draw(index)`.
    pub(crate) fn new(
        draw: impl Fn(u64) -> Result<VideoFrame, MediaError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            draw: Arc::new(draw),
            is_missing: false,
            counts: Arc::default(),
        }
    }

    /// A video that cannot be opened.
    pub(crate) fn missing() -> Self {
        Self {
            is_missing: true,
            ..Self::new(|_| Err(Self::broken_frame()))
        }
    }

    /// The error of a frame that cannot be read.
    pub(crate) fn broken_frame() -> MediaError {
        MediaError::DecodingFailed {
            file_path: PathBuf::from("drawn.mp4"),
            reason: "this frame is broken".to_string(),
        }
    }

    /// Whether someone still has it open.
    pub(crate) fn is_open(&self) -> bool {
        self.counts.open.load(Ordering::SeqCst) > 0
    }

    /// How many threads each source opened for an analysis may decode on, the
    /// fewest first.
    pub(crate) fn decoding_threads(&self) -> Vec<usize> {
        let mut thread_counts = self
            .counts
            .decoding_threads
            .lock()
            .expect("no test thread panicked")
            .clone();
        thread_counts.sort_unstable();
        thread_counts
    }

    /// How many frames were read so far, the failed ones included.
    pub(crate) fn frames_read(&self) -> usize {
        self.counts.frames_read.load(Ordering::SeqCst)
    }
}

struct DrawnVideoSource {
    draw: Arc<DrawFrame>,
    counts: Arc<DrawnVideoCounts>,
}

impl VideoFrameSource for DrawnVideoSource {
    fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        self.counts.frames_read.fetch_add(1, Ordering::SeqCst);
        (self.draw)(FrameRate::FPS_30.frame_index_at(source_time)).map(Arc::new)
    }
}

impl Drop for DrawnVideoSource {
    fn drop(&mut self) {
        self.counts.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl MediaBackend for DrawnVideo {
    fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
        Ok(UnreliableVideos::description_of(file_path))
    }

    fn open_video_source(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        if self.is_missing {
            return Err(MediaError::NoVideoStream {
                file_path: file_path.to_path_buf(),
            });
        }
        self.counts.open.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(DrawnVideoSource {
            draw: Arc::clone(&self.draw),
            counts: Arc::clone(&self.counts),
        }))
    }

    fn open_video_source_for_analysis(
        &self,
        file_path: &Path,
        _: Option<PictureSize>,
        most_threads: NonZeroUsize,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        self.counts
            .decoding_threads
            .lock()
            .expect("no test thread panicked")
            .push(most_threads.get());
        self.open_video_source(file_path)
    }

    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError> {
        Err(MediaError::NoAudioStream {
            file_path: request.file_path.clone(),
        })
    }

    fn create_export_sink(
        &self,
        _: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError> {
        Err(MediaError::InvalidRequest {
            reason: "nothing is exported".to_string(),
        })
    }
}

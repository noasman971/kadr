//! The FFmpeg backend, used on Windows, macOS and Linux.
//!
//! Built on the `ffmpeg-next` crate, which links to the FFmpeg libraries
//! (version 7 or newer). See README.md for how to install them.
//!
//! Only `stream_tag`, `stream_choice`, `sound_filters`, `known_files`, `joined_stream` and
//! `encoder_picture` contain `unsafe` code: a field that `ffmpeg-next` cannot set, or a
//! call it does not offer (decision records 0100 and 0078).

mod audio_segment;
mod audio_track;
mod compressed_source;
mod display_matrix;
mod encoder_picture;
mod export_capabilities;
mod joined_sink;
mod joined_stream;
mod known_files;
mod mp4_sink;
#[cfg(test)]
mod mp4_writer_tests;
mod passed_frames;
mod picture_conversion;
mod probe;
mod sound_filters;
mod sound_sink;
mod stream_choice;
mod stream_tag;
mod time_conversion;
mod video_encoding;
mod video_proxy;
mod video_source;

use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::OnceLock;

use ffmpeg_next as ffmpeg;
use kadr_core::media_asset::{MediaAssetDescription, PictureSize};
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::Timestamp;

use self::known_files::ExaminedStream;
use self::video_source::{FfmpegVideoFrameSource, ReadingPurpose};
use crate::audio_buffer::AudioBuffer;
use crate::backend::{
    AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaBackend, SoundExportSink,
    SoundExportSinkSettings, VideoFrameSource, VideoProxyOutcome, VideoProxySettings,
    VideoStreamDetails,
};
use crate::compressed_video::{
    CompressedVideoSource, CopyObstacle, JoinedVideo, JoiningExportSink,
};
use crate::error::MediaError;
use crate::export_formats::{ExportCapabilities, SoundFileFormat};
use crate::wav_sink::WavSoundSink;

/// Reads and writes media files with FFmpeg.
#[derive(Debug)]
pub struct FfmpegBackend {
    _initialized: (),
}

/// The result of initialising FFmpeg, shared by every backend instance.
static FFMPEG_INITIALIZATION: OnceLock<Result<(), String>> = OnceLock::new();

impl FfmpegBackend {
    /// Initialises FFmpeg (once per program) and returns the backend.
    ///
    /// # Errors
    ///
    /// Fails if the FFmpeg libraries cannot be initialised.
    pub fn new() -> Result<Self, MediaError> {
        let initialization = FFMPEG_INITIALIZATION.get_or_init(|| {
            ffmpeg::init().map_err(|error| error.to_string())?;
            // FFmpeg prints warnings and errors on stderr by default. Kadr reports
            // every failure itself through `MediaError`, and some FFmpeg messages are
            // expected (an encoder probing for hardware that is absent), so only
            // fatal messages are let through.
            ffmpeg::log::set_level(ffmpeg::log::Level::Fatal);
            Ok(())
        });
        match initialization {
            Ok(()) => Ok(Self { _initialized: () }),
            Err(reason) => Err(MediaError::InvalidRequest {
                reason: format!("FFmpeg could not be initialised: {reason}"),
            }),
        }
    }
}

impl MediaBackend for FfmpegBackend {
    fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
        probe::probe_media_file(file_path)
    }

    fn open_video_source(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        self.open_video_source_as_described(file_path, None)
    }

    fn open_video_source_as_described(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        Ok(Box::new(FfmpegVideoFrameSource::open(
            file_path,
            ReadingPurpose::WholePictures,
            described_size,
        )?))
    }

    fn open_video_source_for_preview(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
        sufficient_longer_side: u32,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        Ok(Box::new(FfmpegVideoFrameSource::open(
            file_path,
            ReadingPurpose::Preview {
                sufficient_longer_side,
            },
            described_size,
        )?))
    }

    fn open_video_source_for_analysis(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
        most_threads: NonZeroUsize,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        Ok(Box::new(FfmpegVideoFrameSource::open(
            file_path,
            ReadingPurpose::Analysis { most_threads },
            described_size,
        )?))
    }

    fn open_video_proxy(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        Ok(Box::new(FfmpegVideoFrameSource::open(
            file_path,
            ReadingPurpose::Proxy,
            None,
        )?))
    }

    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError> {
        audio_segment::decode_audio_segment(request)
    }

    fn stream_audio_segment_while(
        &self,
        request: &AudioSegmentRequest,
        on_samples: &mut dyn FnMut(&[f32]) -> ControlFlow<()>,
    ) -> Result<(), MediaError> {
        audio_segment::stream_audio_segment_while(request, on_samples)
    }

    fn create_export_sink(
        &self,
        settings: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError> {
        Ok(Box::new(mp4_sink::Mp4ExportSink::create(settings)?))
    }

    fn open_compressed_video(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Box<dyn CompressedVideoSource>, CopyObstacle> {
        Ok(Box::new(compressed_source::FfmpegCompressedSource::open(
            file_path,
            described_size,
        )?))
    }

    fn create_joining_export_sink(
        &self,
        settings: &ExportSinkSettings,
        video: &JoinedVideo,
    ) -> Result<Box<dyn JoiningExportSink>, MediaError> {
        Ok(Box::new(joined_sink::JoinedMp4Sink::create(
            settings, video,
        )?))
    }

    fn create_sound_export_sink(
        &self,
        settings: &SoundExportSinkSettings,
    ) -> Result<Box<dyn SoundExportSink>, MediaError> {
        if let Some(reason) = self
            .export_capabilities()
            .sound_unavailability_reason(settings.format)
        {
            return Err(MediaError::InvalidRequest { reason });
        }
        match settings.format {
            SoundFileFormat::Wav => Ok(Box::new(WavSoundSink::create(settings)?)),
            _ => Ok(Box::new(sound_sink::FfmpegSoundSink::create(settings)?)),
        }
    }

    fn export_capabilities(&self) -> ExportCapabilities {
        export_capabilities::export_capabilities()
    }

    fn describe_video_stream(&self, file_path: &Path) -> Result<VideoStreamDetails, MediaError> {
        video_proxy::describe_video_stream(file_path)
    }

    fn make_video_proxy(
        &self,
        settings: &VideoProxySettings,
        on_progress: &mut dyn FnMut(Timestamp) -> ControlFlow<()>,
    ) -> Result<VideoProxyOutcome, MediaError> {
        video_proxy::make_video_proxy(settings, on_progress)
    }
}

/// Opens a file for reading, with a clear error.
fn open_input_file(file_path: &Path) -> Result<ffmpeg::format::context::Input, MediaError> {
    ffmpeg::format::input(file_path).map_err(|error| MediaError::CannotOpenFile {
        file_path: file_path.to_path_buf(),
        reason: error.to_string(),
    })
}

/// Builds the "could not decode" error for a file.
fn decoding_failure(file_path: &Path, step: &str, error: impl std::fmt::Display) -> MediaError {
    MediaError::DecodingFailed {
        file_path: file_path.to_path_buf(),
        reason: format!("{step}: {error}"),
    }
}

/// The best video stream of a file, ignoring cover art embedded in music files.
fn find_picture_stream(
    input: &ffmpeg::format::context::Input,
) -> Option<ffmpeg::format::stream::Stream<'_>> {
    input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .filter(|stream| {
            !stream
                .disposition()
                .contains(ffmpeg::format::stream::Disposition::ATTACHED_PIC)
        })
}

/// The decoder of a file's pictures, with what is needed to read its frame times.
struct PictureDecoder {
    stream_index: usize,
    stream_time_base: ffmpeg::Rational,
    /// Frame times are measured from here (negative starts count as zero).
    stream_start_in_stream_units: i64,
    /// The stream's nominal frame rate, when the file gives a plausible one.
    nominal_frame_rate: Option<kadr_core::time::FrameRate>,
    /// Size of the pictures as they are stored.
    stored_size: PictureSize,
    /// How the decoded pictures must be turned to be upright.
    orientation: PictureOrientation,
    decoder: ffmpeg::decoder::Video,
}

/// How a decoder spreads its work over the processor's cores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecoderThreading {
    /// Several frames at once: the most frames per second, but the first frame
    /// after a jump only comes out once a frame per core has been read. For
    /// files read in order (export, playback).
    Frames,
    /// The same on this many threads at most: for work in the background, which
    /// must leave room for the preview.
    FramesOnAtMost(NonZeroUsize),
    /// Parts (slices) of one frame at once: each frame comes out as soon as it
    /// is decoded. For proxies, written in slices and read with many jumps.
    Slices,
}

/// The most threads a decoder works on frames with, those FFmpeg starts by itself at
/// most: each one holds pictures, 12 MB each for a 4K video.
const MOST_FRAME_THREADS: usize = 16;

impl DecoderThreading {
    /// FFmpeg's settings for it, where a count of 0 means one thread per core.
    fn settings(self) -> ffmpeg::codec::threading::Config {
        use ffmpeg::codec::threading::{Config, Type};
        match self {
            Self::Frames => Config::kind(Type::Frame),
            Self::FramesOnAtMost(thread_count) => Config {
                count: thread_count.get().min(MOST_FRAME_THREADS),
                ..Config::kind(Type::Frame)
            },
            Self::Slices => Config::kind(Type::Slice),
        }
    }
}

/// Opens the decoder of a file's picture stream.
fn open_picture_decoder(
    stream: ExaminedStream,
    file_path: &Path,
    threading: DecoderThreading,
) -> Result<PictureDecoder, MediaError> {
    let mut codec_context = ffmpeg::codec::context::Context::from_parameters(stream.parameters)
        .map_err(|error| decoding_failure(file_path, "reading the video parameters", error))?;
    codec_context.set_threading(threading.settings());
    let mut decoder = codec_context
        .decoder()
        .video()
        .map_err(|error| decoding_failure(file_path, "opening the video decoder", error))?;
    decoder.set_packet_time_base(stream.time_base);
    let stored_size = PictureSize {
        width_in_pixels: decoder.width(),
        height_in_pixels: decoder.height(),
    };
    Ok(PictureDecoder {
        stream_index: stream.index,
        stream_time_base: stream.time_base,
        stream_start_in_stream_units: stream.start_in_stream_units,
        nominal_frame_rate: stream.nominal_frame_rate,
        stored_size,
        orientation: display_matrix::applied_orientation(stream.asked_orientation, stored_size),
        decoder,
    })
}

/// Whether FFmpeg opened the file as a still picture (PNG, JPEG, WebP…).
fn is_still_image_format(input: &ffmpeg::format::context::Input) -> bool {
    let input_format = input.format();
    let format_name = input_format.name();
    format_name == "image2" || format_name.ends_with("_pipe")
}

#[cfg(test)]
mod tests {
    use kadr_core::time::{FrameRate, TimeSpan};

    use super::known_files::{StreamKind, open_stream};
    use super::*;
    use crate::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};

    #[test]
    fn a_decoder_starts_as_many_threads_as_it_may() {
        let directory = tempfile::tempdir().unwrap();
        let output_path = directory.path().join("barcode.mp4");
        let duration = TimeSpan::from_milliseconds(500);
        write_test_video(
            &FfmpegBackend::new().unwrap(),
            &TestVideoDescription {
                output_path: output_path.clone(),
                width_in_pixels: 320,
                height_in_pixels: 240,
                frame_rate: FrameRate::FPS_30,
                duration,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::continuous(440.0, 0.1, duration),
            },
        )
        .unwrap();
        for most_threads in 1..=4 {
            let threading =
                DecoderThreading::FramesOnAtMost(NonZeroUsize::new(most_threads).unwrap());
            // The decoder ends before the file it reads.
            let (_input, stream) = open_stream(&output_path, StreamKind::Pictures).unwrap();
            let opened = open_picture_decoder(stream, &output_path, threading).unwrap();
            assert_eq!(opened.decoder.threading().count, most_threads);
        }
        // A large processor: no more than FFmpeg would start.
        let many = DecoderThreading::FramesOnAtMost(NonZeroUsize::new(64).unwrap());
        assert_eq!(many.settings().count, MOST_FRAME_THREADS);
    }
}

//! The interface between Kadr and a media library.
//!
//! The engine never calls FFmpeg directly: it talks to a [`MediaBackend`]. On
//! desktop the backend is `FfmpegBackend` (feature `ffmpeg`); on Android it is
//! `MediaCodecBackend` (feature `mediacodec`), which uses the system's codecs.
//! Tests can also provide their own.
//! The backends' names are not links: each exists only with its feature, and
//! `cargo doc` must pass with either.

use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kadr_core::clip::PlaybackSpeed;
use kadr_core::media_asset::{MediaAssetDescription, PictureSize};
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, Timestamp};

use crate::audio_buffer::AudioBuffer;
use crate::compressed_video::{
    CompressedVideoSource, CopyObstacle, JoinedVideo, JoiningExportSink,
};
use crate::error::MediaError;
use crate::export_formats::{ExportCapabilities, SoundFileFormat, VideoCodec, VideoQuality};
use crate::video_frame::VideoFrame;
use crate::wav_sink::WavSoundSink;

/// A media library able to read and write files.
///
/// Every picture, picture size and proxy a backend gives is **upright**: the
/// rotation written in the file (a phone held vertically) is already applied
/// (decision record 0070).
pub trait MediaBackend: Send + Sync {
    /// Describes a file: kind, duration, picture size, frame rate, sound format.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or contains nothing usable.
    fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError>;

    /// Opens the pictures of a video or image file.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no pictures.
    fn open_video_source(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError>;

    /// Opens the pictures of a file for a project that describes them as
    /// `described_size`. When that is the size of the pictures **lying on their
    /// side**, as projects saved before rotations were applied describe them, the
    /// pictures are given lying too: what the project holds (crops, blur regions)
    /// always fits the pictures it gets, so a blur never misses the face it hides.
    /// By default, the same as [`Self::open_video_source`].
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no pictures.
    fn open_video_source_as_described(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        let _ = described_size;
        self.open_video_source(file_path)
    }

    /// Like [`Self::open_video_source_as_described`], for a preview or a thumbnail:
    /// the pictures may be given smaller, their proportions kept, as long as their
    /// longer side has at least `sufficient_longer_side` pixels (or all of its own).
    /// The backend chooses: ask each picture its size. A phone then never copies or
    /// converts whole 4K pictures to show them small (decision record 0073). By
    /// default, they are given at their own size.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no pictures.
    fn open_video_source_for_preview(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
        sufficient_longer_side: u32,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        let _ = sufficient_longer_side;
        self.open_video_source_as_described(file_path, described_size)
    }

    /// Like [`Self::open_video_source_as_described`], for an analysis that reads a
    /// whole video while the user goes on editing: its pictures are the same, but
    /// they are decoded on `most_threads` threads at most, so that the preview keeps
    /// its share of the processor (decision record 0079). By default, they are
    /// decoded as for anything else: a phone has a chip for that.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no pictures.
    fn open_video_source_for_analysis(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
        most_threads: NonZeroUsize,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        let _ = most_threads;
        self.open_video_source_as_described(file_path, described_size)
    }

    /// Opens the pictures of a proxy made by [`Self::make_video_proxy`], decoding
    /// so that each jump answers quickly (the preview jumps a lot while
    /// scrubbing). By default, the same as [`Self::open_video_source`].
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no pictures.
    fn open_video_proxy(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        self.open_video_source(file_path)
    }

    /// Decodes a range of a file's sound, at a given speed, as stereo at the
    /// requested sample rate.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no sound.
    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError>;

    /// Reads the sound [`Self::decode_audio_segment`] gives, from its start to
    /// its end, and hands it over as it is decoded: for what looks at a whole
    /// file, whose sound held at once could fill a phone's memory. `on_samples`
    /// receives the interleaved stereo samples in order, a few thousand at a
    /// time, `request.output_samples_per_channel` pairs in all.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no sound; part of the sound
    /// may have been handed over already.
    fn stream_audio_segment(
        &self,
        request: &AudioSegmentRequest,
        on_samples: &mut dyn FnMut(&[f32]),
    ) -> Result<(), MediaError> {
        self.stream_audio_segment_while(request, &mut |samples| {
            on_samples(samples);
            ControlFlow::Continue(())
        })
    }

    /// Like [`Self::stream_audio_segment`], until `on_samples` returns
    /// [`ControlFlow::Break`]: the rest is then not decoded, and nothing more is
    /// handed over. An hour of sound takes many seconds to decode, which whoever
    /// stops an export does not wait for. `on_samples` may receive no samples at
    /// all: nothing new is ready, but it can stop the work.
    ///
    /// By default, the whole segment at once.
    ///
    /// # Errors
    ///
    /// Those of [`Self::stream_audio_segment`]. Stopping is not an error.
    fn stream_audio_segment_while(
        &self,
        request: &AudioSegmentRequest,
        on_samples: &mut dyn FnMut(&[f32]) -> ControlFlow<()>,
    ) -> Result<(), MediaError> {
        // Whether it stops or not, nothing is left to hand over.
        let _ = on_samples(self.decode_audio_segment(request)?.interleaved_samples());
        Ok(())
    }

    /// Creates an output file to write the rendered video and sound into.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be created or no encoder can be started.
    fn create_export_sink(
        &self,
        settings: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError>;

    /// Opens the pictures of a video as they are compressed, to copy them into an export
    /// without decoding them (decision record 0160). `described_size` is the size the
    /// project gives them, as for [`Self::open_video_source_as_described`].
    ///
    /// # Errors
    ///
    /// Says why they cannot be copied. That is not a failure: they can still be decoded
    /// and encoded, unless the file is unreadable, which opening it as usual explains.
    fn open_compressed_video(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Box<dyn CompressedVideoSource>, CopyObstacle> {
        let _ = (file_path, described_size);
        Err(CopyObstacle::NotSupportedHere)
    }

    /// Creates an output file where pictures copied from videos follow pictures that are
    /// encoded. `settings` gives the size of the upright pictures, as ever.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be created, when no encoder starts, or when the videos
    /// cannot share a file.
    fn create_joining_export_sink(
        &self,
        settings: &ExportSinkSettings,
        video: &JoinedVideo,
    ) -> Result<Box<dyn JoiningExportSink>, MediaError> {
        let _ = (settings, video);
        Err(MediaError::InvalidRequest {
            reason: "this media backend cannot copy pictures".to_string(),
        })
    }

    /// Creates a file to write the rendered sound alone into (decision record
    /// 0102). By default, only WAV, which every backend writes the same way.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be created, or the backend cannot write
    /// this format here ([`ExportCapabilities::sound_unavailability_reason`]).
    fn create_sound_export_sink(
        &self,
        settings: &SoundExportSinkSettings,
    ) -> Result<Box<dyn SoundExportSink>, MediaError> {
        match settings.format {
            SoundFileFormat::Wav => Ok(Box::new(WavSoundSink::create(settings)?)),
            other => Err(MediaError::InvalidRequest {
                reason: format!(
                    "{} is not available here: this media backend cannot write it",
                    other.display_name()
                ),
            }),
        }
    }

    /// What this backend can export on this machine: which encoders of each
    /// video codec start, and which sound-only formats it writes. Backends
    /// that try encoders measure it once and keep it. By default, H.264 with
    /// the backend's own encoder and WAV.
    fn export_capabilities(&self) -> ExportCapabilities {
        ExportCapabilities::h264_only("default")
    }

    /// Describes how a file's pictures are stored (codec, bit depth, colour
    /// subsampling, bit rate), to judge how hard they are to decode.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no pictures, or when the
    /// backend cannot tell (the default).
    fn describe_video_stream(&self, file_path: &Path) -> Result<VideoStreamDetails, MediaError> {
        Err(MediaError::InvalidRequest {
            reason: format!(
                "this media backend cannot describe the pictures of \"{}\"",
                file_path.display()
            ),
        })
    }

    /// Writes a *proxy* of a video: its pictures, smaller and easy to decode, with
    /// the same frame times, and no sound (decision record 0055). `on_progress`
    /// receives the source time of each frame written, and stops the work by
    /// returning [`ControlFlow::Break`]; the unfinished file is then left for the
    /// caller to delete.
    ///
    /// # Errors
    ///
    /// Fails when the source cannot be decoded or the proxy cannot be written,
    /// when its pictures may be transparent (a proxy would lose it, see
    /// [`VideoStreamDetails::has_transparency`]), or when the backend cannot make
    /// proxies (the default).
    fn make_video_proxy(
        &self,
        settings: &VideoProxySettings,
        on_progress: &mut dyn FnMut(Timestamp) -> ControlFlow<()>,
    ) -> Result<VideoProxyOutcome, MediaError> {
        let _ = on_progress;
        Err(MediaError::InvalidRequest {
            reason: format!(
                "this media backend cannot make a proxy of \"{}\"",
                settings.source_path.display()
            ),
        })
    }

    /// Whether the preview is noticeably slower until a large video has its proxy: an
    /// interface then says that proxies are being made. A phone whose GPU reads the
    /// videos shows them smoothly at once (decision record 0074).
    fn preview_waits_for_proxies(&self) -> bool {
        true
    }

    /// Gives `write_line` one line of text per video opened from now on, for the
    /// app's log: what the file and the decoder announce (codec, depth, colours),
    /// how its pictures are read, and why not when they cannot be. One line too per
    /// video written, with the time each step took. No line names a file. It covers
    /// the whole program, whichever backend opens the video; only the first call
    /// counts.
    ///
    /// Only the Android backend has such reports: phones' decoders differ, and what
    /// they announce is seen nowhere else. By default, nothing is ever written.
    fn report_opened_videos_to(&self, write_line: fn(&str)) {
        let _ = write_line;
    }
}

/// How a video's pictures are stored, as far as decoding cost goes.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoStreamDetails {
    /// The codec's short name, as FFmpeg writes it: `"h264"`, `"hevc"`, `"av1"`,
    /// `"vp9"`, `"prores"`…
    pub codec_name: String,
    /// Size of the upright pictures.
    pub picture_size: PictureSize,
    /// How the stored pictures are turned to be upright.
    pub orientation: PictureOrientation,
    /// Frames per second, when the file says.
    pub frame_rate: Option<FrameRate>,
    /// Bits per colour sample: 8 for most videos, 10 or 12 for HDR or log footage.
    pub bits_per_sample: u8,
    /// How much colour detail the pictures keep.
    pub chroma_subsampling: ChromaSubsampling,
    /// The stream's average bit rate (the whole file's when the stream does not
    /// say), when known.
    pub bit_rate_in_bits_per_second: Option<u64>,
    /// Whether the pictures may be transparent (an alpha channel, as in ProRes
    /// 4444 or PNG videos, or a palette). They are read as RGBA with their
    /// alpha; a proxy, being opaque H.264, would lose it, so they get none.
    pub has_transparency: bool,
}

impl VideoStreamDetails {
    /// Whether pictures arrive as 8-bit YUV 4:2:0, which Kadr uses as it is; any
    /// other layout is converted on every frame.
    pub fn is_eight_bit_yuv420(&self) -> bool {
        self.bits_per_sample <= 8 && self.chroma_subsampling == ChromaSubsampling::Yuv420
    }
}

/// How the colour planes of a picture compare with its brightness plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromaSubsampling {
    /// Colour at half width and half height (almost every video).
    Yuv420,
    /// Colour at half width (professional cameras).
    Yuv422,
    /// Colour at full size (screen recordings, some intermediate codecs).
    Yuv444,
    /// Anything else: grey levels, palettes, RGB with alpha…
    Other,
}

/// What [`MediaBackend::make_video_proxy`] writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoProxySettings {
    /// The video to copy.
    pub source_path: PathBuf,
    /// The MP4 file to write (replaced if it exists).
    pub output_path: PathBuf,
    /// Size of the proxy's upright pictures (even sides).
    pub picture_size: PictureSize,
    /// One keyframe at least every this many frames: the most a jump must decode.
    pub frames_per_keyframe: u32,
}

impl VideoProxySettings {
    /// Checks what every backend refuses: a size with an odd or zero side, and
    /// no keyframe at all.
    ///
    /// # Errors
    ///
    /// [`MediaError::InvalidRequest`] saying what is wrong.
    pub fn check(&self) -> Result<(), MediaError> {
        let PictureSize {
            width_in_pixels: width,
            height_in_pixels: height,
        } = self.picture_size;
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(MediaError::InvalidRequest {
                reason: format!(
                    "a proxy's size must be even and non-zero, but is {width}×{height}"
                ),
            });
        }
        if self.frames_per_keyframe == 0 {
            return Err(MediaError::InvalidRequest {
                reason: "a proxy needs at least one frame per keyframe".to_string(),
            });
        }
        Ok(())
    }
}

/// How [`MediaBackend::make_video_proxy`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoProxyOutcome {
    /// The proxy is complete.
    Finished,
    /// `on_progress` asked to stop: the file is incomplete.
    Cancelled,
}

/// Gives the pictures of one video (or image) file, by time.
///
/// Not `Send`: the FFmpeg picture converter must stay on the thread that created
/// it, so a source is opened and used on the same thread (for example the
/// export thread).
pub trait VideoFrameSource {
    /// The picture shown at `source_time`, measured from the start of the file:
    /// the last frame starting at or before that time. Asking for times in
    /// increasing order is fastest; any order works.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be decoded at that point.
    fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError>;

    /// A picture shown a little before `source_time` at most, whichever is the
    /// quickest to give: for a thumbnail or under a finger that slides fast, where a
    /// fraction of a second does not show. A phone, and FFmpeg for an original, give the
    /// keyframe before that time, decoding one picture instead of up to a second of
    /// them; other sources give [`frame_at`](Self::frame_at)'s.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be decoded at that point.
    fn quick_frame_near(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        self.frame_at(source_time)
    }

    /// Says that nobody steps back frame by frame in these pictures, even when the times
    /// asked for go back: thumbnails, or a clip played backwards, whose frames are read
    /// in windows. A source that keeps the frames it passes for the next steps back then
    /// keeps none (decision record 0078). The frames given are the same.
    fn expect_no_step_back(&mut self) {}
}

/// A request to decode part of a file's sound.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSegmentRequest {
    /// The file.
    pub file_path: PathBuf,
    /// Where the range starts in the file.
    pub source_start: Timestamp,
    /// Where the range ends in the file (excluded).
    pub source_end: Timestamp,
    /// Playback speed: the sound is time-stretched, keeping its pitch.
    pub speed: PlaybackSpeed,
    /// Sample rate of the result.
    pub output_sample_rate_in_hertz: u32,
    /// Exact length of the result, in samples per channel: the decoded sound is
    /// padded with silence or cut to this length, so clips stay in sync.
    pub output_samples_per_channel: usize,
}

/// Which video encoder to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoEncoderPreference {
    /// The first hardware encoder that works (NVIDIA, Intel, AMD), otherwise the
    /// software encoder.
    #[default]
    HardwareFirst,
    /// Always the software encoder (libx264, libx265): slower, identical on
    /// every machine.
    SoftwareOnly,
}

/// Speed / quality trade-off of the export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EncodingSpeed {
    /// Good quality, reasonable speed. For final exports.
    #[default]
    Balanced,
    /// Faster, larger files. For previews and tests.
    Fast,
}

/// What the output file should contain.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSinkSettings {
    /// The MP4 file to create (overwritten if it exists).
    pub output_path: PathBuf,
    /// Picture width, in pixels (even).
    pub width_in_pixels: u32,
    /// Picture height, in pixels (even).
    pub height_in_pixels: u32,
    /// Frames per second.
    pub frame_rate: FrameRate,
    /// Samples per second of the sound.
    pub audio_sample_rate_in_hertz: u32,
    /// The pictures' compression format.
    pub video_codec: VideoCodec,
    /// How much the pictures are compressed.
    pub video_quality: VideoQuality,
    /// Which video encoder to use.
    pub video_encoder_preference: VideoEncoderPreference,
    /// Speed / quality trade-off.
    pub encoding_speed: EncodingSpeed,
}

impl ExportSinkSettings {
    /// The video's average bit rate, for encoders driven by bit rate.
    pub fn video_bits_per_second(&self) -> u64 {
        self.video_quality.video_bits_per_second(
            self.video_codec,
            self.width_in_pixels,
            self.height_in_pixels,
            self.frame_rate,
        )
    }
}

/// What a sound-only file should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundExportSinkSettings {
    /// The file to create (overwritten if it exists).
    pub output_path: PathBuf,
    /// Samples per second of the sound.
    pub audio_sample_rate_in_hertz: u32,
    /// The file's format.
    pub format: SoundFileFormat,
}

/// A sound-only file being written: sound in order, then `finish()`.
pub trait SoundExportSink {
    /// The name of the encoder in use, for example `"aac"` or `"pcm_s16le"`.
    fn encoder_name(&self) -> &str;

    /// Adds the next piece of sound. Its sample rate must match the settings.
    ///
    /// # Errors
    ///
    /// Fails when the sample rate is wrong or encoding fails.
    fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError>;

    /// Flushes the encoder and closes the file. Nothing is playable before this.
    ///
    /// # Errors
    ///
    /// Fails when the end of the file cannot be written.
    fn finish(self: Box<Self>) -> Result<(), MediaError>;
}

/// An output file being written: video frames in order, and sound in order.
pub trait ExportSink {
    /// The name of the video encoder in use, for example `"h264_qsv"` or `"libx264"`.
    fn video_encoder_name(&self) -> &str;

    /// Adds the next video frame. Its size must match the settings.
    ///
    /// # Errors
    ///
    /// Fails when the frame has the wrong size or encoding fails.
    fn write_video_frame(&mut self, frame: &VideoFrame) -> Result<(), MediaError>;

    /// Adds the next piece of sound. Its sample rate must match the settings.
    ///
    /// # Errors
    ///
    /// Fails when the sample rate is wrong or encoding fails.
    fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError>;

    /// Flushes the encoders and closes the file. Nothing is playable before this.
    ///
    /// # Errors
    ///
    /// Fails when the end of the file cannot be written.
    fn finish(self: Box<Self>) -> Result<(), MediaError>;
}

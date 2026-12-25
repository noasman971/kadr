//! # kadr-media — reading and writing video and audio files
//!
//! This crate turns media files into pictures and sound Kadr can work with, and
//! turns rendered pictures and sound back into a video file:
//!
//! - [`MediaBackend::probe`]: describe a file (kind, duration, picture size,
//!   frame rate, sound format);
//! - [`MediaBackend::open_video_source`]: read the exact picture shown at any time;
//! - [`MediaBackend::decode_audio_segment`]: decode a range of sound, at any
//!   speed, as stereo, or a whole file's as it is decoded with
//!   [`MediaBackend::stream_audio_segment`];
//! - [`MediaBackend::create_export_sink`]: write an MP4 file (H.264 or HEVC, with
//!   AAC sound), with a hardware encoder when one is available;
//! - [`MediaBackend::create_sound_export_sink`]: write the sound alone (AAC in
//!   M4A, WAV, MP3 with LAME: FFmpeg's libmp3lame when the build has it, or
//!   LAME compiled into Kadr on Android, decision record 0126), and
//!   [`MediaBackend::export_capabilities`]: what can be exported on this machine;
//! - [`MediaBackend::describe_video_stream`] and [`MediaBackend::make_video_proxy`]:
//!   judge how heavy a video is to decode, and write a small, easy-to-decode copy
//!   of its pictures for the preview (decision record 0055).
//!
//! [`sound_processing`] changes decoded sound in plain Rust, the same on every
//! platform: sample rates, speed with or without the pitch, and the clips' sound
//! effects (equaliser, echo, reverb, pitch shift; decision record 0110).
//!
//! Pictures are [`VideoFrame`]s: YUV 4:2:0 planes as videos store them, or RGBA
//! for images with transparency. Colour conversions are explicit (BT.601 / BT.709,
//! limited / full range) and exports are always BT.709. Sound is [`AudioBuffer`]s
//! (stereo, 32-bit float).
//!
//! Pictures and their sizes are always **upright**: the rotation a phone writes in
//! its videos is applied as they are decoded (decision record 0070). They are always
//! **SDR** too: HDR and BT.2020 videos are converted to BT.709 as they are decoded
//! (decision record 0072).
//!
//! ## Rules for this crate
//!
//! - Everything goes through the [`MediaBackend`] traits. The desktop backend is
//!   `FfmpegBackend` (feature `ffmpeg`, on by default); the Android backend is
//!   `MediaCodecBackend` (feature `mediacodec`, Android builds only), which uses
//!   the phone's hardware decoders and encoders. See `docs/android.md`.
//! - Hardware encoding is used when available, with an automatic fallback to the
//!   software encoder. Hardware *decoding* is not used yet: decoding on the CPU
//!   costs about 1 ms per 1080p frame (see decision record 0006).
//!
//! See `docs/architecture.md`.

pub mod audio_buffer;
pub mod backend;
pub mod compressed_video;
#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
mod dynamic_range;
pub mod error;
pub mod export_formats;
#[cfg(feature = "ffmpeg")]
mod ffmpeg;
#[cfg(feature = "lame")]
mod lame_mp3_sink;
#[cfg(feature = "mediacodec")]
mod mediacodec;
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
mod mp4_writer;
pub mod picture_shrinking;
#[cfg(any(feature = "ffmpeg", all(feature = "mediacodec", target_os = "android")))]
mod picture_turning;
pub mod sound_processing;
#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
mod sound_streaming;
pub mod test_patterns;
pub mod video_frame;
mod wav_sink;

pub use audio_buffer::AudioBuffer;
pub use backend::{
    AudioSegmentRequest, ChromaSubsampling, EncodingSpeed, ExportSink, ExportSinkSettings,
    MediaBackend, SoundExportSink, SoundExportSinkSettings, VideoEncoderPreference,
    VideoFrameSource, VideoProxyOutcome, VideoProxySettings, VideoStreamDetails,
};
pub use error::MediaError;
pub use export_formats::{
    ExportCapabilities, SoundFileFormat, VideoCodec, VideoEncoderSupport, VideoQuality,
};
#[cfg(feature = "ffmpeg")]
pub use ffmpeg::FfmpegBackend;
#[cfg(all(feature = "mediacodec", target_os = "android"))]
pub use mediacodec::MediaCodecBackend;
pub use video_frame::{VideoFrame, YuvColorSpace, YuvMatrix, YuvPicture, YuvRange};

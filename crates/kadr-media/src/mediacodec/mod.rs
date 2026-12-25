//! The Android backend: the phone's own codecs through the NDK media API
//! (`MediaCodec`, `MediaExtractor`, `MediaMuxer`). Feature `mediacodec`.
//!
//! It implements the same [`MediaBackend`](crate::MediaBackend) traits as the
//! FFmpeg backend, with the same guarantees: exact frames at any time, sound of
//! the exact requested length at any speed, MP4 files in H.264 or HEVC + AAC,
//! BT.709.
//!
//! | Job | How |
//! |---|---|
//! | Probing | `MediaExtractor` track formats; the frame rate is measured from the first frames (`frame_rate`); pictures by the `image` crate (`still_image`) |
//! | Pictures | hardware decoder in byte-buffer mode, frames copied out in their codec layout (`picture_layout`), HDR ones decoded with 10 bits (`color_tags`) and converted to SDR (decision record 0072), turned upright (`rotation`), seeking as on desktop (`media_time`) |
//! | Sound | decoder → stereo floats (`pcm`) → pitch-keeping speed change (WSOLA) → sample-rate conversion (windowed sinc); both shared with every platform in [`crate::sound_processing`] |
//! | Export | H.264 or HEVC and AAC encoders, `MediaMuxer`; sound frames stamped with the encoder's delay (`aac_timing`); the sound alone as M4A (same AAC path) or WAV (Rust); which encoders work is measured once (`export_capabilities`) |
//! | Export without re-encoding | the pictures of MP4 files copied as `MediaExtractor` reads them (`compressed_source`), those that change encoded beside them (`joined_sink`), written by Kadr's own MP4 writer (`crate::mp4_writer`, decision record 0160) |
//! | Describing pictures | codec, upright size and frame rate as probing, bit depth and colour detail from the track's profile (`stream_details`) |
//! | Proxies | decoded in order (`video_source`), shrunk by Kadr's box filter, written as all-keyframe H.264 with the phone's encoder and MP4 writer (`video_proxy`, decision record 0046); read back jumping to the frame asked for |
//!
//! The app can log how each video is read ([`MediaBackend::report_opened_videos_to`](crate::MediaBackend::report_opened_videos_to)):
//! what the file and the decoder announce, and what Kadr takes the colours for
//! (`reading_report`). One more line for each export and proxy says how long it took,
//! step by step (`writing_report`).
//!
//! The modules that do arithmetic only (`aac_timing`, `codec_waiting`,
//! `color_tags`, `frame_rate`, `media_time`, `mp4_boxes`, `pcm`, `picture_layout`,
//! `reading_report`, `rotation`, `software_decoding`, `still_image`,
//! `stream_details`, `ten_bit_decoding`, `writing_report`) are compiled on the
//! development machine too, so their tests run without a phone. The others call
//! Android and only exist when building for it. Only `extractor` and `muxer` contain
//! `unsafe` code (decision record 0042).
//!
//! See `docs/android.md`.

// On the development machine, the arithmetic modules are compiled for their tests
// only, and the Android code that calls the rest of them is absent.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

#[cfg(any(target_os = "android", test))]
mod aac_timing;
#[cfg(any(target_os = "android", test))]
mod codec_waiting;
#[cfg(any(target_os = "android", test))]
mod color_tags;
#[cfg(any(target_os = "android", test))]
mod frame_rate;
#[cfg(any(target_os = "android", test))]
mod media_time;
#[cfg(any(target_os = "android", test))]
mod mp4_boxes;
#[cfg(any(target_os = "android", test))]
mod pcm;
#[cfg(any(target_os = "android", test))]
mod picture_layout;
#[cfg(any(target_os = "android", test))]
mod reading_report;
#[cfg(any(target_os = "android", test))]
mod rotation;
#[cfg(any(target_os = "android", test))]
mod software_decoding;
#[cfg(any(target_os = "android", test))]
mod still_image;
#[cfg(any(target_os = "android", test))]
mod stream_details;
#[cfg(any(target_os = "android", test))]
mod ten_bit_decoding;
#[cfg(any(target_os = "android", test))]
mod writing_report;

#[cfg(target_os = "android")]
mod audio_segment;
#[cfg(target_os = "android")]
mod codec_support;
#[cfg(target_os = "android")]
mod compressed_source;
#[cfg(target_os = "android")]
mod encoder_output;
#[cfg(target_os = "android")]
mod export_capabilities;
#[cfg(target_os = "android")]
mod extractor;
#[cfg(target_os = "android")]
mod gpu_reading;
#[cfg(target_os = "android")]
mod joined_sink;
#[cfg(target_os = "android")]
mod mp4_sink;
#[cfg(target_os = "android")]
mod muxer;
#[cfg(target_os = "android")]
mod probe;
#[cfg(target_os = "android")]
mod sound_encoding;
#[cfg(target_os = "android")]
mod system_messages;
#[cfg(target_os = "android")]
mod video_proxy;
#[cfg(target_os = "android")]
mod video_source;

#[cfg(target_os = "android")]
pub use android_backend::MediaCodecBackend;

/// The file name, used as the name shown in the media library.
#[cfg(any(target_os = "android", test))]
fn display_name_of(file_path: &std::path::Path) -> String {
    file_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_path.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
mod android_backend {
    use std::ops::ControlFlow;
    use std::path::Path;

    use kadr_core::media_asset::{MediaAssetDescription, PictureSize};
    use kadr_core::time::Timestamp;

    use super::{
        audio_segment, compressed_source, export_capabilities, gpu_reading, joined_sink, mp4_sink,
        probe, reading_report, still_image, video_proxy, video_source,
    };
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
    use crate::lame_mp3_sink::LameMp3SoundSink;
    use crate::wav_sink::WavSoundSink;

    /// Reads and writes media files with the phone's own codecs.
    ///
    /// Hardware decoders and encoders are used when the phone has them, which is
    /// the case for H.264 and HEVC on every recent phone.
    #[derive(Debug, Default)]
    pub struct MediaCodecBackend {
        _private: (),
    }

    impl MediaCodecBackend {
        /// The backend. Nothing to initialise: Android loads its codecs on demand.
        pub fn new() -> Self {
            Self::default()
        }
    }

    impl MediaBackend for MediaCodecBackend {
        fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
            probe::probe_media_file(file_path)
        }

        fn open_video_source(
            &self,
            file_path: &Path,
        ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            self.open_video_source_as_described(file_path, None)
        }

        fn open_video_source_as_described(
            &self,
            file_path: &Path,
            described_size: Option<PictureSize>,
        ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            if still_image::picture_format_of(file_path).is_some() {
                return Ok(Box::new(still_image::StillPictureSource::open(file_path)?));
            }
            Ok(Box::new(video_source::MediaCodecVideoFrameSource::open(
                file_path,
                described_size,
            )?))
        }

        fn open_video_source_for_preview(
            &self,
            file_path: &Path,
            described_size: Option<PictureSize>,
            sufficient_longer_side: u32,
        ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            if still_image::picture_format_of(file_path).is_some() {
                return Ok(Box::new(still_image::StillPictureSource::open_reduced(
                    file_path,
                    sufficient_longer_side,
                )?));
            }
            Ok(Box::new(
                video_source::MediaCodecVideoFrameSource::open_for_preview(
                    file_path,
                    described_size,
                    sufficient_longer_side,
                )?,
            ))
        }

        fn open_video_proxy(
            &self,
            file_path: &Path,
        ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            Ok(Box::new(
                video_source::MediaCodecVideoFrameSource::open_proxy(file_path)?,
            ))
        }

        fn preview_waits_for_proxies(&self) -> bool {
            // Known once a large video was opened. Until then, nothing is said.
            gpu_reading::known_failure().is_some()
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
            Ok(Box::new(mp4_sink::MediaCodecExportSink::create(settings)?))
        }

        fn open_compressed_video(
            &self,
            file_path: &Path,
            described_size: Option<PictureSize>,
        ) -> Result<Box<dyn CompressedVideoSource>, CopyObstacle> {
            Ok(Box::new(
                compressed_source::MediaCodecCompressedSource::open(file_path, described_size)?,
            ))
        }

        fn create_joining_export_sink(
            &self,
            settings: &ExportSinkSettings,
            video: &JoinedVideo,
        ) -> Result<Box<dyn JoiningExportSink>, MediaError> {
            Ok(Box::new(joined_sink::MediaCodecJoiningSink::create(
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
                // Android has no MP3 encoder: LAME, compiled into Kadr (decision 0126).
                SoundFileFormat::Mp3 => Ok(Box::new(LameMp3SoundSink::create(settings)?)),
                SoundFileFormat::AacInM4a => {
                    Ok(Box::new(mp4_sink::MediaCodecSoundSink::create(settings)?))
                }
            }
        }

        fn export_capabilities(&self) -> ExportCapabilities {
            export_capabilities::export_capabilities()
        }

        fn describe_video_stream(
            &self,
            file_path: &Path,
        ) -> Result<VideoStreamDetails, MediaError> {
            if still_image::picture_format_of(file_path).is_some() {
                return still_image::describe_picture(file_path);
            }
            probe::describe_video_stream(file_path)
        }

        fn make_video_proxy(
            &self,
            settings: &VideoProxySettings,
            on_progress: &mut dyn FnMut(Timestamp) -> ControlFlow<()>,
        ) -> Result<VideoProxyOutcome, MediaError> {
            video_proxy::make_video_proxy(settings, on_progress)
        }

        fn report_opened_videos_to(&self, write_line: fn(&str)) {
            reading_report::send_reports_to(write_line);
        }
    }
}

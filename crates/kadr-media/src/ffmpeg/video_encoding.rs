//! Choosing and setting up the video encoder of an export (decision record 0100).
//!
//! Hardware encoders come first (NVIDIA NVENC, Intel Quick Sync, AMD AMF,
//! Apple VideoToolbox) because they are much faster, then the software
//! encoders, which work everywhere. An encoder that cannot start on this
//! machine is simply skipped.
//!
//! | Codec | Hardware | Software |
//! |---|---|---|
//! | H.264 | `h264_nvenc`, `h264_qsv`, `h264_amf`, `h264_videotoolbox` | `libx264`, then `libopenh264` |
//! | HEVC | `hevc_nvenc`, `hevc_qsv`, `hevc_amf`, `hevc_videotoolbox` | `libx265` |
//!
//! The software encoders with a constant-quality mode (libx264, libx265) get
//! a CRF for each named quality level; every other encoder, and every encoder
//! given a custom bit rate, is driven by bit rate
//! ([`ExportSinkSettings::video_bits_per_second`]).

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use kadr_core::time::FrameRate;

use crate::backend::{EncodingSpeed, ExportSinkSettings, VideoEncoderPreference};
use crate::error::MediaError;
use crate::export_formats::{VideoCodec, VideoQuality};

/// Hardware H.264 encoders, tried in this order.
const HARDWARE_H264_ENCODERS: [&str; 4] =
    ["h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox"];
/// Software H.264 encoders, tried after the hardware ones (or alone).
const SOFTWARE_H264_ENCODERS: [&str; 2] = ["libx264", "libopenh264"];
/// Hardware HEVC encoders, tried in this order.
const HARDWARE_HEVC_ENCODERS: [&str; 4] =
    ["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_videotoolbox"];
/// The software HEVC encoder.
const SOFTWARE_HEVC_ENCODERS: [&str; 1] = ["libx265"];

/// One keyframe every this many seconds, so the file can be cut and seeked easily.
const SECONDS_BETWEEN_KEYFRAMES: u32 = 2;
/// With a custom bit rate, the most the rate may rise above it for a moment…
const PEAK_BIT_RATE_FACTOR: f64 = 1.5;
/// …and the size of the window it is averaged over, in seconds of the average.
const RATE_BUFFER_SECONDS: f64 = 2.0;
/// What encoding fast adds to a constant-quality CRF: the faster presets would
/// otherwise make larger files for the same quality.
const FAST_CRF_INCREASE: u8 = 3;

/// The hardware encoders of `codec`, in the order they are tried.
pub(super) fn hardware_encoders(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &HARDWARE_H264_ENCODERS,
        VideoCodec::Hevc => &HARDWARE_HEVC_ENCODERS,
    }
}

/// The software encoders of `codec`, in the order they are tried.
pub(super) fn software_encoders(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &SOFTWARE_H264_ENCODERS,
        VideoCodec::Hevc => &SOFTWARE_HEVC_ENCODERS,
    }
}

/// The encoders to try, in order.
pub(super) fn video_encoder_candidates(
    codec: VideoCodec,
    preference: VideoEncoderPreference,
) -> Vec<&'static str> {
    match preference {
        VideoEncoderPreference::HardwareFirst => hardware_encoders(codec)
            .iter()
            .chain(software_encoders(codec))
            .copied()
            .collect(),
        VideoEncoderPreference::SoftwareOnly => software_encoders(codec).to_vec(),
    }
}

/// A video encoder that works here.
pub(super) struct StartedEncoder {
    pub(super) codec: ffmpeg::Codec,
    /// Its FFmpeg name.
    pub(super) name: &'static str,
    pub(super) encoder: ffmpeg::encoder::Video,
    /// The layout of the pictures it takes.
    pub(super) pixel_format: ffmpeg::format::Pixel,
}

/// Tries each candidate encoder of `settings` until one starts.
pub(super) fn start_first_working_encoder(
    settings: &ExportSinkSettings,
    needs_global_header: bool,
) -> Result<StartedEncoder, MediaError> {
    let mut tried_encoder_names = Vec::new();
    for name in video_encoder_candidates(settings.video_codec, settings.video_encoder_preference) {
        let Some(codec) = ffmpeg::encoder::find_by_name(name) else {
            continue;
        };
        tried_encoder_names.push(name.to_string());
        if let Some((encoder, pixel_format)) =
            open_video_encoder(codec, name, settings, needs_global_header)
        {
            return Ok(StartedEncoder {
                codec,
                name,
                encoder,
                pixel_format,
            });
        }
    }
    Err(MediaError::NoUsableVideoEncoder {
        codec_name: settings.video_codec.display_name().to_string(),
        tried_encoder_names,
        hint: missing_encoder_hint(settings.video_codec),
    })
}

/// What to check when no encoder of `codec` starts.
fn missing_encoder_hint(codec: VideoCodec) -> String {
    match codec {
        VideoCodec::H264 => "check that FFmpeg was built with libx264".to_string(),
        VideoCodec::Hevc => "HEVC needs a hardware encoder (NVIDIA, Intel, AMD, Apple) or an \
                             FFmpeg built with libx265; export in H.264 instead"
            .to_string(),
    }
}

/// The frame duration as an FFmpeg time base (for 30000/1001 fps: 1001/30000 s).
pub(super) fn frame_duration_time_base(frame_rate: FrameRate) -> Rational {
    Rational::new(
        frame_rate.denominator() as i32,
        frame_rate.numerator() as i32,
    )
}

/// The constant-quality CRF of libx264 or libx265 for a named level, or
/// `None` for a custom bit rate (and for encoders without one).
fn constant_quality_crf(
    encoder_name: &str,
    quality: VideoQuality,
    encoding_speed: EncodingSpeed,
) -> Option<u8> {
    // x265's CRF scale sits about 5 above x264's for the same pictures.
    let (smaller, recommended, higher) = match encoder_name {
        "libx264" => (26, 20, 17),
        "libx265" => (31, 25, 22),
        _ => return None,
    };
    let crf = match quality {
        VideoQuality::Smaller => smaller,
        VideoQuality::Recommended => recommended,
        VideoQuality::Higher => higher,
        VideoQuality::CustomBitRate { .. } => return None,
    };
    Some(match encoding_speed {
        EncodingSpeed::Balanced => crf,
        EncodingSpeed::Fast => crf + FAST_CRF_INCREASE,
    })
}

/// Whether the encoder is driven by bit rate with these settings.
fn is_driven_by_bit_rate(encoder_name: &str, settings: &ExportSinkSettings) -> bool {
    constant_quality_crf(
        encoder_name,
        settings.video_quality,
        settings.encoding_speed,
    )
    .is_none()
}

/// Encoder options for the requested quality and speed.
fn video_encoder_options(
    encoder_name: &str,
    settings: &ExportSinkSettings,
) -> ffmpeg::Dictionary<'static> {
    let mut options = ffmpeg::Dictionary::new();
    let is_fast = settings.encoding_speed == EncodingSpeed::Fast;
    match encoder_name {
        "libx264" => options.set("preset", if is_fast { "veryfast" } else { "medium" }),
        // x265 is far slower than x264: on the desktop PC, 10 s of 1080p took
        // 4 s with x264 "medium", 137 s with x265 "superfast" and 212 s with
        // "fast" (decision record 0100). Hardware HEVC comes first.
        "libx265" => {
            options.set("preset", if is_fast { "ultrafast" } else { "superfast" });
            // x265 writes its settings on the error output otherwise.
            options.set("x265-params", "log-level=error");
        }
        "h264_nvenc" | "hevc_nvenc" => options.set("preset", if is_fast { "p2" } else { "p5" }),
        "h264_qsv" | "hevc_qsv" => {
            options.set("preset", if is_fast { "veryfast" } else { "medium" })
        }
        "h264_amf" | "hevc_amf" => {
            options.set("quality", if is_fast { "speed" } else { "balanced" })
        }
        _ => {}
    }
    if let Some(crf) = constant_quality_crf(
        encoder_name,
        settings.video_quality,
        settings.encoding_speed,
    ) {
        options.set("crf", &crf.to_string());
    } else if settings.video_quality.is_custom_bit_rate() {
        let bits_per_second = settings.video_bits_per_second() as f64;
        options.set(
            "maxrate",
            &((bits_per_second * PEAK_BIT_RATE_FACTOR).round() as u64).to_string(),
        );
        options.set(
            "bufsize",
            &((bits_per_second * RATE_BUFFER_SECONDS).round() as u64).to_string(),
        );
    }
    options
}

/// YUV 4:2:0 if the encoder accepts it (most compatible), otherwise NV12.
fn choose_pixel_format(codec: &ffmpeg::codec::Video) -> ffmpeg::format::Pixel {
    let supported_formats: Vec<ffmpeg::format::Pixel> =
        codec.formats().map(Iterator::collect).unwrap_or_default();
    [ffmpeg::format::Pixel::YUV420P, ffmpeg::format::Pixel::NV12]
        .into_iter()
        .find(|preferred_format| {
            supported_formats.is_empty() || supported_formats.contains(preferred_format)
        })
        .unwrap_or(ffmpeg::format::Pixel::YUV420P)
}

/// Configures and opens one video encoder; `None` if it cannot start here.
pub(super) fn open_video_encoder(
    codec: ffmpeg::Codec,
    encoder_name: &str,
    settings: &ExportSinkSettings,
    needs_global_header: bool,
) -> Option<(ffmpeg::encoder::Video, ffmpeg::format::Pixel)> {
    let pixel_format = choose_pixel_format(&codec.video().ok()?);
    let mut encoder = ffmpeg::codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()
        .ok()?;
    encoder.set_width(settings.width_in_pixels);
    encoder.set_height(settings.height_in_pixels);
    encoder.set_format(pixel_format);
    encoder.set_time_base(frame_duration_time_base(settings.frame_rate));
    encoder.set_frame_rate(Some(Rational::new(
        settings.frame_rate.numerator() as i32,
        settings.frame_rate.denominator() as i32,
    )));
    let frames_per_keyframe = (settings.frame_rate.as_frames_per_second().round() as u32).max(1)
        * SECONDS_BETWEEN_KEYFRAMES;
    encoder.set_gop(frames_per_keyframe);
    // Tell players exactly how to read the colours (HD standard), instead of
    // letting them guess.
    encoder.set_colorspace(ffmpeg::color::Space::BT709);
    encoder.set_color_primaries(ffmpeg::color::Primaries::BT709);
    encoder.set_color_transfer_characteristic(ffmpeg::color::TransferCharacteristic::BT709);
    encoder.set_color_range(ffmpeg::color::Range::MPEG);
    if is_driven_by_bit_rate(encoder_name, settings) {
        let bits_per_second = usize::try_from(settings.video_bits_per_second()).ok()?;
        encoder.set_bit_rate(bits_per_second);
    }
    // Each keyframe stands alone: no picture before it is needed by those after it, so
    // that a later export can copy the video from there (decision record 0160).
    let mut flags = ffmpeg::codec::Flags::CLOSED_GOP;
    if needs_global_header {
        flags |= ffmpeg::codec::Flags::GLOBAL_HEADER;
    }
    encoder.set_flags(flags);
    let opened_encoder = encoder
        .open_with(video_encoder_options(encoder_name, settings))
        .ok()?;
    Some((opened_encoder, pixel_format))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn settings(quality: VideoQuality, encoding_speed: EncodingSpeed) -> ExportSinkSettings {
        ExportSinkSettings {
            output_path: PathBuf::from("out.mp4"),
            width_in_pixels: 1920,
            height_in_pixels: 1080,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: 48_000,
            video_codec: VideoCodec::H264,
            video_quality: quality,
            video_encoder_preference: VideoEncoderPreference::HardwareFirst,
            encoding_speed,
        }
    }

    #[test]
    fn software_only_never_tries_hardware_encoders() {
        assert_eq!(
            video_encoder_candidates(VideoCodec::H264, VideoEncoderPreference::SoftwareOnly),
            vec!["libx264", "libopenh264"]
        );
        assert_eq!(
            video_encoder_candidates(VideoCodec::H264, VideoEncoderPreference::HardwareFirst)[0],
            "h264_nvenc"
        );
        assert_eq!(
            video_encoder_candidates(VideoCodec::Hevc, VideoEncoderPreference::HardwareFirst),
            vec![
                "hevc_nvenc",
                "hevc_qsv",
                "hevc_amf",
                "hevc_videotoolbox",
                "libx265"
            ]
        );
        assert_eq!(
            video_encoder_candidates(VideoCodec::Hevc, VideoEncoderPreference::SoftwareOnly),
            vec!["libx265"]
        );
    }

    #[test]
    fn ntsc_frame_rate_gives_an_exact_time_base() {
        let time_base = frame_duration_time_base(FrameRate::FPS_29_97);
        assert_eq!(
            (time_base.numerator(), time_base.denominator()),
            (1_001, 30_000)
        );
    }

    #[test]
    fn named_levels_are_constant_quality_for_x264_and_x265_only() {
        let recommended = settings(VideoQuality::Recommended, EncodingSpeed::Balanced);
        assert_eq!(
            constant_quality_crf(
                "libx264",
                recommended.video_quality,
                EncodingSpeed::Balanced
            ),
            Some(20)
        );
        assert_eq!(
            constant_quality_crf("libx264", recommended.video_quality, EncodingSpeed::Fast),
            Some(23)
        );
        assert_eq!(
            constant_quality_crf("libx265", VideoQuality::Higher, EncodingSpeed::Balanced),
            Some(22)
        );
        assert!(!is_driven_by_bit_rate("libx264", &recommended));
        assert!(is_driven_by_bit_rate("h264_nvenc", &recommended));
        let custom = settings(
            VideoQuality::CustomBitRate {
                bits_per_second: 4_000_000,
            },
            EncodingSpeed::Balanced,
        );
        assert!(is_driven_by_bit_rate("libx264", &custom));
        let options = video_encoder_options("libx264", &custom);
        assert_eq!(options.get("maxrate"), Some("6000000"));
        assert_eq!(options.get("bufsize"), Some("8000000"));
        assert_eq!(options.get("crf"), None);
    }
}

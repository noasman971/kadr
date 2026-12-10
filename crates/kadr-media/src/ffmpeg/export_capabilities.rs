//! What the FFmpeg backend can export on this machine (decision record 0100).
//!
//! A hardware encoder only says whether it works by starting: each candidate
//! of each codec is started once on a small picture and closed again. That
//! takes a fraction of a second (NVENC and Quick Sync open a session on the
//! graphics card), so it is done once per program and kept.

use std::path::PathBuf;
use std::sync::OnceLock;

use ffmpeg_next as ffmpeg;
use kadr_core::time::FrameRate;

use super::audio_track::SoundEncoder;
use super::video_encoding::{hardware_encoders, open_video_encoder, software_encoders};
use crate::backend::{EncodingSpeed, ExportSinkSettings, VideoEncoderPreference};
use crate::export_formats::{
    ExportCapabilities, SoundFileFormat, VideoCodec, VideoEncoderSupport, VideoQuality,
};

/// The picture encoders are tried on: 1280 × 720 at 30 fps, which every
/// hardware encoder takes.
const PROBE_WIDTH_IN_PIXELS: u32 = 1_280;
const PROBE_HEIGHT_IN_PIXELS: u32 = 720;

/// What was found, once per program.
static EXPORT_CAPABILITIES: OnceLock<ExportCapabilities> = OnceLock::new();

/// What this machine's FFmpeg can export, measured the first time.
pub(super) fn export_capabilities() -> ExportCapabilities {
    EXPORT_CAPABILITIES
        .get_or_init(measure_export_capabilities)
        .clone()
}

fn measure_export_capabilities() -> ExportCapabilities {
    let mut sound_file_formats = vec![SoundFileFormat::AacInM4a, SoundFileFormat::Wav];
    if SoundEncoder::Mp3.find().is_some() {
        sound_file_formats.push(SoundFileFormat::Mp3);
    }
    ExportCapabilities {
        video_encoders: VideoCodec::ALL
            .into_iter()
            .map(video_encoder_support)
            .collect(),
        sound_file_formats,
    }
}

/// Starts every encoder of `codec` once and keeps those that start.
fn video_encoder_support(codec: VideoCodec) -> VideoEncoderSupport {
    let settings = probe_settings(codec);
    let starts = |encoder_name: &str| {
        ffmpeg::encoder::find_by_name(encoder_name).is_some_and(|ffmpeg_codec| {
            open_video_encoder(ffmpeg_codec, encoder_name, &settings, true).is_some()
        })
    };
    let working_hardware: Vec<String> = hardware_encoders(codec)
        .iter()
        .filter(|name| starts(name))
        .map(|name| (*name).to_string())
        .collect();
    let software_encoder_name = software_encoders(codec)
        .iter()
        .find(|name| starts(name))
        .map(|name| (*name).to_string());
    let missing_software_encoder = software_encoder_name.is_none().then(|| {
        format!(
            "this FFmpeg build has no {}",
            software_encoders(codec).join(" or ")
        )
    });
    let mut working_encoder_names = working_hardware;
    working_encoder_names.extend(software_encoder_name.clone());
    VideoEncoderSupport {
        codec,
        working_encoder_names,
        software_encoder_name,
        missing_software_encoder,
    }
}

/// A small export, never written: the encoders are only started.
fn probe_settings(codec: VideoCodec) -> ExportSinkSettings {
    ExportSinkSettings {
        output_path: PathBuf::new(),
        width_in_pixels: PROBE_WIDTH_IN_PIXELS,
        height_in_pixels: PROBE_HEIGHT_IN_PIXELS,
        frame_rate: FrameRate::FPS_30,
        audio_sample_rate_in_hertz: 48_000,
        video_codec: codec,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference: VideoEncoderPreference::HardwareFirst,
        encoding_speed: EncodingSpeed::Fast,
    }
}

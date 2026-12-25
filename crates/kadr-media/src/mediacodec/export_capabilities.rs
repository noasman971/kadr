//! What the phone can export (decision record 0100): which encoders of each
//! video codec start, and whether it has an AAC encoder for M4A sound. WAV and
//! MP3 are written by Kadr itself (decision records 0102 and 0126).
//!
//! An encoder only says whether it works by starting: the one Android prefers
//! and Android's own software ones are each started once on a small picture
//! and closed again. That is done once per program and kept.

use std::path::PathBuf;
use std::sync::OnceLock;

use kadr_core::time::FrameRate;

use super::mp4_sink::{
    is_android_software_codec, name_of_working_video_encoder, software_video_encoders,
};
use super::sound_encoding::has_aac_encoder;
use crate::backend::{EncodingSpeed, ExportSinkSettings, VideoEncoderPreference};
use crate::export_formats::{
    ExportCapabilities, SoundFileFormat, VideoCodec, VideoEncoderSupport, VideoQuality,
};

/// The picture encoders are tried on: 1280 × 720 at 30 fps, which every
/// phone encoder takes.
const PROBE_WIDTH_IN_PIXELS: u32 = 1_280;
const PROBE_HEIGHT_IN_PIXELS: u32 = 720;
/// The sample rate the settings carry (the AAC encoder is not started here).
const PROBE_SAMPLE_RATE_IN_HERTZ: u32 = 48_000;

/// What was found, once per program.
static EXPORT_CAPABILITIES: OnceLock<ExportCapabilities> = OnceLock::new();

/// What this phone can export, measured the first time.
pub(super) fn export_capabilities() -> ExportCapabilities {
    EXPORT_CAPABILITIES
        .get_or_init(measure_export_capabilities)
        .clone()
}

fn measure_export_capabilities() -> ExportCapabilities {
    let mut sound_file_formats = Vec::new();
    if has_aac_encoder() {
        sound_file_formats.push(SoundFileFormat::AacInM4a);
    }
    sound_file_formats.push(SoundFileFormat::Wav);
    sound_file_formats.push(SoundFileFormat::Mp3);
    ExportCapabilities {
        video_encoders: VideoCodec::ALL
            .into_iter()
            .map(video_encoder_support)
            .collect(),
        sound_file_formats,
    }
}

/// Starts the encoder Android prefers for `codec`, and its own software ones,
/// and keeps those that start: the hardware one first.
fn video_encoder_support(codec: VideoCodec) -> VideoEncoderSupport {
    let settings = probe_settings(codec);
    let software_encoder_name = software_video_encoders(codec)
        .iter()
        .find_map(|name| name_of_working_video_encoder(Some(name), &settings));
    let hardware_encoder_name = name_of_working_video_encoder(None, &settings)
        .filter(|name| !is_android_software_codec(name));
    let missing_software_encoder = software_encoder_name.is_none().then(|| {
        format!(
            "this device has no software {} encoder ({})",
            codec.display_name(),
            software_video_encoders(codec).join(" or ")
        )
    });
    let mut working_encoder_names: Vec<String> = hardware_encoder_name.into_iter().collect();
    working_encoder_names.extend(software_encoder_name.clone());
    VideoEncoderSupport {
        codec,
        working_encoder_names,
        software_encoder_name,
        missing_software_encoder,
    }
}

/// Settings of a small export in `codec` (no file is written).
fn probe_settings(codec: VideoCodec) -> ExportSinkSettings {
    ExportSinkSettings {
        output_path: PathBuf::new(),
        width_in_pixels: PROBE_WIDTH_IN_PIXELS,
        height_in_pixels: PROBE_HEIGHT_IN_PIXELS,
        frame_rate: FrameRate::FPS_30,
        audio_sample_rate_in_hertz: PROBE_SAMPLE_RATE_IN_HERTZ,
        video_codec: codec,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference: VideoEncoderPreference::HardwareFirst,
        encoding_speed: EncodingSpeed::Balanced,
    }
}

//! What the FFmpeg backend can export on this machine (decision record 0100).
//!
//! A hardware encoder only says whether it works by starting: each candidate
//! of each codec is started once on a small picture and closed again. That
//! takes a fraction of a second (NVENC and Quick Sync open a session on the
//! graphics card), so it is done once per program and kept.
//!
//! Encoders of different makes are started at the same time (decision record 0078),
//! those of one make in turn: a graphics card takes few sessions at once. One that
//! does not start then is tried again alone, so that no encoder is missed because
//! another was starting.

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
        video_encoders: video_encoder_support(&encoder_starts),
        sound_file_formats,
    }
}

/// Starts an encoder on a small picture, and closes it. `false` when this FFmpeg does
/// not have it, or when it does not work here.
fn encoder_starts(codec: VideoCodec, encoder_name: &str) -> bool {
    ffmpeg::encoder::find_by_name(encoder_name).is_some_and(|ffmpeg_codec| {
        open_video_encoder(ffmpeg_codec, encoder_name, &probe_settings(codec), true).is_some()
    })
}

/// Whether an encoder of a codec starts.
type StartsEncoder<'a> = &'a (dyn Fn(VideoCodec, &str) -> bool + Sync);

/// The hardware encoders of one make: at most one for each codec.
fn hardware_encoders_by_make() -> Vec<Vec<(VideoCodec, &'static str)>> {
    let make_count = VideoCodec::ALL
        .into_iter()
        .map(|codec| hardware_encoders(codec).len())
        .max()
        .unwrap_or(0);
    // Each codec lists the makes in the same order.
    (0..make_count)
        .map(|make| {
            VideoCodec::ALL
                .into_iter()
                .filter_map(|codec| Some((codec, *hardware_encoders(codec).get(make)?)))
                .collect()
        })
        .collect()
}

/// A hardware encoder, and whether it has started.
type TriedEncoder = (VideoCodec, &'static str, bool);

/// Starts the hardware encoders of all makes at once.
fn try_hardware_encoders(starts: StartsEncoder<'_>) -> Vec<TriedEncoder> {
    std::thread::scope(|scope| {
        let makes: Vec<_> = hardware_encoders_by_make()
            .into_iter()
            .map(|encoders| {
                scope.spawn(move || {
                    encoders
                        .into_iter()
                        .map(|(codec, name)| (codec, name, starts(codec, name)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        makes
            .into_iter()
            .flat_map(|make| make.join().unwrap_or_default())
            .collect()
    })
}

/// Starts every encoder and keeps, for each codec, those that start.
fn video_encoder_support(starts: StartsEncoder<'_>) -> Vec<VideoEncoderSupport> {
    let find_software = || VideoCodec::ALL.map(|codec| software_encoder(codec, starts));
    let (tried_hardware, software) = std::thread::scope(|scope| {
        let software = scope.spawn(find_software);
        (try_hardware_encoders(starts), software.join())
    });
    // A search that panicked is made again here, where its panic is seen.
    let software = software.unwrap_or_else(|_| find_software());
    // Every thread has ended: those that did not start are now alone.
    let working_hardware: Vec<&str> = tried_hardware
        .into_iter()
        .filter(|&(codec, name, has_started)| has_started || starts(codec, name))
        .map(|(_, name, _)| name)
        .collect();
    VideoCodec::ALL
        .into_iter()
        .zip(software)
        .map(|(codec, software_encoder_name)| {
            let mut working_encoder_names: Vec<String> = hardware_encoders(codec)
                .iter()
                .filter(|name| working_hardware.contains(name))
                .map(|name| (*name).to_string())
                .collect();
            working_encoder_names.extend(software_encoder_name.clone());
            let missing_software_encoder = software_encoder_name.is_none().then(|| {
                format!(
                    "this FFmpeg build has no {}",
                    software_encoders(codec).join(" or ")
                )
            });
            VideoEncoderSupport {
                codec,
                working_encoder_names,
                software_encoder_name,
                missing_software_encoder,
            }
        })
        .collect()
}

/// The software encoder of `codec` that starts first, in the order they are tried.
fn software_encoder(codec: VideoCodec, starts: StartsEncoder<'_>) -> Option<String> {
    software_encoders(codec)
        .iter()
        .find(|name| starts(codec, name))
        .map(|name| (*name).to_string())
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    /// The names of the encoders found for a codec.
    fn names_of(support: &[VideoEncoderSupport], codec: VideoCodec) -> Vec<&str> {
        support
            .iter()
            .filter(|support| support.codec == codec)
            .flat_map(|support| &support.working_encoder_names)
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn encoders_are_kept_in_the_order_they_are_tried() {
        let support = video_encoder_support(&|_, name| {
            // The first makes take longer: they still come first.
            if name.ends_with("nvenc") {
                std::thread::sleep(Duration::from_millis(30));
            }
            !name.ends_with("amf") && name != "libx264"
        });
        assert_eq!(
            names_of(&support, VideoCodec::H264),
            ["h264_nvenc", "h264_qsv", "h264_videotoolbox", "libopenh264"]
        );
        assert_eq!(
            names_of(&support, VideoCodec::Hevc),
            ["hevc_nvenc", "hevc_qsv", "hevc_videotoolbox", "libx265"]
        );
        assert_eq!(
            support[0].software_encoder_name.as_deref(),
            Some("libopenh264")
        );
        assert_eq!(support[0].missing_software_encoder, None);
    }

    #[test]
    fn an_encoder_that_only_starts_alone_is_found() {
        let starting = AtomicUsize::new(0);
        let support = video_encoder_support(&|_, name| {
            let is_alone = starting.fetch_add(1, Ordering::SeqCst) == 0;
            std::thread::sleep(Duration::from_millis(20));
            starting.fetch_sub(1, Ordering::SeqCst);
            // As a card that refuses a session while another program starts one.
            is_alone || !name.ends_with("qsv")
        });
        assert!(names_of(&support, VideoCodec::H264).contains(&"h264_qsv"));
        assert!(names_of(&support, VideoCodec::Hevc).contains(&"hevc_qsv"));
    }

    #[test]
    fn two_encoders_of_one_make_never_start_together() {
        let starting = Mutex::new(Vec::<String>::new());
        let clashes = Mutex::new(Vec::<String>::new());
        video_encoder_support(&|_, name| {
            let make = name
                .split_once('_')
                .map_or(name, |(_, make)| make)
                .to_string();
            {
                let mut starting = starting.lock().unwrap();
                if starting.contains(&make) {
                    clashes.lock().unwrap().push(make.clone());
                }
                starting.push(make.clone());
            }
            std::thread::sleep(Duration::from_millis(5));
            starting.lock().unwrap().retain(|other| *other != make);
            false
        });
        assert_eq!(*clashes.lock().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_missing_software_encoder_is_said() {
        let support = video_encoder_support(&|_, _| false);
        assert!(names_of(&support, VideoCodec::Hevc).is_empty());
        assert_eq!(
            support[1].missing_software_encoder.as_deref(),
            Some("this FFmpeg build has no libx265")
        );
    }
}

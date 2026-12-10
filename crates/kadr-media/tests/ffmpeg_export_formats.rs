//! The export formats with FFmpeg (decision records 0100 and 0102): HEVC
//! videos, quality levels and custom bit rates, and the sound alone in M4A,
//! WAV and MP3, each read back to check its pictures, its length and that its
//! beeps stay in place.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::media_asset::MediaKind;
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_media::test_patterns::{
    BeepPattern, find_beep_starts, frame_index_barcode_yuv, read_frame_index_barcode,
};
use kadr_media::{
    AudioSegmentRequest, EncodingSpeed, ExportSinkSettings, FfmpegBackend, MediaBackend,
    SoundExportSinkSettings, SoundFileFormat, VideoCodec, VideoEncoderPreference, VideoFrame,
    VideoQuality, YuvColorSpace, YuvPicture,
};

const SAMPLE_RATE: u32 = 48_000;
const BEEP_FREQUENCY: f32 = 1_000.0;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
/// Allowed error on beep positions, as in `ffmpeg_round_trip.rs`.
const BEEP_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(10);
/// How far a file's length may be from the sound written: one AAC or MP3
/// frame of padding at most.
const LENGTH_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(30);

fn backend() -> FfmpegBackend {
    FfmpegBackend::new().unwrap()
}

fn beeps(duration: TimeSpan) -> BeepPattern {
    BeepPattern::every_second(
        BEEP_FREQUENCY,
        0.5,
        duration,
        TimeSpan::from_milliseconds(100),
    )
}

fn video_settings(
    output_path: &Path,
    codec: VideoCodec,
    quality: VideoQuality,
    preference: VideoEncoderPreference,
) -> ExportSinkSettings {
    ExportSinkSettings {
        output_path: output_path.to_path_buf(),
        width_in_pixels: WIDTH,
        height_in_pixels: HEIGHT,
        frame_rate: FrameRate::FPS_30,
        audio_sample_rate_in_hertz: SAMPLE_RATE,
        video_codec: codec,
        video_quality: quality,
        video_encoder_preference: preference,
        encoding_speed: EncodingSpeed::Fast,
    }
}

/// Writes `duration` of barcodes and beeps with `settings`; returns the encoder used.
fn write_barcode_video(settings: &ExportSinkSettings, duration: TimeSpan) -> String {
    let mut sink = backend().create_export_sink(settings).unwrap();
    let encoder_name = sink.video_encoder_name().to_string();
    for frame_index in 0..settings.frame_rate.frame_count_covering(duration) {
        let frame_number = u32::try_from(frame_index).unwrap();
        sink.write_video_frame(&frame_index_barcode_yuv(WIDTH, HEIGHT, frame_number))
            .unwrap();
    }
    sink.write_audio(&beeps(duration).render(SAMPLE_RATE, duration))
        .unwrap();
    sink.finish().unwrap();
    encoder_name
}

/// A picture of noise, different at every frame: what no encoder can shrink,
/// so file sizes follow the bit rate and the quality.
fn noise_frame(frame_index: u64) -> VideoFrame {
    let mut state = frame_index.wrapping_mul(6_364_136_223_846_793_005) | 1;
    let mut next_byte = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 56) as u8
    };
    let luma: Vec<u8> = (0..WIDTH * HEIGHT).map(|_| next_byte()).collect();
    let chroma_size = (WIDTH / 2) * (HEIGHT / 2);
    let u: Vec<u8> = (0..chroma_size).map(|_| 96 + next_byte() / 4).collect();
    let v: Vec<u8> = (0..chroma_size).map(|_| 96 + next_byte() / 4).collect();
    VideoFrame::Yuv420(
        YuvPicture::from_planes(WIDTH, HEIGHT, luma, u, v, YuvColorSpace::BT709_LIMITED).unwrap(),
    )
}

/// Seconds of noise each quality test writes: rate control needs a few
/// seconds to settle on its average.
const NOISE_SECONDS: u64 = 6;

/// Writes six seconds of noise with `quality` and libx264; returns the file size.
fn noise_video_size(directory: &Path, name: &str, quality: VideoQuality) -> u64 {
    let output_path = directory.join(name);
    let mut settings = video_settings(
        &output_path,
        VideoCodec::H264,
        quality,
        VideoEncoderPreference::SoftwareOnly,
    );
    settings.encoding_speed = EncodingSpeed::Balanced;
    let mut sink = backend().create_export_sink(&settings).unwrap();
    for frame_index in 0..NOISE_SECONDS * 30 {
        sink.write_video_frame(&noise_frame(frame_index)).unwrap();
    }
    sink.finish().unwrap();
    std::fs::metadata(&output_path).unwrap().len()
}

/// Where the beeps start in a file's sound, from its start to `duration`.
fn beep_starts_in(file_path: &Path, duration: TimeSpan) -> Vec<Timestamp> {
    let sound = backend()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: file_path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO + duration,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: usize::try_from(
                duration.ticks() * u64::from(SAMPLE_RATE) / TICKS_PER_SECOND,
            )
            .unwrap(),
        })
        .unwrap();
    find_beep_starts(&sound, BEEP_FREQUENCY)
}

fn assert_beeps_every_second(found: &[Timestamp], count: u64, context: &str) {
    assert_eq!(found.len() as u64, count, "{context}: {found:?}");
    for (second, beep) in (0..count).zip(found) {
        let expected = Timestamp::ZERO + TimeSpan::from_whole_seconds(second);
        assert!(
            beep.ticks().abs_diff(expected.ticks()) <= BEEP_TOLERANCE.ticks(),
            "{context}: beep at {beep}, expected {expected}"
        );
    }
}

/// Whether the file's bytes hold `four_character_code` (an MP4 box or sample
/// entry type).
fn file_contains(file_path: &Path, four_character_code: &[u8; 4]) -> bool {
    std::fs::read(file_path)
        .unwrap()
        .windows(4)
        .any(|window| window == four_character_code)
}

fn read_every_barcode(file_path: &Path, frame_count: u64) {
    let mut source = backend().open_video_source(file_path).unwrap();
    for frame_index in 0..frame_count {
        let time = FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let frame = source.frame_at(time).unwrap();
        assert_eq!(
            u64::from(read_frame_index_barcode(&frame)),
            frame_index,
            "frame {frame_index} of {}",
            file_path.display()
        );
    }
}

/// Whether this FFmpeg can write `codec` with `preference`; says why not otherwise.
fn can_export(codec: VideoCodec, preference: VideoEncoderPreference) -> bool {
    match backend()
        .export_capabilities()
        .video_unavailability_reason(codec, preference)
    {
        None => true,
        Some(reason) => {
            eprintln!("skipped: {reason}");
            false
        }
    }
}

#[test]
fn the_capabilities_name_the_encoders_that_start() {
    let capabilities = backend().export_capabilities();
    let h264 = capabilities
        .video_encoder_support(VideoCodec::H264)
        .unwrap();
    assert_eq!(h264.software_encoder_name.as_deref(), Some("libx264"));
    assert_eq!(h264.working_encoder_names.last().unwrap(), "libx264");
    assert!(
        capabilities
            .video_encoder_support(VideoCodec::Hevc)
            .is_some()
    );
    for format in [SoundFileFormat::AacInM4a, SoundFileFormat::Wav] {
        assert!(
            capabilities.sound_file_formats.contains(&format),
            "{format:?}"
        );
    }
    eprintln!("{capabilities:#?}");
}

#[test]
fn an_hevc_video_with_libx265_reads_back_frame_by_frame_and_is_tagged_hvc1() {
    if !can_export(VideoCodec::Hevc, VideoEncoderPreference::SoftwareOnly) {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let output_path = directory.path().join("hevc.mp4");
    let duration = TimeSpan::from_whole_seconds(3);
    let settings = video_settings(
        &output_path,
        VideoCodec::Hevc,
        VideoQuality::Recommended,
        VideoEncoderPreference::SoftwareOnly,
    );

    let encoder_name = write_barcode_video(&settings, duration);

    assert_eq!(encoder_name, "libx265");
    let details = backend().describe_video_stream(&output_path).unwrap();
    assert_eq!(details.codec_name, "hevc");
    assert_eq!(details.frame_rate, Some(FrameRate::FPS_30));
    assert!(file_contains(&output_path, b"hvc1"));
    assert!(!file_contains(&output_path, b"hev1"));
    let description = backend().probe(&output_path).unwrap();
    assert_eq!(description.kind, MediaKind::Video);
    let length = description.duration.unwrap();
    assert!(
        length.ticks().abs_diff(duration.ticks()) <= LENGTH_TOLERANCE.ticks(),
        "{length}"
    );
    read_every_barcode(
        &output_path,
        FrameRate::FPS_30.frame_count_covering(duration),
    );
    assert_beeps_every_second(&beep_starts_in(&output_path, duration), 3, "HEVC");
}

#[test]
fn an_hevc_video_takes_the_hardware_encoder_when_one_starts() {
    if !can_export(VideoCodec::Hevc, VideoEncoderPreference::HardwareFirst) {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let output_path = directory.path().join("hevc_hardware_first.mp4");
    let duration = TimeSpan::from_whole_seconds(2);
    let expected_encoder = backend()
        .export_capabilities()
        .video_encoder_support(VideoCodec::Hevc)
        .unwrap()
        .working_encoder_names[0]
        .clone();

    let encoder_name = write_barcode_video(
        &video_settings(
            &output_path,
            VideoCodec::Hevc,
            VideoQuality::Higher,
            VideoEncoderPreference::HardwareFirst,
        ),
        duration,
    );

    assert_eq!(encoder_name, expected_encoder);
    assert_eq!(
        backend()
            .describe_video_stream(&output_path)
            .unwrap()
            .codec_name,
        "hevc"
    );
    assert!(file_contains(&output_path, b"hvc1"));
    read_every_barcode(
        &output_path,
        FrameRate::FPS_30.frame_count_covering(duration),
    );
}

#[test]
fn quality_levels_order_the_file_sizes() {
    let directory = tempfile::tempdir().unwrap();
    let smaller = noise_video_size(directory.path(), "smaller.mp4", VideoQuality::Smaller);
    let recommended = noise_video_size(
        directory.path(),
        "recommended.mp4",
        VideoQuality::Recommended,
    );
    let higher = noise_video_size(directory.path(), "higher.mp4", VideoQuality::Higher);
    assert!(
        smaller < recommended && recommended < higher,
        "{smaller} < {recommended} < {higher}"
    );
}

#[test]
fn a_custom_bit_rate_gives_a_file_of_that_rate() {
    let directory = tempfile::tempdir().unwrap();
    for bits_per_second in [1_000_000_u64, 4_000_000] {
        let size = noise_video_size(
            directory.path(),
            &format!("custom_{bits_per_second}.mp4"),
            VideoQuality::CustomBitRate { bits_per_second },
        );
        let expected = bits_per_second * NOISE_SECONDS / 8;
        let ratio = size as f64 / expected as f64;
        assert!(
            (0.75..1.25).contains(&ratio),
            "{bits_per_second} bit/s gave {size} bytes, expected about {expected}"
        );
    }
}

/// Writes three seconds of beeps as `format`; returns the encoder used.
fn write_sound_file(output_path: &Path, format: SoundFileFormat) -> String {
    let duration = TimeSpan::from_whole_seconds(3);
    let mut sink = backend()
        .create_sound_export_sink(&SoundExportSinkSettings {
            output_path: output_path.to_path_buf(),
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            format,
        })
        .unwrap();
    let encoder_name = sink.encoder_name().to_string();
    // In pieces, as the export writes it.
    let sound = beeps(duration).render(SAMPLE_RATE, duration);
    for piece in sound.interleaved_samples().chunks(2 * 1_600) {
        sink.write_audio(&kadr_media::AudioBuffer::from_interleaved_stereo(
            SAMPLE_RATE,
            piece.to_vec(),
        ))
        .unwrap();
    }
    sink.finish().unwrap();
    encoder_name
}

fn sound_file_path(directory: &Path, format: SoundFileFormat) -> PathBuf {
    directory.join(format!("sound.{}", format.file_extension()))
}

#[test]
fn every_sound_format_keeps_the_beeps_in_place() {
    let directory = tempfile::tempdir().unwrap();
    let duration = TimeSpan::from_whole_seconds(3);
    let formats = backend().export_capabilities().sound_file_formats;
    if !formats.contains(&SoundFileFormat::Mp3) {
        eprintln!("MP3 skipped: this FFmpeg build has no libmp3lame");
    }
    for format in formats {
        let output_path = sound_file_path(directory.path(), format);
        let encoder_name = write_sound_file(&output_path, format);
        let expected_encoder = match format {
            SoundFileFormat::AacInM4a => "aac",
            SoundFileFormat::Wav => "pcm_s16le",
            SoundFileFormat::Mp3 => "libmp3lame",
        };
        assert_eq!(encoder_name, expected_encoder);

        let description = backend().probe(&output_path).unwrap();
        assert_eq!(description.kind, MediaKind::Audio, "{format:?}");
        assert!(description.picture_size.is_none());
        let audio_format = description.audio_format.unwrap();
        assert_eq!(audio_format.sample_rate_in_hertz, SAMPLE_RATE, "{format:?}");
        let length = description.duration.unwrap();
        assert!(
            length.ticks().abs_diff(duration.ticks()) <= LENGTH_TOLERANCE.ticks(),
            "{format:?} lasts {length}"
        );
        assert_beeps_every_second(
            &beep_starts_in(&output_path, duration),
            3,
            format.display_name(),
        );
    }
}

#[test]
fn a_wav_file_holds_every_sample() {
    let directory = tempfile::tempdir().unwrap();
    let output_path = sound_file_path(directory.path(), SoundFileFormat::Wav);
    write_sound_file(&output_path, SoundFileFormat::Wav);
    // 44 header bytes, then 3 s of 16-bit stereo.
    assert_eq!(
        std::fs::metadata(&output_path).unwrap().len(),
        44 + 3 * u64::from(SAMPLE_RATE) * 4
    );
}

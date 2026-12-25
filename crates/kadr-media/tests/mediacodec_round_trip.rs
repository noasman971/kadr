//! MediaCodec round trips, on an Android phone or emulator: write a synthetic
//! video with the phone's encoders, then probe it, read every frame back and
//! decode its sound, checking exact frame numbers and beep times. The same checks
//! as `ffmpeg_round_trip.rs` on desktop.
//!
//! Run with `scripts/run-android-tests.ps1` (see docs/android.md). The script
//! also copies a video made on the desktop with FFmpeg (B-frames, AAC with
//! encoder delay): its path is in `KADR_DESKTOP_MADE_VIDEO` and it is checked
//! too. The script sets `KADR_REQUIRE_DESKTOP_MADE_VIDEO`, so that check fails
//! rather than being skipped when the video is missing.
//!
//! On the development machine this file compiles to an empty test program.

#![cfg(all(feature = "mediacodec", target_os = "android"))]
// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::media_asset::{MediaKind, PictureSize};
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, find_beep_starts, frame_index_barcode,
    frame_index_barcode_yuv, read_frame_index_barcode, write_test_video,
};
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, EncodingSpeed, ExportSinkSettings, MediaBackend,
    MediaCodecBackend, MediaError, SoundExportSinkSettings, SoundFileFormat, VideoCodec,
    VideoEncoderPreference, VideoFrame, VideoProxySettings, VideoQuality, YuvColorSpace,
    YuvPicture,
};

const SAMPLE_RATE: u32 = 48_000;
const BEEP_FREQUENCY: f32 = 1_000.0;
/// Allowed error on beep positions at normal speed, as on desktop.
const BEEP_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(10);
/// Allowed error when the speed changes (the time stretch moves sounds by a few
/// milliseconds, without drifting), as on desktop.
const STRETCHED_BEEP_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(20);
/// Environment variable naming a video made on the desktop by
/// `cargo run -p kadr-media --example write_test_video`.
const DESKTOP_MADE_VIDEO_VARIABLE: &str = "KADR_DESKTOP_MADE_VIDEO";
/// Set by `scripts/run-android-tests.ps1`: the desktop-made video test then
/// fails instead of being skipped when there is no such video.
const REQUIRE_DESKTOP_MADE_VIDEO_VARIABLE: &str = "KADR_REQUIRE_DESKTOP_MADE_VIDEO";

/// A barcode video with a beep at every whole second.
fn write_barcode_video(directory: &Path, frame_rate: FrameRate, seconds: u64) -> PathBuf {
    write_barcode_video_with_sound_at(directory, frame_rate, seconds, SAMPLE_RATE)
}

/// A barcode video with a beep at every whole second, its sound at
/// `sample_rate_in_hertz`.
fn write_barcode_video_with_sound_at(
    directory: &Path,
    frame_rate: FrameRate,
    seconds: u64,
    sample_rate_in_hertz: u32,
) -> PathBuf {
    let output_path = directory.join("barcode.mp4");
    let duration = TimeSpan::from_whole_seconds(seconds);
    write_test_video(
        &MediaCodecBackend::new(),
        &TestVideoDescription {
            output_path: output_path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 240,
            frame_rate,
            duration,
            audio_sample_rate_in_hertz: sample_rate_in_hertz,
            sound: BeepPattern::every_second(
                BEEP_FREQUENCY,
                0.5,
                duration,
                TimeSpan::from_milliseconds(100),
            ),
        },
    )
    .unwrap();
    output_path
}

fn assert_close(found: Timestamp, expected: Timestamp, tolerance: TimeSpan, context: &str) {
    let difference = found.ticks().abs_diff(expected.ticks());
    assert!(
        difference <= tolerance.ticks(),
        "{context}: found {found}, expected {expected}"
    );
}

/// Every frame in order, then jumps backwards, far ahead and to mid-frame times.
fn check_every_frame(video_path: &Path, frame_rate: FrameRate, frame_count: u64) {
    let mut source = MediaCodecBackend::new()
        .open_video_source(video_path)
        .unwrap();
    for frame_index in 0..frame_count {
        let frame = source
            .frame_at(frame_rate.timestamp_of_frame(frame_index))
            .unwrap();
        assert_eq!(
            u64::from(read_frame_index_barcode(&frame)),
            frame_index,
            "frame {frame_index} of {}",
            video_path.display()
        );
    }
    let last_frame = frame_count - 1;
    for frame_index in [
        frame_count * 5 / 8,
        frame_count / 8,
        last_frame,
        frame_count / 4,
        0,
    ] {
        // A millisecond into the frame: still that frame.
        let time = frame_rate.timestamp_of_frame(frame_index) + TimeSpan::from_milliseconds(1);
        let frame = source.frame_at(time).unwrap();
        assert_eq!(
            u64::from(read_frame_index_barcode(&frame)),
            frame_index,
            "jump to {time}"
        );
    }
}

/// Beeps at every whole second of a 4-second file land where they should.
fn check_sound_range(video_path: &Path) {
    let sound = MediaCodecBackend::new()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: video_path.to_path_buf(),
            source_start: Timestamp::from_milliseconds(950),
            source_end: Timestamp::from_milliseconds(3_050),
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: 100_800, // 2.1 s
        })
        .unwrap();

    assert_eq!(sound.samples_per_channel(), 100_800);
    let beep_starts = find_beep_starts(&sound, BEEP_FREQUENCY);
    assert_eq!(beep_starts.len(), 3, "{beep_starts:?}");
    for (found, expected_in_milliseconds) in beep_starts.iter().zip([50, 1_050, 2_050]) {
        assert_close(
            *found,
            Timestamp::from_milliseconds(expected_in_milliseconds),
            BEEP_TOLERANCE,
            &format!("beep in {}", video_path.display()),
        );
    }
}

#[test]
fn probing_describes_the_written_video() {
    let directory = tempfile::tempdir().unwrap();
    let video_path = write_barcode_video(directory.path(), FrameRate::FPS_30, 4);

    let description = MediaCodecBackend::new().probe(&video_path).unwrap();

    assert_eq!(description.kind, MediaKind::Video);
    assert_eq!(description.display_name, "barcode.mp4");
    assert_eq!(description.frame_rate, Some(FrameRate::FPS_30));
    let picture_size = description.picture_size.unwrap();
    assert_eq!(
        (picture_size.width_in_pixels, picture_size.height_in_pixels),
        (320, 240)
    );
    let audio_format = description.audio_format.unwrap();
    assert_eq!(
        (
            audio_format.sample_rate_in_hertz,
            audio_format.channel_count
        ),
        (SAMPLE_RATE, 2)
    );
    // Exactly the pictures' length: the sound's padded last AAC frame, which
    // would end 10.7 ms after them, is left out.
    assert_eq!(description.duration, Some(TimeSpan::from_whole_seconds(4)));
}

/// The sound may end up to one AAC frame (21 ms) after the pictures.
fn assert_duration_is_about_four_seconds(duration: TimeSpan) {
    assert!(
        duration
            .ticks()
            .abs_diff(TimeSpan::from_whole_seconds(4).ticks())
            <= TimeSpan::from_milliseconds(50).ticks(),
        "duration {duration}"
    );
}

#[test]
fn ntsc_frame_rates_are_measured_exactly() {
    let directory = tempfile::tempdir().unwrap();
    let video_path = write_barcode_video(directory.path(), FrameRate::FPS_29_97, 3);

    let description = MediaCodecBackend::new().probe(&video_path).unwrap();

    assert_eq!(description.frame_rate, Some(FrameRate::FPS_29_97));
}

#[test]
fn every_frame_is_read_back_exactly_in_order_and_out_of_order() {
    let directory = tempfile::tempdir().unwrap();
    let video_path = write_barcode_video(directory.path(), FrameRate::FPS_30, 4);

    check_every_frame(&video_path, FrameRate::FPS_30, 120);
}

#[test]
fn the_first_frame_asked_for_can_be_anywhere() {
    // The preview opens a video at the playhead, the blur analysis at the
    // selection: the first request jumps. A decoder emptied before its first
    // output forgot its set-up and gave pictures in an unknown layout.
    let directory = tempfile::tempdir().unwrap();
    let video_path = write_barcode_video(directory.path(), FrameRate::FPS_30, 4);
    let backend = MediaCodecBackend::new();

    for first_frame_index in [45, 119, 1] {
        let mut source = backend.open_video_source(&video_path).unwrap();
        for frame_index in [first_frame_index, first_frame_index - 1, 0] {
            let frame = source
                .frame_at(FrameRate::FPS_30.timestamp_of_frame(frame_index))
                .unwrap();
            assert_eq!(
                u64::from(read_frame_index_barcode(&frame)),
                frame_index,
                "frame {frame_index}, first asked for {first_frame_index}"
            );
        }
    }
}

#[test]
fn a_sound_range_is_decoded_at_its_exact_length_with_beeps_in_place() {
    let directory = tempfile::tempdir().unwrap();
    let video_path = write_barcode_video(directory.path(), FrameRate::FPS_30, 4);

    check_sound_range(&video_path);
}

#[test]
fn a_sound_handed_over_as_it_is_decoded_is_the_whole_one_in_short_pieces() {
    let directory = tempfile::tempdir().unwrap();
    let video_path =
        write_barcode_video_with_sound_at(directory.path(), FrameRate::FPS_30, 4, 44_100);
    let backend = MediaCodecBackend::new();
    // A range inside the file, then one that ends a second after it (padded).
    for (start_in_milliseconds, end_in_milliseconds, length) in
        [(950, 3_050, 16_800), (0, 5_000, 40_000)]
    {
        let request = AudioSegmentRequest {
            file_path: video_path.clone(),
            source_start: Timestamp::from_milliseconds(start_in_milliseconds),
            source_end: Timestamp::from_milliseconds(end_in_milliseconds),
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: 8_000,
            output_samples_per_channel: length,
        };
        let mut samples = Vec::new();
        let mut longest_piece = 0;
        backend
            .stream_audio_segment(&request, &mut |piece| {
                samples.extend_from_slice(piece);
                longest_piece = longest_piece.max(piece.len());
            })
            .unwrap();

        let whole = backend.decode_audio_segment(&request).unwrap();
        assert_eq!(whole.samples_per_channel(), length);
        assert!(samples == whole.interleaved_samples());
        // About a compressed frame, or a piece of silence: 0.5 s of stereo at most.
        assert!(longest_piece <= 8_192, "{longest_piece}");
    }
}

#[test]
fn a_sound_nobody_wants_any_more_is_not_decoded_to_its_end() {
    use std::ops::ControlFlow;

    let directory = tempfile::tempdir().unwrap();
    let video_path = write_barcode_video(directory.path(), FrameRate::FPS_30, 4);
    let backend = MediaCodecBackend::new();
    for speed in [
        PlaybackSpeed::NORMAL,
        PlaybackSpeed::from_fraction(2, 1).unwrap(),
    ] {
        // The end is padded with silence, which nobody wants either.
        let request = AudioSegmentRequest {
            file_path: video_path.clone(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::from_whole_seconds(4),
            speed,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: 240_000,
        };
        let mut call_count = 0;
        let mut sample_count = 0;
        backend
            .stream_audio_segment_while(&request, &mut |piece| {
                call_count += 1;
                sample_count += piece.len() / 2;
                if call_count == 3 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .unwrap();
        assert_eq!(call_count, 3);
        assert!(sample_count < SAMPLE_RATE as usize, "{sample_count}");
    }
}

#[test]
fn a_sound_range_keeps_its_start_when_the_encoder_delay_outlasts_the_margin() {
    // At 16 kHz, the AAC encoder's delay (2 048 samples) lasts 128 ms: longer
    // than the 100 ms decoded before every range, and a new decoder drops it
    // wherever it starts.
    let directory = tempfile::tempdir().unwrap();
    let video_path =
        write_barcode_video_with_sound_at(directory.path(), FrameRate::FPS_30, 4, 16_000);

    let sound = MediaCodecBackend::new()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: video_path.clone(),
            source_start: Timestamp::from_whole_seconds(1),
            source_end: Timestamp::from_whole_seconds(3),
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: 96_000, // 2 s
        })
        .unwrap();

    // The range starts with a beep, which must not lose its first milliseconds.
    let beep_starts = find_beep_starts(&sound, BEEP_FREQUENCY);
    assert_eq!(beep_starts.len(), 2, "{beep_starts:?}");
    for (found, expected_in_milliseconds) in beep_starts.iter().zip([0, 1_000]) {
        assert_close(
            *found,
            Timestamp::from_milliseconds(expected_in_milliseconds),
            BEEP_TOLERANCE,
            "beep in a 16 kHz sound",
        );
    }
}

#[test]
fn a_faster_speed_brings_the_beeps_closer_together() {
    let directory = tempfile::tempdir().unwrap();
    let video_path = write_barcode_video(directory.path(), FrameRate::FPS_30, 4);

    check_sound_from_the_start_at_twice_the_speed(&video_path);
}

/// The whole sound at 2×, from the file's very start: the first sound frames
/// (the AAC encoder's delay, moved before zero by an edit list) are decoded too.
fn check_sound_from_the_start_at_twice_the_speed(video_path: &Path) {
    let sound = MediaCodecBackend::new()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: video_path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::from_whole_seconds(4),
            speed: PlaybackSpeed::from_fraction(2, 1).unwrap(),
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: 96_000, // 2 s
        })
        .unwrap();

    let beep_starts = find_beep_starts(&sound, BEEP_FREQUENCY);
    assert_eq!(beep_starts.len(), 4, "{beep_starts:?}");
    for (found, expected_in_milliseconds) in beep_starts.iter().zip([0, 500, 1_000, 1_500]) {
        assert_close(
            *found,
            Timestamp::from_milliseconds(expected_in_milliseconds),
            STRETCHED_BEEP_TOLERANCE,
            &format!("beep at 2× in {}", video_path.display()),
        );
    }
}

#[test]
fn the_hardware_encoder_produces_a_playable_file() {
    let directory = tempfile::tempdir().unwrap();
    let backend = MediaCodecBackend::new();
    let output_path = directory.path().join("hardware.mp4");
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: output_path.clone(),
            width_in_pixels: 1280,
            height_in_pixels: 720,
            frame_rate: FrameRate::FPS_25,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::HardwareFirst,
            encoding_speed: EncodingSpeed::Balanced,
        })
        .unwrap();
    let encoder_name = sink.video_encoder_name().to_string();
    for frame_index in 0..50 {
        sink.write_video_frame(&frame_index_barcode(1280, 720, frame_index))
            .unwrap();
    }
    // No sound at all: the file must still be written.
    sink.finish().unwrap();

    let description = backend.probe(&output_path).unwrap();
    assert_eq!(description.kind, MediaKind::Video, "encoder {encoder_name}");
    check_every_frame(&output_path, FrameRate::FPS_25, 50);
    println!("automatic encoder choice on this device: {encoder_name}");
}

#[test]
fn the_export_formats_name_the_phones_encoders() {
    let capabilities = MediaCodecBackend::new().export_capabilities();

    let h264 = capabilities
        .video_encoder_support(VideoCodec::H264)
        .unwrap();
    assert!(!h264.working_encoder_names.is_empty(), "{h264:?}");
    assert!(h264.software_encoder_name.is_some(), "{h264:?}");
    // HEVC is either written, or says why not.
    match capabilities
        .video_unavailability_reason(VideoCodec::Hevc, VideoEncoderPreference::HardwareFirst)
    {
        Some(reason) => assert!(reason.contains("HEVC"), "{reason}"),
        None => println!(
            "HEVC encoders on this device: {:?}",
            capabilities
                .video_encoder_support(VideoCodec::Hevc)
                .unwrap()
                .working_encoder_names
        ),
    }
    // Android has no MP3 encoder: Kadr writes MP3 with LAME (decision record 0126).
    assert_eq!(
        capabilities.sound_file_formats,
        [
            SoundFileFormat::AacInM4a,
            SoundFileFormat::Wav,
            SoundFileFormat::Mp3
        ]
    );
}

#[test]
fn an_hevc_video_is_read_back_exactly() {
    let backend = MediaCodecBackend::new();
    let capabilities = backend.export_capabilities();
    let Some(hevc) = capabilities.video_encoder_support(VideoCodec::Hevc) else {
        panic!("no HEVC entry in {capabilities:?}");
    };
    let preference = if hevc.software_encoder_name.is_some() {
        VideoEncoderPreference::SoftwareOnly
    } else if !hevc.working_encoder_names.is_empty() {
        VideoEncoderPreference::HardwareFirst
    } else {
        println!("skipped: this device has no HEVC encoder ({hevc:?})");
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let output_path = directory.path().join("hevc.mp4");
    let duration = TimeSpan::from_whole_seconds(4);
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: output_path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 240,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: VideoCodec::Hevc,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: preference,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    let encoder_name = sink.video_encoder_name().to_string();
    for frame_index in 0..120 {
        sink.write_video_frame(&frame_index_barcode_yuv(320, 240, frame_index))
            .unwrap();
    }
    sink.write_audio(&beeps_every_second(duration).render(SAMPLE_RATE, duration))
        .unwrap();
    sink.finish().unwrap();

    let details = backend.describe_video_stream(&output_path).unwrap();
    assert_eq!(details.codec_name, "hevc", "encoder {encoder_name}");
    check_every_frame(&output_path, FrameRate::FPS_30, 120);
    check_sound_range(&output_path);
    println!("HEVC encoder used: {encoder_name}");
}

/// A beep at every whole second of `duration`.
fn beeps_every_second(duration: TimeSpan) -> BeepPattern {
    BeepPattern::every_second(
        BEEP_FREQUENCY,
        0.5,
        duration,
        TimeSpan::from_milliseconds(100),
    )
}

#[test]
fn the_sound_alone_is_written_as_m4a_wav_and_mp3() {
    let backend = MediaCodecBackend::new();
    let directory = tempfile::tempdir().unwrap();
    let duration = TimeSpan::from_whole_seconds(4);
    let sound = beeps_every_second(duration).render(SAMPLE_RATE, duration);
    for format in SoundFileFormat::ALL {
        let output_path = directory
            .path()
            .join(format!("sound.{}", format.file_extension()));
        let mut sink = backend
            .create_sound_export_sink(&SoundExportSinkSettings {
                output_path: output_path.clone(),
                audio_sample_rate_in_hertz: SAMPLE_RATE,
                format,
            })
            .unwrap();
        let encoder_name = sink.encoder_name().to_string();
        // In pieces, as the export writes it.
        for piece in sound.interleaved_samples().chunks(2 * 1_600) {
            sink.write_audio(&AudioBuffer::from_interleaved_stereo(
                SAMPLE_RATE,
                piece.to_vec(),
            ))
            .unwrap();
        }
        sink.finish().unwrap();

        let description = backend.probe(&output_path).unwrap();
        assert_eq!(
            description.kind,
            MediaKind::Audio,
            "{format:?} ({encoder_name})"
        );
        assert!(description.picture_size.is_none());
        assert_duration_is_about_four_seconds(description.duration.unwrap());
        if format == SoundFileFormat::Mp3 {
            // The LAME tag gives the exact length, as FFmpeg reads it.
            assert_close(
                Timestamp::ZERO + description.duration.unwrap(),
                Timestamp::from_milliseconds(4_000),
                TimeSpan::from_milliseconds(1),
                "the MP3's length",
            );
        }
        // Read back by Android's own decoders: an MP3's timing comes from its
        // LAME tag, which the decoder and the framework apply (see
        // `audio_segment.rs`).
        check_sound_from_the_start(&output_path);
        // After a jump, Android's MP3 extractor reports the time asked for, not
        // the time of the frame it landed on (a read from 0.95 s came 26 ms
        // early): reading MP3 from the middle is not exact yet (docs/android.md,
        // "What is left").
        if format != SoundFileFormat::Mp3 {
            check_sound_range(&output_path);
        }
        println!("{format:?} written by {encoder_name}");
    }
}

/// The beeps of a 4-second file land where they should when its sound is read
/// from its very start, where the encoders' delays are.
fn check_sound_from_the_start(file_path: &Path) {
    let sound = MediaCodecBackend::new()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: file_path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::from_milliseconds(1_500),
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: 72_000, // 1.5 s
        })
        .unwrap();
    let beep_starts = find_beep_starts(&sound, BEEP_FREQUENCY);
    assert_eq!(beep_starts.len(), 2, "{beep_starts:?}");
    for (found, expected_in_milliseconds) in beep_starts.iter().zip([0, 1_000]) {
        assert_close(
            *found,
            Timestamp::from_milliseconds(expected_in_milliseconds),
            BEEP_TOLERANCE,
            &format!("beep from the start of {}", file_path.display()),
        );
    }
}

#[test]
fn a_file_that_is_not_media_is_reported_clearly() {
    let directory = tempfile::tempdir().unwrap();
    let text_path = directory.path().join("notes.txt");
    std::fs::write(&text_path, "not a video").unwrap();

    let error = MediaCodecBackend::new().probe(&text_path).unwrap_err();

    assert!(
        matches!(error, MediaError::CannotOpenFile { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("notes.txt"));
}

/// Size of the stored pictures of the phone-rotation videos.
const STORED_SIZE: PictureSize = PictureSize {
    width_in_pixels: 320,
    height_in_pixels: 192,
};
/// Brightness of the four quarters of the stored picture.
const TOP_LEFT: u8 = 40;
const TOP_RIGHT: u8 = 90;
const BOTTOM_LEFT: u8 = 150;
const BOTTOM_RIGHT: u8 = 210;
/// 1.0 in the 16.16 fixed-point numbers of an MP4 matrix.
const ONE: i32 = 1 << 16;
/// 1.0 in the 2.30 fixed-point number that ends an MP4 matrix.
const LAST_ONE: i32 = 1 << 30;

/// A picture whose four quarters have different brightnesses (as in
/// `phone_rotation.rs` on desktop).
fn quarters_picture() -> VideoFrame {
    let (width, height) = (STORED_SIZE.width_in_pixels, STORED_SIZE.height_in_pixels);
    let plane = |width: u32, height: u32, values: [u8; 4]| -> Vec<u8> {
        (0..height)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    values[usize::from(x >= width / 2) + 2 * usize::from(y >= height / 2)]
                })
            })
            .collect()
    };
    let (chroma_width, chroma_height) = (
        YuvPicture::chroma_width(width),
        YuvPicture::chroma_height(height),
    );
    VideoFrame::Yuv420(
        YuvPicture::from_planes(
            width,
            height,
            plane(
                width,
                height,
                [TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT],
            ),
            plane(chroma_width, chroma_height, [100, 120, 140, 160]),
            plane(chroma_width, chroma_height, [160, 140, 120, 100]),
            YuvColorSpace::BT709_LIMITED,
        )
        .unwrap(),
    )
}

/// Writes ten frames of [`quarters_picture`] with the phone's encoders, then the
/// rotation `[a, b, c, d]` in the video track's header, as phones do.
fn write_rotated_video(path: &Path, [a, b, c, d]: [i32; 4]) {
    let mut sink = MediaCodecBackend::new()
        .create_export_sink(&ExportSinkSettings {
            output_path: path.to_path_buf(),
            width_in_pixels: STORED_SIZE.width_in_pixels,
            height_in_pixels: STORED_SIZE.height_in_pixels,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::HardwareFirst,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    let picture = quarters_picture();
    for _ in 0..10 {
        sink.write_video_frame(&picture).unwrap();
    }
    sink.write_audio(&AudioBuffer::silence(SAMPLE_RATE, SAMPLE_RATE as usize / 3))
        .unwrap();
    sink.finish().unwrap();

    let mut bytes = std::fs::read(path).unwrap();
    let matrix: Vec<u8> = [a, b, 0, c, d, 0, 0, 0, LAST_ONE]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let headers: Vec<usize> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, name)| *name == b"tkhd")
        .map(|(position, _)| position + 4)
        .collect();
    let mut written = 0;
    for header in headers {
        // A version 1 header has 64-bit times and duration.
        let matrix_start = header + if bytes[header] == 1 { 52 } else { 40 };
        let width_start = matrix_start + matrix.len();
        // The sound track's width is 0.
        if bytes[width_start..width_start + 4] != [0; 4] {
            bytes[matrix_start..width_start].copy_from_slice(&matrix);
            written += 1;
        }
    }
    assert_eq!(written, 1, "the file has one video track header");
    std::fs::write(path, bytes).unwrap();
}

/// The brightness of the middle of the four quarters: top left, top right, bottom
/// left, bottom right.
fn quarter_brightnesses(frame: &VideoFrame) -> [u8; 4] {
    let VideoFrame::Yuv420(picture) = frame else {
        panic!("a video gives YUV pictures");
    };
    let (width, height) = (picture.width(), picture.height());
    [(1, 1), (3, 1), (1, 3), (3, 3)].map(|(x_quarters, y_quarters)| {
        picture.y_plane()[(height * y_quarters / 4 * width + width * x_quarters / 4) as usize]
    })
}

fn assert_quarters(frame: &VideoFrame, expected: [u8; 4], context: &str) {
    let found = quarter_brightnesses(frame);
    let is_close = found
        .iter()
        .zip(expected)
        .all(|(found, expected)| found.abs_diff(expected) <= 6);
    assert!(is_close, "{context}: {found:?} instead of {expected:?}");
}

fn size_of(frame: &VideoFrame) -> PictureSize {
    PictureSize {
        width_in_pixels: frame.width(),
        height_in_pixels: frame.height(),
    }
}

#[test]
fn a_phone_video_is_described_and_read_upright() {
    let backend = MediaCodecBackend::new();
    let cases = [
        (
            "as stored",
            [ONE, 0, 0, ONE],
            PictureOrientation::UPRIGHT,
            [TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT],
        ),
        (
            "filmed vertically",
            [0, ONE, -ONE, 0],
            PictureOrientation::QUARTER_TURN_CLOCKWISE,
            [BOTTOM_LEFT, TOP_LEFT, BOTTOM_RIGHT, TOP_RIGHT],
        ),
        (
            "filmed vertically, upside down",
            [0, -ONE, ONE, 0],
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE,
            [TOP_RIGHT, BOTTOM_RIGHT, TOP_LEFT, BOTTOM_LEFT],
        ),
        (
            "half turn, left as stored",
            [-ONE, 0, 0, -ONE],
            PictureOrientation::UPRIGHT,
            [TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT],
        ),
    ];
    for (context, rotation, orientation, expected_quarters) in cases {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("phone.mp4");
        write_rotated_video(&path, rotation);
        let upright_size = orientation.turned_size(STORED_SIZE);

        let description = backend.probe(&path).unwrap();
        assert_eq!(description.picture_size, Some(upright_size), "{context}");

        let mut source = backend.open_video_source(&path).unwrap();
        for milliseconds in [0, 200] {
            let frame = source
                .frame_at(Timestamp::from_milliseconds(milliseconds))
                .unwrap();
            assert_eq!(size_of(&frame), upright_size, "{context}");
            assert_quarters(&frame, expected_quarters, context);
        }
    }
}

#[test]
fn a_project_describing_lying_pictures_gets_them_lying() {
    let backend = MediaCodecBackend::new();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("phone.mp4");
    write_rotated_video(&path, [0, ONE, -ONE, 0]);
    let upright_size = PictureOrientation::QUARTER_TURN_CLOCKWISE.turned_size(STORED_SIZE);
    let first_frame = |described_size| {
        backend
            .open_video_source_as_described(&path, described_size)
            .unwrap()
            .frame_at(Timestamp::ZERO)
            .unwrap()
    };

    let lying = first_frame(Some(STORED_SIZE));
    assert_eq!(size_of(&lying), STORED_SIZE);
    assert_quarters(
        &lying,
        [TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT],
        "described lying",
    );
    for described_size in [Some(upright_size), None] {
        assert_eq!(size_of(&first_frame(described_size)), upright_size);
    }
}

#[test]
fn a_still_picture_is_described_and_shown_at_every_time() {
    let directory = tempfile::tempdir().unwrap();
    // Named like a video: pictures are recognised by their content.
    let picture_path = directory.path().join("photo.mp4");
    let picture = image::RgbaImage::from_fn(64, 48, |x, y| {
        image::Rgba([(x * 4) as u8, (y * 5) as u8, 200, 255])
    });
    picture
        .save_with_format(&picture_path, image::ImageFormat::Png)
        .unwrap();
    let backend = MediaCodecBackend::new();

    let description = backend.probe(&picture_path).unwrap();
    let mut source = backend.open_video_source(&picture_path).unwrap();

    assert_eq!(description.kind, MediaKind::Image);
    assert_eq!(description.duration, None);
    assert_eq!(
        description.picture_size,
        Some(PictureSize {
            width_in_pixels: 64,
            height_in_pixels: 48
        })
    );
    for seconds in [0, 3, 1] {
        let frame = source
            .frame_at(Timestamp::from_whole_seconds(seconds))
            .unwrap();
        let VideoFrame::Rgba(shown) = frame.as_ref() else {
            panic!("a picture is given as RGBA");
        };
        assert_eq!(shown, &picture);
    }
}

/// A measurement, not a check: how fast 1080p pictures are encoded, then decoded
/// in order, as the preview and the export read them. Run it with
/// `scripts/run-android-tests.ps1 -TestArguments decoding_speed, --ignored, --nocapture`.
#[test]
#[ignore = "a measurement: run it on request"]
fn decoding_speed_at_1080p() {
    const FRAME_COUNT: u64 = 150;
    let (width, height) = (1920, 1080);
    let directory = tempfile::tempdir().unwrap();
    let video_path = directory.path().join("speed_1080p.mp4");
    let backend = MediaCodecBackend::new();

    let encoding_start = std::time::Instant::now();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: video_path.clone(),
            width_in_pixels: width,
            height_in_pixels: height,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::HardwareFirst,
            encoding_speed: EncodingSpeed::Balanced,
        })
        .unwrap();
    let encoder_name = sink.video_encoder_name().to_string();
    for frame_index in 0..FRAME_COUNT {
        // Built directly in YUV: quick, so the encoder is what is measured.
        sink.write_video_frame(&frame_index_barcode_yuv(width, height, frame_index as u32))
            .unwrap();
    }
    sink.finish().unwrap();
    let encoding_time = encoding_start.elapsed();

    let decoding_start = std::time::Instant::now();
    let mut source = backend.open_video_source(&video_path).unwrap();
    for frame_index in 0..FRAME_COUNT {
        let frame = source
            .frame_at(FrameRate::FPS_30.timestamp_of_frame(frame_index))
            .unwrap();
        assert_eq!(u64::from(read_frame_index_barcode(&frame)), frame_index);
    }
    let decoding_time = decoding_start.elapsed();

    let per_second = |time: std::time::Duration| FRAME_COUNT as f64 / time.as_secs_f64();
    println!(
        "1920×1080, {FRAME_COUNT} frames: encoded at {:.1} frames per second ({encoder_name}), \
         decoded and converted at {:.1} frames per second",
        per_second(encoding_time),
        per_second(decoding_time)
    );
}

/// Pictures with some detail, a different one each time, made before the clock starts.
fn detailed_pictures(width: u32, height: u32) -> Vec<VideoFrame> {
    let mut noise = 0x2545_F491_u32;
    let mut plane = |samples: usize, columns: usize, picture: usize| -> Vec<u8> {
        (0..samples)
            .map(|index| {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let (row, column) = (index / columns, index % columns);
                (40 + (row + column * 2 + picture * 12) % 160 + (noise % 12) as usize) as u8
            })
            .collect()
    };
    let (columns, rows) = (width as usize, height as usize);
    (0..8)
        .map(|picture| {
            VideoFrame::Yuv420(
                YuvPicture::from_planes(
                    width,
                    height,
                    plane(columns * rows, columns, picture),
                    plane(columns * rows / 4, columns / 2, picture),
                    plane(columns * rows / 4, columns / 2, picture + 3),
                    YuvColorSpace::BT709_LIMITED,
                )
                .unwrap(),
            )
        })
        .collect()
}

/// A number that changes with any byte of `bytes` (FNV-1a), after `so_far`.
fn fingerprint(so_far: u64, bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(so_far, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// Every picture of `file`, then its sound, as one number.
fn fingerprint_of_file(file: &Path, frame_count: u64, has_sound: bool) -> u64 {
    let backend = MediaCodecBackend::new();
    let mut source = backend.open_video_source(file).unwrap();
    let mut hash = 0xCBF2_9CE4_8422_2325;
    for frame_index in 0..frame_count {
        let frame = source
            .frame_at(FrameRate::FPS_30.timestamp_of_frame(frame_index))
            .unwrap();
        let picture = frame.to_yuv420(YuvColorSpace::BT709_LIMITED);
        for plane in [picture.y_plane(), picture.u_plane(), picture.v_plane()] {
            hash = fingerprint(hash, plane.iter().copied());
        }
    }
    if has_sound {
        let end = FrameRate::FPS_30.timestamp_of_frame(frame_count);
        let sound = backend
            .decode_audio_segment(&AudioSegmentRequest {
                file_path: file.to_path_buf(),
                source_start: Timestamp::ZERO,
                source_end: end,
                speed: PlaybackSpeed::NORMAL,
                output_sample_rate_in_hertz: SAMPLE_RATE,
                output_samples_per_channel: (frame_count * u64::from(SAMPLE_RATE) / 30) as usize,
            })
            .unwrap();
        let samples = sound.interleaved_samples().iter();
        hash = fingerprint(hash, samples.flat_map(|sample| sample.to_le_bytes()));
    }
    hash
}

/// A measurement, not a check: how long a video with sound takes to be written, then
/// its proxy to be made, and what is in them (as one number each), to compare two
/// versions of Kadr. At 1080p an encoder without its own chip has no time to rest; at
/// 360p it waits for pictures, as a phone's does. Run it with
/// `scripts/run-android-tests.ps1 -Release -TestArguments writing_speed, --ignored, --nocapture`.
#[test]
#[ignore = "a measurement: run it on request"]
fn writing_speed() {
    let directory = tempfile::tempdir().unwrap();
    // The line of each file says where its time went.
    MediaCodecBackend::new().report_opened_videos_to(|line| println!("{line}"));
    for (width, height, proxy_width, proxy_height, seconds) in
        [(1920, 1080, 1280, 720, 4), (640, 360, 320, 180, 20)]
    {
        let video_path = directory.path().join("writing.mp4");
        let proxy_path = directory.path().join("proxy.mp4");
        let writing = time_to_write(&video_path, width, height, seconds);
        let started = std::time::Instant::now();
        MediaCodecBackend::new()
            .make_video_proxy(
                &VideoProxySettings {
                    source_path: video_path.clone(),
                    output_path: proxy_path.clone(),
                    picture_size: PictureSize {
                        width_in_pixels: proxy_width,
                        height_in_pixels: proxy_height,
                    },
                    frames_per_keyframe: 8,
                },
                &mut |_| std::ops::ControlFlow::Continue(()),
            )
            .unwrap();
        let making_a_proxy = started.elapsed();
        let frame_count = u64::from(seconds) * 30;
        println!(
            "MEASURE {width}x{height}: written in {:.0} ms, proxy made in {:.0} ms, video \
             {:016x}, proxy {:016x}",
            writing.as_secs_f64() * 1_000.0,
            making_a_proxy.as_secs_f64() * 1_000.0,
            fingerprint_of_file(&video_path, frame_count, true),
            fingerprint_of_file(&proxy_path, frame_count, false),
        );
    }
}

/// Writes `seconds` of pictures and sound to `video_path` with the phone's encoder, and
/// says how long that took.
fn time_to_write(video_path: &Path, width: u32, height: u32, seconds: u32) -> std::time::Duration {
    let pictures = detailed_pictures(width, height);
    let duration = TimeSpan::from_whole_seconds(u64::from(seconds));
    let sound = beeps_every_second(duration).render(SAMPLE_RATE, duration);
    let started = std::time::Instant::now();
    let mut sink = MediaCodecBackend::new()
        .create_export_sink(&ExportSinkSettings {
            output_path: video_path.to_path_buf(),
            width_in_pixels: width,
            height_in_pixels: height,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::HardwareFirst,
            encoding_speed: EncodingSpeed::Balanced,
        })
        .unwrap();
    let pieces = sound.interleaved_samples().chunks(2 * 1_600);
    for (picture, piece) in pictures.iter().cycle().zip(pieces) {
        sink.write_video_frame(picture).unwrap();
        let piece = AudioBuffer::from_interleaved_stereo(SAMPLE_RATE, piece.to_vec());
        sink.write_audio(&piece).unwrap();
    }
    sink.finish().unwrap();
    started.elapsed()
}

#[test]
fn a_video_made_on_the_desktop_is_read_exactly() {
    let Some(video_path) = std::env::var_os(DESKTOP_MADE_VIDEO_VARIABLE).map(PathBuf::from) else {
        assert!(
            std::env::var_os(REQUIRE_DESKTOP_MADE_VIDEO_VARIABLE).is_none(),
            "{REQUIRE_DESKTOP_MADE_VIDEO_VARIABLE} is set but {DESKTOP_MADE_VIDEO_VARIABLE} \
             is not: no desktop-made video to check"
        );
        println!("{DESKTOP_MADE_VIDEO_VARIABLE} is not set: skipped");
        return;
    };

    let description = MediaCodecBackend::new().probe(&video_path).unwrap();

    assert_eq!(description.frame_rate, Some(FrameRate::FPS_30));
    assert_duration_is_about_four_seconds(description.duration.unwrap());
    check_every_frame(&video_path, FrameRate::FPS_30, 120);
    check_sound_range(&video_path);
    check_sound_from_the_start_at_twice_the_speed(&video_path);
}

//! Files whose pictures are partly copied from videos, partly encoded (decision
//! record 0160): every picture is the right one, at the right time.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::media_asset::PictureSize;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::compressed_video::{CopyableStretch, JoinedVideo, read_copyable_stretch};
use kadr_media::test_patterns::{
    BeepPattern, find_beep_starts, frame_index_barcode_yuv, read_frame_index_barcode,
};
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, FfmpegBackend, MediaBackend, VideoCodec,
    VideoEncoderPreference, VideoFrame, VideoQuality,
};

const SAMPLE_RATE: u32 = 48_000;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 192;
const FRAME_RATE: FrameRate = FrameRate::FPS_30;
/// Frames of the source videos: 7 s. The bars that show their numbers change enough every
/// 32 frames for the encoder to start again there, with a picture that stands alone.
const SOURCE_FRAME_COUNT: u32 = 210;
/// Added to the numbers shown by the encoded frames, to tell them from the copied ones.
const ENCODED_FROM: u32 = 500;

fn settings(path: &Path, codec: VideoCodec, speed: EncodingSpeed) -> ExportSinkSettings {
    ExportSinkSettings {
        output_path: path.to_path_buf(),
        width_in_pixels: WIDTH,
        height_in_pixels: HEIGHT,
        frame_rate: FRAME_RATE,
        audio_sample_rate_in_hertz: SAMPLE_RATE,
        video_codec: codec,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
        encoding_speed: speed,
    }
}

fn beeps(frame_count: u32) -> kadr_media::AudioBuffer {
    let duration = TimeSpan::from_milliseconds(u64::from(frame_count) * 1_000 / 30);
    BeepPattern::every_second(1_000.0, 0.5, duration, TimeSpan::from_milliseconds(100))
        .render(SAMPLE_RATE, duration)
}

/// A video whose frames show their number, counted from `first_number`.
fn write_source(folder: &Path, name: &str, codec: VideoCodec, speed: EncodingSpeed) -> PathBuf {
    let path = folder.join(name);
    let mut sink = FfmpegBackend::new()
        .unwrap()
        .create_export_sink(&settings(&path, codec, speed))
        .unwrap();
    for number in 0..SOURCE_FRAME_COUNT {
        sink.write_video_frame(&frame_index_barcode_yuv(WIDTH, HEIGHT, number))
            .unwrap();
    }
    sink.write_audio(&beeps(SOURCE_FRAME_COUNT)).unwrap();
    sink.finish().unwrap();
    path
}

/// A part of the file to write, in frames.
#[derive(Clone, Copy)]
enum Piece {
    Encoded(u32),
    /// What can be copied of the source given by its index, from one frame up to another.
    Copied(usize, u32, u32),
}

/// Writes `pieces` one after the other, and gives the numbers its frames should show.
fn write_joined(
    output_path: &Path,
    codec: VideoCodec,
    sources: &[PathBuf],
    pieces: &[Piece],
) -> Vec<u32> {
    let backend = FfmpegBackend::new().unwrap();
    let mut opened: Vec<_> = sources
        .iter()
        .map(|path| backend.open_compressed_video(path, None).unwrap())
        .collect();
    let video = JoinedVideo {
        copied_streams: opened
            .iter()
            .map(|source| source.stream().clone())
            .collect(),
        encodes_pictures: pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Encoded(_))),
    };
    let settings = settings(output_path, codec, EncodingSpeed::Fast);
    let mut sink = backend
        .create_joining_export_sink(&settings, &video)
        .unwrap();
    let mut shown = Vec::new();
    for piece in pieces {
        match *piece {
            Piece::Encoded(count) => {
                sink.encode_from_frame(shown.len() as u64).unwrap();
                for _ in 0..count {
                    let number = ENCODED_FROM + shown.len() as u32;
                    sink.write_video_frame(&frame_index_barcode_yuv(WIDTH, HEIGHT, number))
                        .unwrap();
                    shown.push(number);
                }
            }
            Piece::Copied(source, first, end) => {
                let time_of = |frame: u32| FRAME_RATE.timestamp_of_frame(u64::from(frame));
                let stretch = read_copyable_stretch(
                    opened[source].as_mut(),
                    time_of(first),
                    time_of(end - 1),
                    TimeSpan::from_whole_seconds(30),
                )
                .unwrap()
                .found()
                .unwrap();
                // As much as can be copied between the two frames asked for.
                let frame_at =
                    |time: Timestamp| u32::try_from(FRAME_RATE.frame_index_at(time)).unwrap();
                let copied = frame_at(stretch.start)..frame_at(stretch.end);
                assert_eq!(time_of(copied.start), stretch.start);
                assert_eq!(time_of(copied.end), stretch.end);
                assert!(first <= copied.start && copied.end <= end);
                assert!(copied.len() >= 25, "{copied:?} of {first}..{end}");
                let starts_at = FRAME_RATE.timestamp_of_frame(shown.len() as u64);
                copy_stretch(opened[source].as_mut(), &stretch, |picture| {
                    let start = starts_at + picture.start.span_since(stretch.start).unwrap();
                    sink.write_copied_picture(source, picture, start).unwrap();
                });
                shown.extend(copied);
            }
        }
    }
    sink.write_audio(&beeps(shown.len() as u32)).unwrap();
    sink.finish().unwrap();
    shown
}

fn copy_stretch(
    source: &mut dyn kadr_media::compressed_video::CompressedVideoSource,
    stretch: &CopyableStretch,
    mut write: impl FnMut(&kadr_media::compressed_video::CompressedPicture),
) {
    source.jump_to(stretch.first_decoded).unwrap();
    let mut has_started = false;
    while let Some(picture) = source.next_picture().unwrap() {
        has_started |= picture.start == stretch.first_decoded;
        if has_started {
            write(&picture);
        }
        if has_started && picture.start == stretch.last_decoded {
            return;
        }
    }
    panic!("the stretch is not in the file");
}

fn numbers_shown_by(path: &Path, frame_count: usize) -> Vec<u32> {
    let mut source = FfmpegBackend::new()
        .unwrap()
        .open_video_source(path)
        .unwrap();
    (0..frame_count as u64)
        .map(|frame| {
            // In the middle of the frame, and at its start: its time is exact.
            let start = FRAME_RATE.timestamp_of_frame(frame);
            let number = read_frame_index_barcode(&source.frame_at(start).unwrap());
            let middle = start + TimeSpan::from_milliseconds(16);
            assert_eq!(
                read_frame_index_barcode(&source.frame_at(middle).unwrap()),
                number
            );
            number
        })
        .collect()
}

fn frame_of(path: &Path, frame: u32) -> VideoFrame {
    let time = FRAME_RATE.timestamp_of_frame(u64::from(frame));
    let mut source = FfmpegBackend::new()
        .unwrap()
        .open_video_source(path)
        .unwrap();
    source.frame_at(time).unwrap().as_ref().clone()
}

fn check_joined_file(codec: VideoCodec) {
    let folder = tempfile::tempdir().unwrap();
    // Two encoder speeds, so that the settings of the two videos differ.
    let sources = [
        write_source(folder.path(), "a.mp4", codec, EncodingSpeed::Fast),
        write_source(folder.path(), "b.mp4", codec, EncodingSpeed::Balanced),
    ];
    let output_path = folder.path().join("joined.mp4");
    let pieces = [
        Piece::Encoded(7),
        Piece::Copied(0, 64, 150),
        Piece::Encoded(31),
        Piece::Copied(1, 0, 90),
        Piece::Copied(0, 128, SOURCE_FRAME_COUNT),
        Piece::Encoded(5),
    ];
    let expected = write_joined(&output_path, codec, &sources, &pieces);

    assert_eq!(numbers_shown_by(&output_path, expected.len()), expected);
    let backend = FfmpegBackend::new().unwrap();
    let description = backend.probe(&output_path).unwrap();
    let duration = FRAME_RATE.timestamp_of_frame(expected.len() as u64);
    let difference = description
        .duration
        .unwrap()
        .ticks()
        .abs_diff(duration.ticks());
    assert!(difference < TimeSpan::from_milliseconds(1).ticks());
    // The pictures are the very ones of the sources, to the bit.
    for (source, number) in [(0, 130), (1, 40), (0, 190)] {
        let place = expected.iter().rposition(|shown| *shown == number).unwrap();
        assert_eq!(
            frame_of(&output_path, u32::try_from(place).unwrap()),
            frame_of(&sources[source], number)
        );
    }
    let sound = backend
        .decode_audio_segment(&kadr_media::AudioSegmentRequest {
            file_path: output_path,
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO + TimeSpan::from_whole_seconds(8),
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: 8 * SAMPLE_RATE as usize,
        })
        .unwrap();
    let second_count = expected.len().div_ceil(30);
    assert_eq!(find_beep_starts(&sound, 1_000.0).len(), second_count.min(8));
}

#[test]
fn copied_and_encoded_h264_pictures_follow_each_other() {
    check_joined_file(VideoCodec::H264);
}

#[test]
fn copied_and_encoded_hevc_pictures_follow_each_other() {
    let backend = FfmpegBackend::new().unwrap();
    let software = VideoEncoderPreference::SoftwareOnly;
    let capabilities = backend.export_capabilities();
    if capabilities
        .video_unavailability_reason(VideoCodec::Hevc, software)
        .is_some()
    {
        return;
    }
    check_joined_file(VideoCodec::Hevc);
}

#[test]
fn a_file_may_be_made_of_copied_pictures_only() {
    let folder = tempfile::tempdir().unwrap();
    let codec = VideoCodec::H264;
    let sources = [write_source(
        folder.path(),
        "a.mp4",
        codec,
        EncodingSpeed::Fast,
    )];
    let output_path = folder.path().join("joined.mp4");
    let pieces = [Piece::Copied(0, 64, 128), Piece::Copied(0, 0, 64)];
    let expected = write_joined(&output_path, codec, &sources, &pieces);
    assert_eq!(numbers_shown_by(&output_path, expected.len()), expected);
}

#[test]
fn the_size_of_the_videos_must_be_the_one_of_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let codec = VideoCodec::H264;
    let source = write_source(folder.path(), "a.mp4", codec, EncodingSpeed::Fast);
    let backend = FfmpegBackend::new().unwrap();
    let opened = backend.open_compressed_video(&source, None).unwrap();
    assert_eq!(
        opened.stream().stored_size,
        PictureSize {
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
        }
    );
    let larger = ExportSinkSettings {
        width_in_pixels: WIDTH * 2,
        ..settings(&folder.path().join("out.mp4"), codec, EncodingSpeed::Fast)
    };
    let video = JoinedVideo {
        copied_streams: vec![opened.stream().clone()],
        encodes_pictures: true,
    };
    assert!(backend.create_joining_export_sink(&larger, &video).is_err());
}

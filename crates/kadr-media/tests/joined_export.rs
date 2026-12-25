//! Files whose pictures are partly copied from videos, partly encoded (decision
//! record 0160): every picture is the right one, at the right time.
//!
//! The tests use the media backend of the platform they run on: FFmpeg on the
//! development machine, MediaCodec on Android (`scripts/run-android-tests.ps1`).

#![cfg(any(
    all(feature = "ffmpeg", not(target_os = "android")),
    all(feature = "mediacodec", target_os = "android")
))]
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
    EncodingSpeed, ExportSinkSettings, MediaBackend, VideoCodec, VideoEncoderPreference,
    VideoFrame, VideoQuality, YuvPicture,
};

const SAMPLE_RATE: u32 = 48_000;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const FRAME_RATE: FrameRate = FrameRate::FPS_30;
/// Frames of the source videos: 7 s. The bars that show their numbers change enough every
/// 32 frames for FFmpeg's encoder to start again there, with a picture that stands alone;
/// Android's does it every 60 frames.
const SOURCE_FRAME_COUNT: u32 = 210;
/// Added to the numbers shown by the encoded frames, to tell them from the copied ones.
const ENCODED_FROM: u32 = 500;
/// 1.0 in the numbers of an MP4 header's matrix.
const MATRIX_ONE: i32 = 1 << 16;

#[cfg(not(target_os = "android"))]
fn backend() -> kadr_media::FfmpegBackend {
    kadr_media::FfmpegBackend::new().unwrap()
}

#[cfg(target_os = "android")]
fn backend() -> kadr_media::MediaCodecBackend {
    kadr_media::MediaCodecBackend::new()
}

/// What a source video is encoded with.
#[derive(Clone, Copy)]
enum Encoding {
    Ordinary,
    /// With settings that a decoder must be told apart from the ordinary ones: another
    /// speed for FFmpeg's encoder, another bit rate (another level) for Android's.
    Different,
}

fn settings(path: &Path, codec: VideoCodec) -> ExportSinkSettings {
    ExportSinkSettings {
        output_path: path.to_path_buf(),
        width_in_pixels: WIDTH,
        height_in_pixels: HEIGHT,
        frame_rate: FRAME_RATE,
        audio_sample_rate_in_hertz: SAMPLE_RATE,
        video_codec: codec,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
        encoding_speed: EncodingSpeed::Fast,
    }
}

fn source_settings(path: &Path, codec: VideoCodec, encoding: Encoding) -> ExportSinkSettings {
    let ordinary = settings(path, codec);
    match encoding {
        Encoding::Ordinary => ordinary,
        Encoding::Different if cfg!(target_os = "android") => ExportSinkSettings {
            video_quality: VideoQuality::CustomBitRate {
                // More than the level of the ordinary one allows.
                bits_per_second: match codec {
                    VideoCodec::H264 => 70_000_000,
                    VideoCodec::Hevc => 20_000_000,
                },
            },
            ..ordinary
        },
        Encoding::Different => ExportSinkSettings {
            encoding_speed: EncodingSpeed::Balanced,
            ..ordinary
        },
    }
}

fn beeps(frame_count: u32) -> kadr_media::AudioBuffer {
    let duration = TimeSpan::from_milliseconds(u64::from(frame_count) * 1_000 / 30);
    BeepPattern::every_second(1_000.0, 0.5, duration, TimeSpan::from_milliseconds(100))
        .render(SAMPLE_RATE, duration)
}

/// A video whose frames show their number.
fn write_source(folder: &Path, name: &str, codec: VideoCodec, encoding: Encoding) -> PathBuf {
    write_source_of(folder, name, codec, encoding, |number| {
        frame_index_barcode_yuv(WIDTH, HEIGHT, number)
    })
}

fn write_source_of(
    folder: &Path,
    name: &str,
    codec: VideoCodec,
    encoding: Encoding,
    frame: impl Fn(u32) -> VideoFrame,
) -> PathBuf {
    let path = folder.join(name);
    let mut sink = backend()
        .create_export_sink(&source_settings(&path, codec, encoding))
        .unwrap();
    for number in 0..SOURCE_FRAME_COUNT {
        sink.write_video_frame(&frame(number)).unwrap();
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
    let backend = backend();
    let mut opened: Vec<_> = sources
        .iter()
        .map(|path| backend.open_compressed_video(path, None).unwrap())
        .collect();
    let video = JoinedVideo {
        copied_streams: opened
            .iter()
            .map(|source| source.stream().clone())
            .collect(),
        copied_bits_per_second: opened[0].stream().bit_rate_in_bits_per_second,
        encodes_pictures: pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Encoded(_))),
    };
    // The size of the pictures once they are upright.
    let first = opened[0].stream();
    let size = first.orientation.turned_size(first.stored_size);
    let settings = ExportSinkSettings {
        width_in_pixels: size.width_in_pixels,
        height_in_pixels: size.height_in_pixels,
        ..settings(output_path, codec)
    };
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
                    sink.write_video_frame(&frame_index_barcode_yuv(
                        size.width_in_pixels,
                        size.height_in_pixels,
                        number,
                    ))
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
    let mut source = backend().open_video_source(path).unwrap();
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
    let mut source = backend().open_video_source(path).unwrap();
    source.frame_at(time).unwrap().as_ref().clone()
}

fn check_joined_file(codec: VideoCodec) {
    let folder = tempfile::tempdir().unwrap();
    let sources = [
        write_source(folder.path(), "a.mp4", codec, Encoding::Ordinary),
        write_source(folder.path(), "b.mp4", codec, Encoding::Different),
    ];
    let settings_of = |source: &PathBuf| {
        let opened = backend().open_compressed_video(source, None).unwrap();
        opened.stream().parameter_sets.clone()
    };
    for (source, name) in sources.iter().zip(["a", "b"]) {
        keep_for_inspection(source, &format!("source-{codec:?}-{name}.mp4"));
    }
    assert_ne!(settings_of(&sources[0]), settings_of(&sources[1]));
    let output_path = folder.path().join("joined.mp4");
    // Of the pictures of Android's own HEVC encoder, only the first one stands alone.
    let has_a_single_start = cfg!(target_os = "android") && codec == VideoCodec::Hevc;
    let start_near = |frame: u32| if has_a_single_start { 0 } else { frame };
    let pieces = [
        Piece::Encoded(7),
        Piece::Copied(0, start_near(64), 150),
        Piece::Encoded(31),
        Piece::Copied(1, 0, 90),
        Piece::Copied(0, start_near(128), SOURCE_FRAME_COUNT),
        Piece::Encoded(5),
    ];
    let expected = write_joined(&output_path, codec, &sources, &pieces);

    assert_eq!(numbers_shown_by(&output_path, expected.len()), expected);
    keep_for_inspection(&output_path, &format!("joined-{codec:?}.mp4"));
    let backend = backend();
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
    let beeps = find_beep_starts(&sound, 1_000.0);
    assert_eq!(beeps.len(), second_count.min(8));
    for (second, beep) in beeps.iter().enumerate() {
        let expected = Timestamp::from_milliseconds(1_000 * second as u64);
        let distance = beep.ticks().abs_diff(expected.ticks());
        assert!(
            distance <= TimeSpan::from_milliseconds(10).ticks(),
            "found a beep at {beep}, expected {expected}"
        );
    }
}

#[test]
fn copied_and_encoded_h264_pictures_follow_each_other() {
    check_joined_file(VideoCodec::H264);
}

#[test]
fn copied_and_encoded_hevc_pictures_follow_each_other() {
    let software = VideoEncoderPreference::SoftwareOnly;
    let capabilities = backend().export_capabilities();
    if capabilities
        .video_unavailability_reason(VideoCodec::Hevc, software)
        .is_some()
    {
        return;
    }
    check_joined_file(VideoCodec::Hevc);
}

/// The computer's encoder makes pictures that are not shown in the order they are decoded
/// in, unlike a phone's: both are in the same file here, beside encoded ones.
#[cfg(target_os = "android")]
#[test]
fn pictures_copied_from_a_computers_video_and_a_phones_follow_each_other() {
    let Some(from_the_computer) = std::env::var_os("KADR_DESKTOP_MADE_VIDEO") else {
        assert!(std::env::var_os("KADR_REQUIRE_DESKTOP_MADE_VIDEO").is_none());
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let codec = VideoCodec::H264;
    let sources = [
        PathBuf::from(from_the_computer),
        write_source(folder.path(), "phone.mp4", codec, Encoding::Ordinary),
    ];
    let opened = backend().open_compressed_video(&sources[0], None).unwrap();
    assert!(opened.stream().reorder_depth > Some(0));
    let output_path = folder.path().join("joined.mp4");
    let pieces = [
        Piece::Encoded(9),
        Piece::Copied(0, 0, 70),
        Piece::Copied(1, 0, 90),
        Piece::Encoded(4),
        Piece::Copied(0, 33, 120),
        Piece::Encoded(2),
    ];
    let expected = write_joined(&output_path, codec, &sources, &pieces);
    keep_for_inspection(&output_path, "joined-computer-and-phone.mp4");
    assert_eq!(numbers_shown_by(&output_path, expected.len()), expected);
    let duration = backend().probe(&output_path).unwrap().duration.unwrap();
    let pictures_end = FRAME_RATE.timestamp_of_frame(expected.len() as u64);
    assert!(
        duration.ticks().abs_diff(pictures_end.ticks()) < TimeSpan::from_milliseconds(1).ticks()
    );
}

#[test]
fn a_file_may_be_made_of_copied_pictures_only() {
    let folder = tempfile::tempdir().unwrap();
    let codec = VideoCodec::H264;
    let sources = [write_source(
        folder.path(),
        "a.mp4",
        codec,
        Encoding::Ordinary,
    )];
    let output_path = folder.path().join("joined.mp4");
    let pieces = [Piece::Copied(0, 60, 180), Piece::Copied(0, 0, 60)];
    let expected = write_joined(&output_path, codec, &sources, &pieces);
    assert_eq!(numbers_shown_by(&output_path, expected.len()), expected);
}

#[test]
fn the_size_of_the_videos_must_be_the_one_of_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let codec = VideoCodec::H264;
    let source = write_source(folder.path(), "a.mp4", codec, Encoding::Ordinary);
    let backend = backend();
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
        ..settings(&folder.path().join("out.mp4"), codec)
    };
    let video = JoinedVideo {
        copied_streams: vec![opened.stream().clone()],
        copied_bits_per_second: None,
        encodes_pictures: true,
    };
    assert!(backend.create_joining_export_sink(&larger, &video).is_err());
}

/// Copies `file` into the folder `KADR_KEEP_TEST_EXPORTS` names, if it is set, to check it
/// with FFmpeg after a run on a phone (`run-android-tests.ps1 -KeepExportsIn <folder>`).
fn keep_for_inspection(file: &Path, name: &str) {
    if let Some(folder) = std::env::var_os("KADR_KEEP_TEST_EXPORTS") {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(file, Path::new(&folder).join(name)).unwrap();
    }
}

/// An upright picture as a phone held vertically stores it: a quarter turn
/// counterclockwise, which players undo.
fn lying(upright: &VideoFrame) -> VideoFrame {
    let VideoFrame::Yuv420(picture) = upright else {
        panic!("the barcode is a YUV picture");
    };
    let turned = |plane: &[u8], width: usize| -> Vec<u8> {
        let height = plane.len() / width;
        (0..width)
            .rev()
            .flat_map(|x| (0..height).map(move |y| plane[y * width + x]))
            .collect()
    };
    let (width, height) = (picture.width(), picture.height());
    let chroma_width = YuvPicture::chroma_width(width) as usize;
    VideoFrame::Yuv420(
        YuvPicture::from_planes(
            height,
            width,
            turned(picture.y_plane(), width as usize),
            turned(picture.u_plane(), chroma_width),
            turned(picture.v_plane(), chroma_width),
            picture.color_space(),
        )
        .unwrap(),
    )
}

/// Asks players, in the header of the MP4 file at `path`, to turn its pictures by a quarter
/// turn clockwise, as phones held vertically do.
fn ask_for_a_quarter_turn(path: &Path) {
    let mut file = std::fs::read(path).unwrap();
    let matrix: Vec<u8> = [0, MATRIX_ONE, 0, -MATRIX_ONE, 0]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let upright: Vec<u8> = [MATRIX_ONE, 0, 0, 0, MATRIX_ONE]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let header = file
        .windows(4)
        .position(|name| name == b"tkhd")
        .expect("the pictures' track has a header");
    let place = header
        + file[header..]
            .windows(upright.len())
            .position(|numbers| numbers == upright)
            .unwrap();
    file[place..place + matrix.len()].copy_from_slice(&matrix);
    std::fs::write(path, file).unwrap();
}

#[test]
fn pictures_stored_lying_are_copied_and_joined_upright() {
    let folder = tempfile::tempdir().unwrap();
    let codec = VideoCodec::H264;
    let source = write_source_of(
        folder.path(),
        "phone.mp4",
        codec,
        Encoding::Ordinary,
        |number| lying(&frame_index_barcode_yuv(HEIGHT, WIDTH, number)),
    );
    ask_for_a_quarter_turn(&source);
    let output_path = folder.path().join("joined.mp4");
    let pieces = [
        Piece::Encoded(12),
        Piece::Copied(0, 100, SOURCE_FRAME_COUNT),
        Piece::Encoded(3),
    ];
    let expected = write_joined(&output_path, codec, &[source], &pieces);

    keep_for_inspection(&output_path, "joined-lying.mp4");
    let description = backend().probe(&output_path).unwrap();
    assert_eq!(
        description.picture_size,
        Some(PictureSize {
            width_in_pixels: HEIGHT,
            height_in_pixels: WIDTH,
        })
    );
    assert_eq!(numbers_shown_by(&output_path, expected.len()), expected);
}

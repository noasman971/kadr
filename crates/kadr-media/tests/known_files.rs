//! A file opened again is not examined again (decision record 0078): what is read of it
//! must be the same, and a file that has changed must not be taken for the one before.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, read_frame_index_barcode, write_test_video,
};
use kadr_media::{
    AudioSegmentRequest, FfmpegBackend, MediaBackend, MediaError, VideoFrame, VideoFrameSource,
};

const DURATION: TimeSpan = TimeSpan::from_whole_seconds(5);
const SAMPLE_RATE: u32 = 48_000;

fn write_video(path: &Path, (width, height): (u32, u32), frame_rate: FrameRate, frequency: f32) {
    write_test_video(
        &FfmpegBackend::new().unwrap(),
        &TestVideoDescription {
            output_path: path.to_path_buf(),
            width_in_pixels: width,
            height_in_pixels: height,
            frame_rate,
            duration: DURATION,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            sound: BeepPattern::every_second(
                frequency,
                0.5,
                DURATION,
                TimeSpan::from_milliseconds(300),
            ),
        },
    )
    .unwrap();
}

/// Copies `source` with every stream into a file of another kind.
fn copy_as(source: &Path, destination: PathBuf, muxer_options: &[(&str, &str)]) -> PathBuf {
    ffmpeg::init().unwrap();
    let mut input = ffmpeg::format::input(source).unwrap();
    let mut output = ffmpeg::format::output(&destination).unwrap();
    let mut time_bases = Vec::new();
    for stream in input.streams() {
        let mut copied = output
            .add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::None))
            .unwrap();
        let mut parameters = stream.parameters().clone();
        // SAFETY: `parameters` is a copy of its own, allocated until it is dropped.
        #[allow(unsafe_code)]
        unsafe {
            // The codec's tag is the container's own: left out, the muxer chooses it.
            (*parameters.as_mut_ptr()).codec_tag = 0;
        }
        copied.set_parameters(parameters);
        time_bases.push(stream.time_base());
    }
    let mut options = ffmpeg::Dictionary::new();
    for (name, value) in muxer_options {
        options.set(name, value);
    }
    output.write_header_with(options).unwrap();
    for (stream, mut packet) in input.packets() {
        let index = stream.index();
        packet.rescale_ts(time_bases[index], output.stream(index).unwrap().time_base());
        packet.set_position(-1);
        packet.write_interleaved(&mut output).unwrap();
    }
    output.write_trailer().unwrap();
    destination
}

/// Everything read of a video, opened once for each kind of reading.
#[derive(PartialEq)]
struct ReadVideo {
    pictures: Vec<VideoFrame>,
    /// From the start of the file, then from the middle.
    sounds: [Vec<f32>; 2],
}

fn read(path: &Path) -> ReadVideo {
    let backend = FfmpegBackend::new().unwrap();
    // From the start in order, then by jumps, back and forth over the keyframes.
    let mut in_order = backend.open_video_source(path).unwrap();
    let mut by_jumps = backend
        .open_video_source_for_preview(path, None, 1920)
        .unwrap();
    let picture_of = |source: &mut Box<dyn VideoFrameSource>, milliseconds: u64| {
        let time = Timestamp::from_milliseconds(milliseconds);
        source.frame_at(time).unwrap().as_ref().clone()
    };
    let mut pictures: Vec<VideoFrame> = (0..20)
        .map(|index| picture_of(&mut in_order, index * 33))
        .collect();
    pictures.extend(
        [4_900, 300, 2_500, 1_999, 2_001, 0].map(|moment| picture_of(&mut by_jumps, moment)),
    );
    let sounds = [(0, 5_000), (2_345, 3_456)].map(|(start, end)| {
        backend
            .decode_audio_segment(&AudioSegmentRequest {
                file_path: path.to_path_buf(),
                source_start: Timestamp::from_milliseconds(start),
                source_end: Timestamp::from_milliseconds(end),
                speed: PlaybackSpeed::NORMAL,
                output_sample_rate_in_hertz: SAMPLE_RATE,
                output_samples_per_channel: ((end - start) * u64::from(SAMPLE_RATE) / 1_000)
                    as usize,
            })
            .unwrap()
            .interleaved_samples()
            .to_vec()
    });
    ReadVideo { pictures, sounds }
}

#[test]
fn a_file_opened_again_reads_the_same_whatever_its_format() {
    let folder = tempfile::tempdir().unwrap();
    let original = folder.path().join("original.mp4");
    write_video(&original, (320, 240), FrameRate::FPS_30, 1_000.0);
    let copies = [
        copy_as(&original, folder.path().join("copy.mov"), &[]),
        copy_as(&original, folder.path().join("copy.mkv"), &[]),
        copy_as(&original, folder.path().join("copy.ts"), &[]),
        // As a phone or OBS records: no frame is listed in the header.
        copy_as(
            &original,
            folder.path().join("fragments.mp4"),
            &[("movflags", "frag_keyframe+empty_moov")],
        ),
    ];
    let expected_pictures = read(&original).pictures;
    for file in [original].iter().chain(&copies) {
        let first = read(file);
        let numbers = |pictures: &[VideoFrame]| -> Vec<u32> {
            pictures.iter().map(read_frame_index_barcode).collect()
        };
        assert_eq!(
            numbers(&first.pictures),
            numbers(&expected_pictures),
            "{}",
            file.display()
        );
        assert!(first.sounds[0].iter().any(|sample| sample.abs() > 0.1));
        for _ in 0..2 {
            assert!(read(file) == first, "{} opened again", file.display());
        }
    }
}

#[test]
fn a_file_replaced_by_another_is_read_as_the_new_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("video.mp4");
    let other = folder.path().join("other.mp4");
    write_video(&path, (320, 240), FrameRate::FPS_30, 1_000.0);
    write_video(&other, (480, 272), FrameRate::FPS_25, 500.0);
    let expected = read(&other);
    let before = read(&path);
    assert!(before != expected);

    // No opening keeps the file: it can be deleted, then replaced.
    std::fs::remove_file(&path).unwrap();
    let error = FfmpegBackend::new()
        .unwrap()
        .open_video_source(&path)
        .err()
        .expect("the file is gone");
    assert!(
        matches!(error, MediaError::CannotOpenFile { .. }),
        "{error}"
    );
    std::fs::copy(&other, &path).unwrap();
    assert!(read(&path) == expected);
}

#[test]
fn many_files_opened_at_once_each_give_their_own_sound() {
    let folder = tempfile::tempdir().unwrap();
    let videos: Vec<PathBuf> = (0..3)
        .map(|index| {
            let path = folder.path().join(format!("{index}.mp4"));
            write_video(
                &path,
                (160, 120),
                FrameRate::FPS_30,
                400.0 * f32::from(index + 1_u8),
            );
            path
        })
        .collect();
    let expected: Vec<ReadVideo> = videos.iter().map(|video| read(video)).collect();
    std::thread::scope(|scope| {
        for turn in 0..6 {
            let (video, expected) = (&videos[turn % 3], &expected[turn % 3]);
            scope.spawn(move || {
                for _ in 0..3 {
                    assert!(read(video) == *expected, "{}", video.display());
                }
            });
        }
    });
}

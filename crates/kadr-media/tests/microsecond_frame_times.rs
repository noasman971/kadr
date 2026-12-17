//! Files whose frame times are whole microseconds, rounded to the nearest one,
//! as editing apps on phones write them (CapCut's `lv_0_…` exports among others).
//! At 30 fps, frame 2 starts at 66 667 µs instead of 66 666.7: asking for its
//! exact time must still give frame 2, not frame 1. Before Kadr allowed for that
//! rounding, one exported frame in three repeated the one before it.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use kadr_core::time::{FrameRate, TimeSpan};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, read_frame_index_barcode, write_test_video,
};
use kadr_media::{FfmpegBackend, MediaBackend};

/// One microsecond as an MP4 track's time unit.
const MICROSECONDS_PER_SECOND: i32 = 1_000_000;

/// Writes a two-second, 30 fps barcode video with Kadr's own export (whose
/// frame times fall exactly on its time units).
fn write_barcode_video(directory: &Path) -> PathBuf {
    let output_path = directory.join("barcode.mp4");
    let duration = TimeSpan::from_whole_seconds(2);
    write_test_video(
        &FfmpegBackend::new().unwrap(),
        &TestVideoDescription {
            output_path: output_path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 240,
            frame_rate: FrameRate::FPS_30,
            duration,
            audio_sample_rate_in_hertz: 48_000,
            sound: BeepPattern::every_second(
                1_000.0,
                0.5,
                duration,
                TimeSpan::from_milliseconds(100),
            ),
        },
    )
    .unwrap();
    output_path
}

/// Copies the picture stream of `source` into `destination`, an MP4 file whose
/// times are counted in microseconds: every frame time is rounded to the
/// nearest microsecond, as phone apps write them.
fn copy_with_microsecond_times(source: &Path, destination: &Path) {
    ffmpeg::init().unwrap();
    let mut input = ffmpeg::format::input(source).unwrap();
    let video_stream = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .expect("the test video has pictures");
    let video_stream_index = video_stream.index();
    let input_time_base = video_stream.time_base();
    let mut output = ffmpeg::format::output(destination).unwrap();
    let mut output_stream = output
        .add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::None))
        .unwrap();
    output_stream.set_parameters(video_stream.parameters());
    output_stream.set_time_base(ffmpeg::Rational(1, MICROSECONDS_PER_SECOND));
    let mut options = ffmpeg::Dictionary::new();
    options.set(
        "video_track_timescale",
        &MICROSECONDS_PER_SECOND.to_string(),
    );
    output.write_header_with(options).unwrap();
    let output_time_base = output.stream(0).unwrap().time_base();
    assert_eq!(
        output_time_base,
        ffmpeg::Rational(1, MICROSECONDS_PER_SECOND),
        "the copy counts its times in microseconds"
    );
    for (stream, mut packet) in input.packets() {
        if stream.index() != video_stream_index {
            continue;
        }
        packet.rescale_ts(input_time_base, output_time_base);
        packet.set_position(-1);
        packet.set_stream(0);
        packet.write_interleaved(&mut output).unwrap();
    }
    output.write_trailer().unwrap();
}

/// The frame times stored in `path`'s picture stream, in its time units, in
/// display order.
fn stored_frame_times(path: &Path) -> Vec<i64> {
    let mut input = ffmpeg::format::input(path).unwrap();
    let video_stream_index = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .unwrap()
        .index();
    let mut times: Vec<i64> = input
        .packets()
        .filter(|(stream, _)| stream.index() == video_stream_index)
        .filter_map(|(_, packet)| packet.pts())
        .collect();
    times.sort_unstable();
    times
}

#[test]
fn frames_stored_at_rounded_microsecond_times_are_read_at_their_exact_times() {
    let directory = tempfile::tempdir().unwrap();
    let barcode_video = write_barcode_video(directory.path());
    let phone_like_video = directory.path().join("microseconds.mp4");
    copy_with_microsecond_times(&barcode_video, &phone_like_video);
    let stored_times = stored_frame_times(&phone_like_video);
    assert_eq!(
        stored_times[..4],
        [0, 33_333, 66_667, 100_000],
        "frame 2 is stored a third of a microsecond after its exact time"
    );

    let backend = FfmpegBackend::new().unwrap();
    let mut source = backend.open_video_source(&phone_like_video).unwrap();
    let frame_count = u64::try_from(stored_times.len()).unwrap();
    let mut wrong_frames = Vec::new();
    for frame_index in 0..frame_count {
        // At its exact start, and in its very last tick.
        let start = FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let last_tick = FrameRate::FPS_30
            .timestamp_of_frame(frame_index + 1)
            .checked_sub(TimeSpan::from_ticks(1))
            .unwrap();
        for time in [start, last_tick] {
            let shown_frame = u64::from(read_frame_index_barcode(&source.frame_at(time).unwrap()));
            if shown_frame != frame_index {
                wrong_frames.push((frame_index, time, shown_frame));
            }
        }
    }
    assert!(
        wrong_frames.is_empty(),
        "(frame, time asked, frame shown) for the frames read wrong: {wrong_frames:?}"
    );

    // Out of order too (a jump back makes the source seek to a keyframe).
    for frame_index in [50, 2, 32, 17, 5] {
        let frame = source
            .frame_at(FrameRate::FPS_30.timestamp_of_frame(frame_index))
            .unwrap();
        assert_eq!(u64::from(read_frame_index_barcode(&frame)), frame_index);
    }
}

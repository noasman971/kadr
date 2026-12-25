//! The frame shown at a time never depends on how the reading got there: in order,
//! dragged forwards, jumped to, stepped back to, or after a quick picture; from an
//! original read whole, from one read for the preview, or from its proxy (decision
//! record 0078).

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ffmpeg_next as ffmpeg;
use kadr_core::media_asset::PictureSize;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, frame_index_barcode_yuv, read_frame_index_barcode,
    write_test_video,
};
use kadr_media::{FfmpegBackend, MediaBackend, VideoFrame, VideoFrameSource, VideoProxySettings};

/// Long enough for several keyframes, which exports write every two seconds.
const DURATION: TimeSpan = TimeSpan::from_whole_seconds(12);
const PREVIEW_LONGER_SIDE: u32 = 1920;

/// A barcode video (each frame shows its number), with frames out of order in the file
/// (B-frames) and a keyframe every two seconds, and its proxy, with one every five
/// frames.
struct TestVideo {
    _folder: tempfile::TempDir,
    original: PathBuf,
    proxy: PathBuf,
    frame_rate: FrameRate,
    frame_count: u64,
}

impl TestVideo {
    fn at(frame_rate: FrameRate) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("barcode.mp4");
        let proxy = folder.path().join("proxy.mp4");
        let backend = FfmpegBackend::new().unwrap();
        write_test_video(
            &backend,
            &TestVideoDescription {
                output_path: original.clone(),
                width_in_pixels: 320,
                height_in_pixels: 240,
                frame_rate,
                duration: DURATION,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::every_second(
                    1_000.0,
                    0.5,
                    DURATION,
                    TimeSpan::from_milliseconds(100),
                ),
            },
        )
        .unwrap();
        let settings = VideoProxySettings {
            source_path: original.clone(),
            output_path: proxy.clone(),
            picture_size: PictureSize {
                width_in_pixels: 320,
                height_in_pixels: 240,
            },
            frames_per_keyframe: 5,
        };
        backend
            .make_video_proxy(&settings, &mut |_| ControlFlow::Continue(()))
            .unwrap();
        Self {
            _folder: folder,
            original,
            proxy,
            frame_rate,
            frame_count: frame_rate.frame_count_covering(DURATION),
        }
    }

    /// Every way of opening the video.
    fn sources(&self) -> Vec<(&'static str, Box<dyn VideoFrameSource>)> {
        let backend = FfmpegBackend::new().unwrap();
        let for_preview = |path: &Path| {
            backend
                .open_video_source_for_preview(path, None, PREVIEW_LONGER_SIDE)
                .unwrap()
        };
        vec![
            ("whole", backend.open_video_source(&self.original).unwrap()),
            ("for the preview", for_preview(&self.original)),
            ("proxy", backend.open_video_proxy(&self.proxy).unwrap()),
        ]
    }

    /// A moment inside frame `index`: its start, its middle or its last tick, in turn.
    fn moment_in(&self, index: u64, turn: usize) -> Timestamp {
        let start = self.frame_rate.timestamp_of_frame(index);
        let next = self.frame_rate.timestamp_of_frame(index + 1);
        match turn % 3 {
            0 => start,
            1 => start + TimeSpan::from_ticks(next.span_since(start).unwrap().ticks() / 2),
            _ => next.checked_sub(TimeSpan::from_ticks(1)).unwrap(),
        }
    }

    /// Asks every source for the frames of `path`, one after the other, and checks each.
    fn check_path(&self, name: &str, path: &[u64]) {
        for (opening, mut source) in self.sources() {
            for (turn, &index) in path.iter().enumerate() {
                let index = index.min(self.frame_count - 1);
                let shown = number_of(&source.frame_at(self.moment_in(index, turn)).unwrap());
                assert_eq!(shown, index, "{name}, {opening}, move {turn}");
            }
        }
    }
}

fn number_of(frame: &Arc<VideoFrame>) -> u64 {
    u64::from(read_frame_index_barcode(frame))
}

/// Frames from the first one on, each as many further as `distances` say in turn, back
/// to the start at the end of the video.
fn moves_forward(frame_count: u64, distances: &[u64]) -> Vec<u64> {
    let mut index = 0;
    let mut path = vec![0];
    for turn in 0..60 {
        index += distances[turn % distances.len()];
        if index >= frame_count {
            index = 0;
        }
        path.push(index);
    }
    path
}

#[test]
fn frames_moved_forward_to_are_exact_whatever_the_distance() {
    for frame_rate in [FrameRate::FPS_30, FrameRate::FPS_29_97] {
        let video = TestVideo::at(frame_rate);
        // Fast playback, then drags around each limit: a proxy's (6 frames), the
        // shortest of an original (15) and the longest (60).
        for distances in [
            &[1_u64][..],
            &[4],
            &[5, 6, 7],
            &[14, 15, 16, 17],
            &[20, 45, 31, 59, 60, 61, 62],
            &[75, 3, 130],
        ] {
            let path = moves_forward(video.frame_count, distances);
            video.check_path(&format!("{distances:?} frames forward"), &path);
        }
    }
}

#[test]
fn frames_stepped_back_to_are_exact() {
    let video = TestVideo::at(FrameRate::FPS_30);
    let last = video.frame_count - 1;
    let back_from = |first: u64, count: u64| (0..count).map(move |step| first.saturating_sub(step));
    // From the end, over two keyframes; then from a jump, forward again, and back.
    let mut path: Vec<u64> = back_from(last, 150).collect();
    path.extend(back_from(100, 45));
    path.extend(56..75);
    path.extend(back_from(74, 80));
    // Back and forth around one frame, then by ten.
    path.extend([200, 199, 201, 198, 202, 200, 190, 180, 210, 170, 171, 169]);
    video.check_path("steps back", &path);
}

#[test]
fn random_jumps_are_exact() {
    let video = TestVideo::at(FrameRate::FPS_30);
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let path: Vec<u64> = (0..120)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % video.frame_count
        })
        .collect();
    video.check_path("jumps", &path);
}

#[test]
fn a_quick_picture_is_never_late_and_changes_nothing_to_the_next_ones() {
    let video = TestVideo::at(FrameRate::FPS_30);
    for (opening, mut source) in video.sources() {
        for (turn, index) in [0, 40, 41, 42, 130, 95, 300, 299, 7, 359, 180, 181]
            .into_iter()
            .enumerate()
        {
            let moment = video.moment_in(index, turn);
            let quick = number_of(&source.quick_frame_near(moment).unwrap());
            // Two seconds at most: the keyframe before.
            assert!(
                quick <= index && index - quick < 60,
                "{opening}: frame {quick} for frame {index}"
            );
            // The exact frame, one after it and one before are still what they are.
            for (asked, exact) in [index, index + 1, index.saturating_sub(1)]
                .into_iter()
                .map(|asked| asked.min(video.frame_count - 1))
                .map(|asked| (asked, video.moment_in(asked, turn)))
            {
                if turn % 2 == 0 {
                    let shown = number_of(&source.frame_at(exact).unwrap());
                    assert_eq!(shown, asked, "{opening}, after a quick picture");
                }
            }
        }
    }
}

#[test]
fn a_quick_picture_of_an_original_is_the_keyframe_before_whole() {
    let video = TestVideo::at(FrameRate::FPS_30);
    for (opening, mut source) in video.sources() {
        if opening == "proxy" {
            // Its keyframes are so close together that the exact frame is as quick.
            continue;
        }
        let before = source.quick_frame_near(video.moment_in(110, 1)).unwrap();
        let keyframe = number_of(&before);
        assert!(keyframe < 110, "{opening}: decoded up to frame {keyframe}");
        // Another moment of the same keyframe costs no decoding.
        let again = source.quick_frame_near(video.moment_in(100, 0)).unwrap();
        assert!(Arc::ptr_eq(&before, &again), "{opening}");
        // Decoded alone, it has the same pixels as after the frames before it.
        let exact = source.frame_at(video.moment_in(keyframe, 0)).unwrap();
        assert!(before == exact, "{opening}: frame {keyframe}");
    }
}

/// Writes a barcode video at 30 frames per second with `encoder_name`, with frames out of
/// order in the file (B-frames), into the format `path` ends with. `None` when this build
/// of FFmpeg does not have the encoder.
fn write_with_frames_out_of_order(path: &Path, encoder_name: &str, frame_count: u32) -> Option<()> {
    const SIZE: (u32, u32) = (320, 240);
    ffmpeg::init().unwrap();
    let codec = ffmpeg::encoder::find_by_name(encoder_name)?;
    let time_base = ffmpeg::Rational(1, 30);
    let mut output = ffmpeg::format::output(path).unwrap();
    let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
        .encoder()
        .video()
        .unwrap();
    encoder.set_width(SIZE.0);
    encoder.set_height(SIZE.1);
    encoder.set_format(ffmpeg::format::Pixel::YUV420P);
    encoder.set_time_base(time_base);
    encoder.set_frame_rate(Some(ffmpeg::Rational(30, 1)));
    encoder.set_gop(60);
    encoder.set_max_b_frames(2);
    encoder.set_bit_rate(1_000_000);
    let mut encoder = encoder.open().unwrap();
    let mut stream = output.add_stream(codec).unwrap();
    stream.set_time_base(time_base);
    stream.set_parameters(&encoder);
    output.write_header().unwrap();
    let mut write_ready_packets = |encoder: &mut ffmpeg::encoder::Video| {
        let mut packet = ffmpeg::Packet::empty();
        while encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(0);
            packet.rescale_ts(time_base, output.stream(0).unwrap().time_base());
            packet.write_interleaved(&mut output).unwrap();
        }
    };
    for index in 0..frame_count {
        let VideoFrame::Yuv420(barcode) = frame_index_barcode_yuv(SIZE.0, SIZE.1, index) else {
            panic!("the barcode is drawn in YUV");
        };
        let mut picture = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::YUV420P, SIZE.0, SIZE.1);
        for (plane, (pixels, width)) in [
            (barcode.y_plane(), 320),
            (barcode.u_plane(), 160),
            (barcode.v_plane(), 160),
        ]
        .into_iter()
        .enumerate()
        {
            let stride = picture.stride(plane);
            for (row, line) in pixels.chunks_exact(width).enumerate() {
                picture.data_mut(plane)[row * stride..][..width].copy_from_slice(line);
            }
        }
        picture.set_pts(Some(i64::from(index)));
        encoder.send_frame(&picture).unwrap();
        write_ready_packets(&mut encoder);
    }
    encoder.send_eof().unwrap();
    write_ready_packets(&mut encoder);
    output.write_trailer().unwrap();
    Some(())
}

/// Formats older than MP4 each have a trap for jumps. AVI files give no time to show a
/// frame at, only one to decode it at: the first frame comes a little after zero, and the
/// last ones have no time at all, as in MPEG-PS. They refuse to jump before their start,
/// where a jump that lands late aims. MPEG-TS files do not jump to keyframes.
#[test]
fn old_formats_give_the_same_frames_by_jumps_as_in_order() {
    const FRAME_COUNT: u64 = 200;
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let start_of = |index: u64| FrameRate::FPS_30.timestamp_of_frame(index);
    let mut tried = 0;
    for (encoder, extension) in [
        ("mpeg4", "avi"),
        ("libx264", "avi"),
        ("libx264", "ts"),
        ("mpeg2video", "mpg"),
    ] {
        let path = folder.path().join(format!("{encoder}.{extension}"));
        if write_with_frames_out_of_order(&path, encoder, FRAME_COUNT as u32).is_none() {
            continue;
        }
        tried += 1;
        let mut source = backend.open_video_source(&path).unwrap();
        let in_order: Vec<u64> = (0..FRAME_COUNT)
            .map(|index| number_of(&source.frame_at(start_of(index)).unwrap()))
            .collect();
        assert_eq!(in_order[0], 0);
        for (index, pair) in in_order.windows(2).enumerate() {
            assert!(
                pair[1] == pair[0] + 1 || (index < 3 && pair[1] == pair[0]),
                "{encoder} in {extension}: frame {} after {}",
                pair[1],
                pair[0]
            );
        }

        let last = FRAME_COUNT - 1;
        // Back from the end; each frame of the first two seconds from far away; then the
        // same once the file has been read past its end.
        let mut asked: Vec<u64> = (0..=last).rev().collect();
        asked.extend((0..60).flat_map(|index| [last, index]));
        asked.push(FRAME_COUNT + 60);
        asked.extend((0..60).flat_map(|index| [last, index]));
        for (opening, mut source) in [
            ("whole", backend.open_video_source(&path).unwrap()),
            (
                "for the preview",
                backend
                    .open_video_source_for_preview(&path, None, PREVIEW_LONGER_SIDE)
                    .unwrap(),
            ),
        ] {
            for (turn, &index) in asked.iter().enumerate() {
                let shown = number_of(&source.frame_at(start_of(index)).unwrap());
                let expected = in_order.get(index as usize).copied().unwrap_or(last);
                assert_eq!(
                    shown, expected,
                    "{encoder} in {extension}, {opening}, move {turn} to frame {index}"
                );
            }
        }
    }
    assert!(tried >= 2, "FFmpeg always has its own MPEG encoders");
}

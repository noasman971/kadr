//! Proxies made by the FFmpeg backend (decision record 0055): a 4K video written
//! by FFmpeg for the test, its description, and a proxy that shows the same
//! frame at every time, in order and out of order, with the source's colours.
//! Transparent videos (PNG pictures with alpha) are described so, and get none;
//! proxies of RGB videos show the colours the export writes.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use ffmpeg_next::Rational;
use ffmpeg_next::format::Pixel;
use kadr_core::media_asset::{MediaKind, PictureSize};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::test_patterns::{frame_index_barcode_yuv, read_frame_index_barcode};
use kadr_media::{
    AudioBuffer, ChromaSubsampling, EncodingSpeed, ExportSinkSettings, FfmpegBackend, MediaBackend,
    VideoCodec, VideoEncoderPreference, VideoFrame, VideoProxyOutcome, VideoProxySettings,
    VideoQuality, YuvColorSpace, YuvPicture,
};

const SAMPLE_RATE: u32 = 48_000;
const FRAMES_PER_KEYFRAME: u32 = 5;

fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
    PictureSize {
        width_in_pixels,
        height_in_pixels,
    }
}

/// Writes `frame_count` barcode frames (each shows its number) with silence.
fn write_barcode_video(
    backend: &FfmpegBackend,
    path: &Path,
    picture_size: PictureSize,
    frame_rate: FrameRate,
    frame_count: u32,
) {
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.to_path_buf(),
            width_in_pixels: picture_size.width_in_pixels,
            height_in_pixels: picture_size.height_in_pixels,
            frame_rate,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    for frame_index in 0..frame_count {
        sink.write_video_frame(&frame_index_barcode_yuv(
            picture_size.width_in_pixels,
            picture_size.height_in_pixels,
            frame_index,
        ))
        .unwrap();
    }
    let duration = frame_rate.timestamp_of_frame(u64::from(frame_count));
    let samples = (duration.as_seconds() * f64::from(SAMPLE_RATE)) as usize;
    sink.write_audio(&AudioBuffer::silence(SAMPLE_RATE, samples))
        .unwrap();
    sink.finish().unwrap();
}

fn make_proxy(backend: &FfmpegBackend, source: &Path, proxy_size: PictureSize) -> PathBuf {
    let output_path = source.with_extension("proxy.mp4");
    let outcome = backend
        .make_video_proxy(
            &VideoProxySettings {
                source_path: source.to_path_buf(),
                output_path: output_path.clone(),
                picture_size: proxy_size,
                frames_per_keyframe: FRAMES_PER_KEYFRAME,
            },
            &mut |_| ControlFlow::Continue(()),
        )
        .unwrap();
    assert_eq!(outcome, VideoProxyOutcome::Finished);
    output_path
}

/// The frame number shown at `time`.
fn frame_number_at(source: &mut dyn kadr_media::VideoFrameSource, time: Timestamp) -> u32 {
    read_frame_index_barcode(&source.frame_at(time).unwrap())
}

/// Times inside each frame: its start, and just before the next one starts.
fn times_inside_frames(frame_rate: FrameRate, frame_count: u32) -> Vec<(u32, Timestamp)> {
    (0..frame_count)
        .flat_map(|frame_index| {
            let start = frame_rate.timestamp_of_frame(u64::from(frame_index));
            let next = frame_rate.timestamp_of_frame(u64::from(frame_index) + 1);
            let last_moment = next.checked_sub(TimeSpan::from_ticks(1)).unwrap();
            [(frame_index, start), (frame_index, last_moment)]
        })
        .collect()
}

#[test]
fn a_4k_video_is_described_and_its_proxy_shows_the_same_frame_at_every_time() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let source = folder.path().join("barcode_4k.mp4");
    let frame_count = 36;
    write_barcode_video(
        &backend,
        &source,
        size(3840, 2160),
        FrameRate::FPS_30,
        frame_count,
    );

    let details = backend.describe_video_stream(&source).unwrap();
    assert_eq!(details.codec_name, "h264");
    assert_eq!(details.picture_size, size(3840, 2160));
    assert_eq!(details.frame_rate, Some(FrameRate::FPS_30));
    assert_eq!(details.bits_per_sample, 8);
    assert_eq!(details.chroma_subsampling, ChromaSubsampling::Yuv420);
    assert!(details.is_eight_bit_yuv420());
    assert!(details.bit_rate_in_bits_per_second.is_some());
    assert!(!details.has_transparency);

    let proxy = make_proxy(&backend, &source, size(1920, 1080));
    let proxy_description = backend.probe(&proxy).unwrap();
    assert_eq!(proxy_description.kind, MediaKind::Video);
    assert_eq!(proxy_description.picture_size, Some(size(1920, 1080)));
    assert_eq!(proxy_description.frame_rate, Some(FrameRate::FPS_30));
    assert!(!proxy_description.has_audio(), "proxies carry no sound");

    let mut original_frames = backend.open_video_source(&source).unwrap();
    let mut proxy_frames = backend.open_video_source(&proxy).unwrap();
    for (frame_index, time) in times_inside_frames(FrameRate::FPS_30, frame_count) {
        assert_eq!(
            frame_number_at(proxy_frames.as_mut(), time),
            frame_index,
            "at {time}"
        );
    }
    // Out of order: backwards, far ahead, then back again.
    for frame_index in [30, 3, 17, 16, 35, 0, 11, 29, 2] {
        let time = FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let shown_by_proxy = frame_number_at(proxy_frames.as_mut(), time);
        assert_eq!(u64::from(shown_by_proxy), frame_index, "at {time}");
        assert_eq!(
            frame_number_at(original_frames.as_mut(), time),
            shown_by_proxy
        );
    }
    // Past the end, both hold their last frame.
    let after_the_end = FrameRate::FPS_30.timestamp_of_frame(u64::from(frame_count) + 5);
    assert_eq!(
        frame_number_at(proxy_frames.as_mut(), after_the_end),
        frame_count - 1
    );
}

#[test]
fn ntsc_frame_times_are_kept() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let source = folder.path().join("barcode_ntsc.mp4");
    let frame_count = 40;
    write_barcode_video(
        &backend,
        &source,
        size(640, 360),
        FrameRate::FPS_29_97,
        frame_count,
    );

    let proxy = make_proxy(&backend, &source, size(320, 180));

    let mut proxy_frames = backend.open_video_source(&proxy).unwrap();
    for (frame_index, time) in times_inside_frames(FrameRate::FPS_29_97, frame_count) {
        assert_eq!(
            frame_number_at(proxy_frames.as_mut(), time),
            frame_index,
            "at {time}"
        );
    }
}

#[test]
fn small_proxies_keep_the_colour_matrix_of_their_source() {
    // A 720p source is read as BT.709; an untagged 360-line file would be read
    // as BT.601, so the proxy must say BT.709 itself.
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let source = folder.path().join("barcode_720p.mp4");
    write_barcode_video(&backend, &source, size(1280, 720), FrameRate::FPS_30, 5);

    let proxy = make_proxy(&backend, &source, size(640, 360));

    let frame = backend
        .open_video_source(&proxy)
        .unwrap()
        .frame_at(Timestamp::ZERO)
        .unwrap();
    let VideoFrame::Yuv420(picture) = frame.as_ref() else {
        panic!("a proxy's pictures are YUV 4:2:0");
    };
    assert_eq!(picture.color_space(), YuvColorSpace::BT709_LIMITED);
}

/// Writes `frame_count` PNG pictures in `format` (RGB24 or RGBA) into a
/// QuickTime file at 30 fps, each pixel given by `pixel_at(x, y)` as RGBA.
fn write_png_video(
    path: &Path,
    format: Pixel,
    picture_size: PictureSize,
    frame_count: i64,
    pixel_at: impl Fn(u32, u32) -> [u8; 4],
) {
    let bytes_per_pixel = match format {
        Pixel::RGB24 => 3,
        Pixel::RGBA => 4,
        _ => panic!("PNG pictures here are RGB24 or RGBA"),
    };
    let (width, height) = (picture_size.width_in_pixels, picture_size.height_in_pixels);
    let time_base = Rational::new(1, 30);
    let codec = ffmpeg_next::encoder::find(ffmpeg_next::codec::Id::PNG).unwrap();
    let mut output = ffmpeg_next::format::output_as(path, "mov").unwrap();
    let mut encoder = ffmpeg_next::codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()
        .unwrap();
    encoder.set_width(width);
    encoder.set_height(height);
    encoder.set_format(format);
    encoder.set_time_base(time_base);
    encoder.set_frame_rate(Some(Rational::new(30, 1)));
    if output
        .format()
        .flags()
        .contains(ffmpeg_next::format::Flags::GLOBAL_HEADER)
    {
        encoder.set_flags(ffmpeg_next::codec::Flags::GLOBAL_HEADER);
    }
    let mut encoder = encoder.open_with(ffmpeg_next::Dictionary::new()).unwrap();
    let mut stream = output.add_stream(codec).unwrap();
    stream.set_parameters(&encoder);
    stream.set_time_base(time_base);
    output.write_header().unwrap();
    let stream_time_base = output.stream(0).unwrap().time_base();
    let write_ready_packets =
        |encoder: &mut ffmpeg_next::encoder::Video,
         output: &mut ffmpeg_next::format::context::Output| {
            let mut packet = ffmpeg_next::Packet::empty();
            while encoder.receive_packet(&mut packet).is_ok() {
                packet.set_stream(0);
                packet.set_duration(1);
                packet.rescale_ts(time_base, stream_time_base);
                packet.write_interleaved(output).unwrap();
            }
        };
    for frame_index in 0..frame_count {
        let mut picture = ffmpeg_next::frame::Video::new(format, width, height);
        let stride = picture.stride(0);
        let data = picture.data_mut(0);
        for y in 0..height {
            for x in 0..width {
                let start = y as usize * stride + x as usize * bytes_per_pixel;
                data[start..start + bytes_per_pixel]
                    .copy_from_slice(&pixel_at(x, y)[..bytes_per_pixel]);
            }
        }
        picture.set_pts(Some(frame_index));
        encoder.send_frame(&picture).unwrap();
        write_ready_packets(&mut encoder, &mut output);
    }
    encoder.send_eof().unwrap();
    write_ready_packets(&mut encoder, &mut output);
    output.write_trailer().unwrap();
}

#[test]
fn transparent_videos_are_described_so_and_get_no_proxy() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    // A lower third: see-through on the left, opaque white on the right.
    let transparent = folder.path().join("lower_third.mov");
    write_png_video(&transparent, Pixel::RGBA, size(320, 180), 3, |x, _| {
        [255, 255, 255, if x < 160 { 0 } else { 255 }]
    });
    let opaque = folder.path().join("screen.mov");
    write_png_video(&opaque, Pixel::RGB24, size(320, 180), 3, |_, _| {
        [0, 255, 0, 255]
    });

    let read = backend
        .open_video_source(&transparent)
        .unwrap()
        .frame_at(Timestamp::ZERO)
        .unwrap();
    let VideoFrame::Rgba(image) = read.as_ref() else {
        panic!("transparent pictures are read as RGBA");
    };
    assert_eq!(
        image.get_pixel(10, 90).0[3],
        0,
        "read with its transparency"
    );
    assert!(
        backend
            .describe_video_stream(&transparent)
            .unwrap()
            .has_transparency
    );
    assert!(
        !backend
            .describe_video_stream(&opaque)
            .unwrap()
            .has_transparency
    );

    let refused = backend.make_video_proxy(
        &VideoProxySettings {
            source_path: transparent,
            output_path: folder.path().join("proxy.mp4"),
            picture_size: size(320, 180),
            frames_per_keyframe: FRAMES_PER_KEYFRAME,
        },
        &mut |_| ControlFlow::Continue(()),
    );
    let error = refused.unwrap_err().to_string();
    assert!(error.contains("transparent"), "{error}");
}

/// Pure green, pure red, pure blue and a skin tone, one per quarter.
const QUARTER_COLOURS: [[u8; 4]; 4] = [
    [0, 255, 0, 255],
    [255, 0, 0, 255],
    [0, 0, 255, 255],
    [224, 172, 140, 255],
];

#[test]
fn proxies_of_rgb_videos_show_the_colours_the_export_writes() {
    // A 720-line RGB screen recording. Its proxy was once converted to YUV with
    // swscale's BT.601 coefficients but tagged BT.709: pure green showed as
    // about (0, 216, 0) in the preview.
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let source = folder.path().join("screen_recording.mov");
    write_png_video(&source, Pixel::RGB24, size(1280, 720), 3, |x, y| {
        QUARTER_COLOURS[usize::from(x >= 640) + 2 * usize::from(y >= 360)]
    });
    assert!(
        !backend
            .describe_video_stream(&source)
            .unwrap()
            .has_transparency
    );
    let proxy = make_proxy(&backend, &source, size(640, 360));

    let original = backend
        .open_video_source(&source)
        .unwrap()
        .frame_at(Timestamp::ZERO)
        .unwrap();
    let VideoFrame::Rgba(original_image) = original.as_ref() else {
        panic!("RGB pictures are read as RGBA");
    };
    // What the export writes: the canvas's RGB turned into BT.709 YUV.
    let exported = YuvPicture::from_rgba(original_image, YuvColorSpace::BT709_LIMITED).to_rgba();
    let shown = backend
        .open_video_proxy(&proxy)
        .unwrap()
        .frame_at(Timestamp::ZERO)
        .unwrap();
    let VideoFrame::Yuv420(proxy_picture) = shown.as_ref() else {
        panic!("a proxy's pictures are YUV 4:2:0");
    };
    assert_eq!(proxy_picture.color_space(), YuvColorSpace::BT709_LIMITED);
    let shown_image = proxy_picture.to_rgba();
    for (quarter, colour) in QUARTER_COLOURS.iter().enumerate() {
        let (column, row) = (quarter as u32 % 2, quarter as u32 / 2);
        let in_export = exported.get_pixel(320 + 640 * column, 180 + 360 * row).0;
        let in_proxy = shown_image.get_pixel(160 + 320 * column, 90 + 180 * row).0;
        for channel in 0..3 {
            assert!(
                in_export[channel].abs_diff(in_proxy[channel]) <= 6,
                "{colour:?}: the export shows {in_export:?}, the proxy {in_proxy:?}"
            );
        }
    }
}

#[test]
fn making_a_proxy_stops_when_asked() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let source = folder.path().join("barcode.mp4");
    write_barcode_video(&backend, &source, size(640, 360), FrameRate::FPS_30, 30);
    let mut frames_seen = 0;

    let outcome = backend
        .make_video_proxy(
            &VideoProxySettings {
                source_path: source.clone(),
                output_path: folder.path().join("proxy.mp4"),
                picture_size: size(320, 180),
                frames_per_keyframe: FRAMES_PER_KEYFRAME,
            },
            &mut |_| {
                frames_seen += 1;
                if frames_seen == 3 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        )
        .unwrap();

    assert_eq!(outcome, VideoProxyOutcome::Cancelled);
    assert_eq!(frames_seen, 3);
}

#[test]
fn a_proxy_that_cannot_be_written_fails_without_waiting_for_the_video() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let source = folder.path().join("barcode.mp4");
    // Many more pictures than wait between the threads: those that decode and shrink
    // must stop although nobody takes the rest.
    write_barcode_video(&backend, &source, size(640, 360), FrameRate::FPS_30, 90);
    let mut frames_seen = 0;

    let result = backend.make_video_proxy(
        &VideoProxySettings {
            source_path: source,
            output_path: folder.path().join("no such folder").join("proxy.mp4"),
            picture_size: size(320, 180),
            frames_per_keyframe: FRAMES_PER_KEYFRAME,
        },
        &mut |_| {
            frames_seen += 1;
            ControlFlow::Continue(())
        },
    );

    assert!(result.is_err());
    assert_eq!(frames_seen, 0);
}

#[test]
fn odd_or_empty_proxy_sizes_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let source = folder.path().join("barcode.mp4");
    write_barcode_video(&backend, &source, size(640, 360), FrameRate::FPS_30, 3);
    for picture_size in [size(321, 180), size(0, 180)] {
        let result = backend.make_video_proxy(
            &VideoProxySettings {
                source_path: source.clone(),
                output_path: folder.path().join("proxy.mp4"),
                picture_size,
                frames_per_keyframe: FRAMES_PER_KEYFRAME,
            },
            &mut |_| ControlFlow::Continue(()),
        );
        assert!(result.is_err(), "{picture_size:?}");
    }
}

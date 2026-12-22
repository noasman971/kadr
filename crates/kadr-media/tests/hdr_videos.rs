//! HDR videos, as phones film them, read as SDR ones (decision record 0072).
//!
//! `fixtures/hdr_hlg_bt2020.mp4` and `fixtures/hdr_pq_bt2020.mp4` are ten frames of
//! 320 × 240 in HEVC Main 10, BT.2020, limited range: eight flat patches of
//! 80 × 120, four greys then four colours. They were written with FFmpeg's `geq`
//! filter and libx265 from samples worked out outside Kadr, from the formulas of
//! ITU-R BT.2100 and SMPTE ST 2084, as were the colours expected here: these tests
//! do not check Kadr's maths against itself. (Setting the colours needs FFmpeg's
//! `setparams` filter: the output options alone leave the transfer curve out.)

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use kadr_core::media_asset::PictureSize;
use kadr_core::time::{FrameRate, Timestamp};
use kadr_media::test_patterns::frame_index_barcode_yuv;
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, FfmpegBackend, MediaBackend, VideoCodec,
    VideoEncoderPreference, VideoFrame, VideoProxyOutcome, VideoProxySettings, VideoQuality,
    YuvColorSpace, YuvPicture,
};

const HLG_VIDEO: &[u8] = include_bytes!("fixtures/hdr_hlg_bt2020.mp4");
const PQ_VIDEO: &[u8] = include_bytes!("fixtures/hdr_pq_bt2020.mp4");

/// The BT.709 limited-range Y, U and V each patch must become.
const EXPECTED_PATCHES: [(&str, [u8; 3]); 8] = [
    ("black", [16, 128, 128]),
    ("an 18 % grey card, 26 cd/m²", [102, 128, 128]),
    ("the white of a page, 203 cd/m²", [209, 128, 128]),
    ("the brightest light, 1000 cd/m²", [235, 128, 128]),
    ("skin", [134, 114, 151]),
    ("red", [64, 114, 190]),
    ("green", [117, 90, 77]),
    ("blue", [64, 186, 114]),
];
/// Patches on a row.
const PATCHES_PER_ROW: usize = 4;
/// Codes a patch may be off: the rounding of 10-bit samples and of the encoder.
const TOLERANCE: u8 = 3;

fn write_fixture(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn yuv_picture_at(backend: &FfmpegBackend, path: &Path, time: Timestamp) -> YuvPicture {
    let frame = backend
        .open_video_source(path)
        .unwrap()
        .frame_at(time)
        .unwrap();
    let VideoFrame::Yuv420(picture) = frame.as_ref() else {
        panic!("a video's pictures are YUV 4:2:0");
    };
    picture.clone()
}

/// Checks the middle of each patch, whatever the picture's size.
fn assert_patches_are_as_expected(picture: &YuvPicture, tolerance: u8, context: &str) {
    assert_eq!(
        picture.color_space(),
        YuvColorSpace::BT709_LIMITED,
        "{context}"
    );
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    for (index, (name, expected)) in EXPECTED_PATCHES.iter().enumerate() {
        let column = (index % PATCHES_PER_ROW * 2 + 1) * width / (PATCHES_PER_ROW * 2);
        let row = (index / PATCHES_PER_ROW * 2 + 1) * height / 4;
        let chroma_position = row / 2 * width.div_ceil(2) + column / 2;
        let shown = [
            picture.y_plane()[row * width + column],
            picture.u_plane()[chroma_position],
            picture.v_plane()[chroma_position],
        ];
        for (value, expected_value) in shown.iter().zip(expected) {
            assert!(
                value.abs_diff(*expected_value) <= tolerance,
                "{context}, {name}: {shown:?} instead of {expected:?}"
            );
        }
    }
}

#[test]
fn phone_hdr_videos_are_read_with_the_colours_of_an_sdr_screen() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    for (name, bytes) in [("hlg.mp4", HLG_VIDEO), ("pq.mp4", PQ_VIDEO)] {
        let video = write_fixture(folder.path(), name, bytes);
        for time in [0, 200] {
            let time = Timestamp::from_milliseconds(time);
            let picture = yuv_picture_at(&backend, &video, time);
            assert_eq!((picture.width(), picture.height()), (320, 240));
            assert_patches_are_as_expected(&picture, TOLERANCE, &format!("{name} at {time}"));
        }
    }
}

#[test]
fn the_proxy_of_an_hdr_video_is_an_sdr_video_of_the_same_colours() {
    // Its own H.264 encoder adds a code or two.
    const PROXY_TOLERANCE: u8 = 5;
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    for (name, bytes) in [("hlg.mp4", HLG_VIDEO), ("pq.mp4", PQ_VIDEO)] {
        let source_path = write_fixture(folder.path(), name, bytes);
        let output_path = source_path.with_extension("proxy.mp4");
        let outcome = backend
            .make_video_proxy(
                &VideoProxySettings {
                    source_path,
                    output_path: output_path.clone(),
                    picture_size: PictureSize {
                        width_in_pixels: 160,
                        height_in_pixels: 120,
                    },
                    frames_per_keyframe: 5,
                },
                &mut |_| ControlFlow::Continue(()),
            )
            .unwrap();
        assert_eq!(outcome, VideoProxyOutcome::Finished);

        assert_eq!(
            backend
                .describe_video_stream(&output_path)
                .unwrap()
                .bits_per_sample,
            8
        );
        // Untagged, so small a video would be read as BT.601; tagged HDR, it would
        // be converted a second time.
        let picture = yuv_picture_at(&backend, &output_path, Timestamp::ZERO);
        assert_eq!((picture.width(), picture.height()), (160, 120));
        assert_patches_are_as_expected(&picture, PROXY_TOLERANCE, &format!("proxy of {name}"));
    }
}

/// The first picture of a video as FFmpeg's decoder gives it, tightly packed.
fn planes_from_the_decoder(path: &Path) -> [Vec<u8>; 3] {
    let mut input = ffmpeg_next::format::input(path).unwrap();
    let stream = input
        .streams()
        .best(ffmpeg_next::media::Type::Video)
        .unwrap();
    let stream_index = stream.index();
    let mut decoder = ffmpeg_next::codec::context::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut picture = ffmpeg_next::frame::Video::empty();
    let mut has_picture = false;
    for (packet_stream, packet) in input.packets() {
        if packet_stream.index() == stream_index {
            decoder.send_packet(&packet).unwrap();
            has_picture = decoder.receive_frame(&mut picture).is_ok();
        }
        if has_picture {
            break;
        }
    }
    if !has_picture {
        decoder.send_eof().unwrap();
        decoder.receive_frame(&mut picture).unwrap();
    }
    assert_eq!(picture.format(), ffmpeg_next::format::Pixel::YUV420P);
    std::array::from_fn(|plane| {
        let width = picture.plane_width(plane) as usize;
        picture
            .data(plane)
            .chunks(picture.stride(plane))
            .take(picture.plane_height(plane) as usize)
            .flat_map(|row| &row[..width])
            .copied()
            .collect()
    })
}

#[test]
fn an_ordinary_video_is_read_to_the_byte_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let backend = FfmpegBackend::new().unwrap();
    let path = folder.path().join("ordinary.mp4");
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.clone(),
            width_in_pixels: 640,
            height_in_pixels: 360,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: 48_000,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    for frame_index in 0..5 {
        sink.write_video_frame(&frame_index_barcode_yuv(640, 360, frame_index))
            .unwrap();
    }
    sink.finish().unwrap();

    let picture = yuv_picture_at(&backend, &path, Timestamp::ZERO);

    let [y_plane, u_plane, v_plane] = planes_from_the_decoder(&path);
    assert_eq!(picture.color_space(), YuvColorSpace::BT709_LIMITED);
    assert!(picture.y_plane() == y_plane, "Y changed");
    assert!(picture.u_plane() == u_plane, "U changed");
    assert!(picture.v_plane() == v_plane, "V changed");
}

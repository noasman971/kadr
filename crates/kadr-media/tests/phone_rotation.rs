//! Videos filmed by a phone held vertically (decision record 0070): the file
//! stores pictures lying on their side and the rotation that shows them upright.
//! The test writes an ordinary MP4 file, then the rotation into its header, as
//! phones do.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ops::ControlFlow;
use std::path::Path;

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, Timestamp};
use kadr_media::{
    AudioBuffer, EncodingSpeed, ExportSinkSettings, FfmpegBackend, MediaBackend, VideoCodec,
    VideoEncoderPreference, VideoFrame, VideoProxyOutcome, VideoProxySettings, VideoQuality,
    YuvColorSpace, YuvPicture,
};

const SAMPLE_RATE: u32 = 48_000;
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

/// A picture whose four quarters have different brightnesses and colours.
fn quarters_picture() -> VideoFrame {
    let (width, height) = (STORED_SIZE.width_in_pixels, STORED_SIZE.height_in_pixels);
    let quarter = |x: u32, y: u32, width: u32, height: u32, values: [u8; 4]| {
        values[usize::from(x >= width / 2) + 2 * usize::from(y >= height / 2)]
    };
    let plane = |width: u32, height: u32, values: [u8; 4]| -> Vec<u8> {
        (0..height)
            .flat_map(|y| (0..width).map(move |x| quarter(x, y, width, height, values)))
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

/// Writes ten frames of [`quarters_picture`], with silence.
fn write_video(backend: &FfmpegBackend, path: &Path) {
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.to_path_buf(),
            width_in_pixels: STORED_SIZE.width_in_pixels,
            height_in_pixels: STORED_SIZE.height_in_pixels,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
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
}

/// Writes the rotation `[a, b, c, d]` in the video track's header of an MP4 file.
fn write_rotation(path: &Path, [a, b, c, d]: [i32; 4]) {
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
        let is_version_1 = bytes[header] == 1;
        let matrix_start = header + if is_version_1 { 52 } else { 40 };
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

/// A video with this rotation, in `directory`.
fn rotated_video(
    backend: &FfmpegBackend,
    directory: &Path,
    rotation: [i32; 4],
) -> std::path::PathBuf {
    let path = directory.join("phone.mp4");
    write_video(backend, &path);
    write_rotation(&path, rotation);
    path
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
    let backend = FfmpegBackend::new().unwrap();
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
            "filmed vertically, mirrored",
            [0, ONE, ONE, 0],
            PictureOrientation {
                is_transposed: true,
                is_flipped_horizontally: false,
                is_flipped_vertically: false,
            },
            [TOP_LEFT, BOTTOM_LEFT, TOP_RIGHT, BOTTOM_RIGHT],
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
        let path = rotated_video(&backend, directory.path(), rotation);
        let upright_size = orientation.turned_size(STORED_SIZE);

        let description = backend.probe(&path).unwrap();
        assert_eq!(description.picture_size, Some(upright_size), "{context}");
        let details = backend.describe_video_stream(&path).unwrap();
        assert_eq!(details.picture_size, upright_size, "{context}");
        assert_eq!(details.orientation, orientation, "{context}");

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
    let backend = FfmpegBackend::new().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = rotated_video(&backend, directory.path(), [0, ONE, -ONE, 0]);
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
fn a_proxy_of_a_phone_video_is_upright_and_carries_no_rotation() {
    let backend = FfmpegBackend::new().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = rotated_video(&backend, directory.path(), [0, ONE, -ONE, 0]);
    let proxy_path = directory.path().join("proxy.mp4");
    let proxy_size = PictureSize {
        width_in_pixels: 96,
        height_in_pixels: 160,
    };
    let outcome = backend
        .make_video_proxy(
            &VideoProxySettings {
                source_path: path,
                output_path: proxy_path.clone(),
                picture_size: proxy_size,
                frames_per_keyframe: 5,
            },
            &mut |_| ControlFlow::Continue(()),
        )
        .unwrap();
    assert_eq!(outcome, VideoProxyOutcome::Finished);

    let details = backend.describe_video_stream(&proxy_path).unwrap();
    assert_eq!(details.picture_size, proxy_size);
    assert_eq!(details.orientation, PictureOrientation::UPRIGHT);
    let frame = backend
        .open_video_proxy(&proxy_path)
        .unwrap()
        .frame_at(Timestamp::from_milliseconds(100))
        .unwrap();
    assert_eq!(size_of(&frame), proxy_size);
    assert_quarters(
        &frame,
        [BOTTOM_LEFT, TOP_LEFT, BOTTOM_RIGHT, TOP_RIGHT],
        "proxy",
    );
}

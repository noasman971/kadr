//! Projects with a video filmed by a phone held vertically (decision record 0070).
//! The video is exported upright, and a project saved before rotations were
//! applied must hide the same face whether it could be corrected at opening or not.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};
use kadr_core::color::Color;
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
};
use kadr_core::effect::{
    BlurShape, BlurStyle, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
    TrackingConfidence,
};
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::{MediaAssetDescription, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::project_files::turn_sideways_media_upright;
use kadr_engine::still_frames::clip_pictures_at;
use kadr_engine::{ExportCancellation, ExportRequest, RendererPreference, export_project};
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, MediaBackend, VideoCodec, VideoEncoderPreference,
    VideoFrame, VideoQuality,
};

mod support;
use support::{TestMediaBackend, keep_export_for_inspection, test_media_backend};

const STORED: PictureSize = PictureSize {
    width_in_pixels: 320,
    height_in_pixels: 192,
};
const UPRIGHT: PictureSize = PictureSize {
    width_in_pixels: 192,
    height_in_pixels: 320,
};
/// The "face": a white square on grey, near the top-left corner of the stored picture.
const FACE: PixelRegion = PixelRegion {
    left_in_pixels: 40.0,
    top_in_pixels: 32.0,
    width_in_pixels: 48.0,
    height_in_pixels: 48.0,
};

/// A half-second video with a face, stored lying, with a quarter turn clockwise.
fn write_phone_video(directory: &Path) -> PathBuf {
    let path = directory.join("phone.mp4");
    let backend = test_media_backend();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.clone(),
            width_in_pixels: STORED.width_in_pixels,
            height_in_pixels: STORED.height_in_pixels,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: 48_000,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Balanced,
        })
        .unwrap();
    let is_face =
        |value: u32, start: f32, length: f32| (start..start + length).contains(&(value as f32));
    let picture = RgbaImage::from_fn(STORED.width_in_pixels, STORED.height_in_pixels, |x, y| {
        let in_face = is_face(x, FACE.left_in_pixels, FACE.width_in_pixels)
            && is_face(y, FACE.top_in_pixels, FACE.height_in_pixels);
        let level = if in_face { 250 } else { 110 };
        Rgba([level, level, level, 255])
    });
    for _ in 0..15 {
        sink.write_video_frame(&VideoFrame::Rgba(picture.clone()))
            .unwrap();
    }
    sink.finish().unwrap();
    write_phone_rotation(&path);
    path
}

/// Writes "turn a quarter turn clockwise" in the video track's header.
fn write_phone_rotation(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let one = 1_i32 << 16;
    let matrix: Vec<u8> = [0, one, 0, -one, 0, 0, 0, 0, 1 << 30]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let headers: Vec<usize> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, name)| *name == b"tkhd")
        .map(|(position, _)| position + 4)
        .collect();
    for header in headers {
        // The matrix of a version 0 header, then the width (0 for sound).
        let (start, end) = (header + 40, header + 76);
        assert_eq!(bytes[header], 0, "a version 0 header");
        if bytes[end..end + 4] != [0; 4] {
            bytes[start..end].copy_from_slice(&matrix);
        }
    }
    fs::write(path, bytes).unwrap();
}

/// What a version of Kadr that ignored rotations described.
fn lying_description(backend: &TestMediaBackend, video: &Path) -> MediaAssetDescription {
    MediaAssetDescription {
        picture_size: Some(STORED),
        ..backend.probe(video).unwrap()
    }
}

/// A project saved by such a version, with the face hidden by a black mask.
fn old_project(description: MediaAssetDescription) -> (Project, ClipId) {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    let media_id = session
        .execute(ImportMedia::new(description))
        .unwrap()
        .first_media_asset_id()
        .unwrap();
    let track_id = session
        .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap();
    let clip_id = session
        .execute(AddClip::media(
            track_id,
            media_id,
            Timestamp::ZERO,
            Timestamp::from_milliseconds(400),
            Timestamp::ZERO,
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    session
        .execute(AddEffect::new(
            clip_id,
            EffectKind::TrackedBlur(TrackedBlur {
                style: BlurStyle::SolidFill {
                    color: Color::BLACK,
                },
                shape: BlurShape::Rectangle,
                region_samples: vec![RegionSample {
                    source_time: Timestamp::ZERO,
                    region: FACE,
                    confidence: TrackingConfidence::Confident,
                    origin: RegionSampleOrigin::UserSelection,
                }],
                ..TrackedBlur::with_default_style()
            }),
        ))
        .unwrap();
    (session.project().clone(), clip_id)
}

/// The size of the clip's picture, how many of its pixels show the face, and the
/// middle of the mask.
fn picture_facts(
    project: &Project,
    backend: &TestMediaBackend,
    clip_id: ClipId,
) -> (PictureSize, usize, (u32, u32)) {
    let picture = clip_pictures_at(
        project,
        backend,
        clip_id,
        &[Timestamp::from_milliseconds(100)],
    )
    .unwrap()
    .remove(0)
    .picture;
    let face_pixels = picture.pixels().filter(|pixel| pixel.0[0] > 190).count();
    let masked: Vec<(u32, u32)> = picture
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0[0] < 20)
        .map(|(x, y, _)| (x, y))
        .collect();
    let count = masked.len().max(1) as u32;
    let middle = (
        masked.iter().map(|(x, _)| x).sum::<u32>() / count,
        masked.iter().map(|(_, y)| y).sum::<u32>() / count,
    );
    let size = PictureSize {
        width_in_pixels: picture.width(),
        height_in_pixels: picture.height(),
    };
    (size, face_pixels, middle)
}

/// The middle of a picture's face (its bright pixels).
fn middle_of_face(picture: &RgbaImage) -> (u32, u32) {
    let face: Vec<(u32, u32)> = picture
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0[0] > 190)
        .map(|(x, y, _)| (x, y))
        .collect();
    let count = face.len().max(1) as u32;
    (
        face.iter().map(|(x, _)| x).sum::<u32>() / count,
        face.iter().map(|(_, y)| y).sum::<u32>() / count,
    )
}

#[test]
fn a_phone_video_is_exported_upright() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_phone_video(directory.path());
    let backend = test_media_backend();
    let description = backend.probe(&video).unwrap();
    assert_eq!(description.picture_size, Some(UPRIGHT));
    let settings = ProjectSettings {
        canvas_size: UPRIGHT,
        frame_rate: FrameRate::FPS_30,
        ..ProjectSettings::vertical_1080x1920()
    };
    let mut session = EditSession::new(Project::new(settings)).unwrap();
    let media_id = session
        .execute(ImportMedia::new(description))
        .unwrap()
        .first_media_asset_id()
        .unwrap();
    let track_id = session
        .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap();
    session
        .execute(AddClip::media(
            track_id,
            media_id,
            Timestamp::ZERO,
            Timestamp::from_milliseconds(400),
            Timestamp::ZERO,
        ))
        .unwrap();
    let output_path = directory.path().join("export.mp4");
    export_project(
        session.project(),
        &backend,
        &ExportRequest {
            output_path: output_path.clone(),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::CpuOnly,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap();
    keep_export_for_inspection(&output_path, "phone_upright.mp4");

    // Upright pictures, stored upright: the stored picture's top-left corner is
    // the upright one's top-right corner.
    assert_eq!(
        backend.probe(&output_path).unwrap().picture_size,
        Some(UPRIGHT)
    );
    let picture = backend
        .open_video_source(&output_path)
        .unwrap()
        .frame_at(Timestamp::from_milliseconds(100))
        .unwrap()
        .to_rgba()
        .into_owned();
    assert_eq!(picture.dimensions(), (192, 320));
    let middle = middle_of_face(&picture);
    assert!(
        middle.0.abs_diff(192 - 56) <= 2 && middle.1.abs_diff(64) <= 2,
        "the face is at {middle:?}"
    );
}

#[test]
fn an_old_blur_hides_the_same_face_before_and_after_the_correction() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_phone_video(directory.path());
    let backend = test_media_backend();
    let (mut project, clip_id) = old_project(lying_description(&backend, &video));

    // The video could not be described at opening (unplugged drive, folder not
    // allowed to Claude), then can be read: everything stays lying together.
    assert_eq!(turn_sideways_media_upright(&mut project, &|_| None), 0);
    let (size, face_pixels, middle) = picture_facts(&project, &backend, clip_id);
    assert_eq!(size, STORED);
    assert_eq!(face_pixels, 0, "the face shows");
    assert!(middle.0.abs_diff(64) <= 2 && middle.1.abs_diff(56) <= 2);

    // Described at the next opening: everything is upright together. The stored
    // picture's top-left corner is the upright one's top-right corner.
    let corrected = turn_sideways_media_upright(&mut project, &|path| {
        backend.describe_video_stream(path).ok()
    });
    assert_eq!(corrected, 1);
    let (size, face_pixels, middle) = picture_facts(&project, &backend, clip_id);
    assert_eq!(size, UPRIGHT);
    assert_eq!(face_pixels, 0, "the face shows");
    assert!(
        middle.0.abs_diff(192 - 56) <= 2 && middle.1.abs_diff(64) <= 2,
        "the mask is at {middle:?}"
    );
}

/// Desktop only: the MediaCodec backend makes no proxies yet.
#[cfg(not(target_os = "android"))]
#[test]
fn a_proxy_has_the_files_upright_shape_whatever_the_project_describes() {
    use kadr_engine::proxies::{ProxyCache, ProxyMakingOutcome};
    use std::ops::ControlFlow;

    let directory = tempfile::tempdir().unwrap();
    let video = write_phone_video(directory.path());
    let backend = test_media_backend();
    let cache = ProxyCache::new(directory.path().join("proxies"));

    let made = cache
        .make_proxy(&backend, &lying_description(&backend, &video), |_| {
            ControlFlow::Continue(())
        })
        .unwrap();
    let ProxyMakingOutcome::Ready(proxy) = made else {
        panic!("the proxy was not cancelled");
    };
    assert_eq!(proxy.picture_size, UPRIGHT);
    assert_eq!(
        backend.probe(&proxy.proxy_path).unwrap().picture_size,
        Some(UPRIGHT)
    );
}

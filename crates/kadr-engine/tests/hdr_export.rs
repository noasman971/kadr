//! A clip filmed in HDR by a phone, in the preview and in an export: the colours of
//! an ordinary screen (decision record 0072). The videos are `kadr-media`'s
//! fixtures (`crates/kadr-media/tests/hdr_videos.rs` says what they hold), read
//! here with the platform's own backend, on Android too.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use image::RgbaImage;
use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
use kadr_core::history::EditSession;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::preview::PreviewRenderer;
use kadr_engine::{ExportCancellation, ExportRequest, RendererPreference, export_project};
use kadr_media::{EncodingSpeed, MediaBackend, VideoCodec, VideoEncoderPreference, VideoQuality};

mod support;
use support::{TestMediaBackend, keep_export_for_inspection, test_media_backend};

const HLG_VIDEO: &[u8] = include_bytes!("../../kadr-media/tests/fixtures/hdr_hlg_bt2020.mp4");
const PQ_VIDEO: &[u8] = include_bytes!("../../kadr-media/tests/fixtures/hdr_pq_bt2020.mp4");

const CANVAS: PictureSize = PictureSize {
    width_in_pixels: 320,
    height_in_pixels: 240,
};
const SHOWN_MOMENT: Timestamp = Timestamp::from_milliseconds(100);

/// What each patch of the videos must look like, in R, G and B: the colour it was
/// made from, or for the greys above the knee, the tone-mapped one.
const EXPECTED_PATCHES: [(&str, [u8; 3]); 8] = [
    ("black", [0, 0, 0]),
    ("an 18 % grey card", [100, 100, 100]),
    ("the white of a page", [224, 224, 224]),
    ("the brightest light", [255, 255, 255]),
    ("skin", [179, 128, 107]),
    ("red", [166, 26, 26]),
    ("green", [26, 153, 38]),
    ("blue", [31, 51, 179]),
];
/// Patches on a row.
const PATCHES_PER_ROW: u32 = 4;
/// Levels a patch may be off, after 8-bit YUV and an H.264 encoder.
const TOLERANCE: u8 = 10;

fn project_showing(backend: &TestMediaBackend, video: &Path) -> Project {
    let settings = ProjectSettings {
        canvas_size: CANVAS,
        frame_rate: FrameRate::FPS_30,
        ..ProjectSettings::vertical_1080x1920()
    };
    let mut session = EditSession::new(Project::new(settings)).unwrap();
    let media_id = session
        .execute(ImportMedia::new(backend.probe(video).unwrap()))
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
            Timestamp::from_milliseconds(300),
            Timestamp::ZERO,
        ))
        .unwrap();
    session.project().clone()
}

fn assert_patches_are_as_expected(picture: &RgbaImage, context: &str) {
    let (width, height) = picture.dimensions();
    for (index, (name, expected)) in (0_u32..).zip(EXPECTED_PATCHES) {
        let column = (index % PATCHES_PER_ROW * 2 + 1) * width / (PATCHES_PER_ROW * 2);
        let row = (index / PATCHES_PER_ROW * 2 + 1) * height / 4;
        let shown = picture.get_pixel(column, row).0;
        for (value, expected_value) in shown.iter().zip(expected) {
            assert!(
                value.abs_diff(expected_value) <= TOLERANCE,
                "{context}, {name}: {shown:?} instead of {expected:?}"
            );
        }
    }
}

#[test]
fn an_hdr_clip_has_the_colours_of_an_ordinary_screen_in_the_preview_and_the_export() {
    let directory = tempfile::tempdir().unwrap();
    let backend = test_media_backend();
    for (name, bytes) in [("hlg", HLG_VIDEO), ("pq", PQ_VIDEO)] {
        let video = directory.path().join(format!("{name}.mp4"));
        std::fs::write(&video, bytes).unwrap();
        let project = project_showing(&backend, &video);

        let preview = PreviewRenderer::new(RendererPreference::CpuOnly)
            .unwrap()
            .render_frame(&project, &backend, SHOWN_MOMENT, CANVAS)
            .unwrap()
            .to_rgba();
        assert_patches_are_as_expected(&preview, &format!("the preview of {name}"));

        let output_path = directory.path().join(format!("{name}_export.mp4"));
        export_project(
            &project,
            &backend,
            &ExportRequest {
                output_path: output_path.clone(),
                video_codec: VideoCodec::H264,
                video_quality: VideoQuality::Recommended,
                video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
                encoding_speed: EncodingSpeed::Fast,
                renderer_preference: RendererPreference::CpuOnly,
                copies_unchanged_parts: false,
            },
            &mut |_| {},
            &ExportCancellation::new(),
        )
        .unwrap();
        keep_export_for_inspection(&output_path, &format!("hdr_{name}.mp4"));
        let exported = backend
            .open_video_source(&output_path)
            .unwrap()
            .frame_at(SHOWN_MOMENT)
            .unwrap()
            .to_rgba()
            .into_owned();
        assert_patches_are_as_expected(&exported, &format!("the export of {name}"));
    }
}

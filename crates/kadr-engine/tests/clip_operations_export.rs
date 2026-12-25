//! Freeze frames and mirrored clips in exports and in the preview (phase 8m):
//! a freeze holds the frame it was taken at for its whole duration and pushes
//! the rest of the clip later, and a mirrored clip is drawn flipped, by the CPU
//! and the GPU alike. The video shows its frame number as a barcode, so each
//! exported frame tells which source frame it is, and a mirrored one reads
//! with its bars in reverse order.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use kadr_core::commands::{
    AddClip, AddTrack, CreatedObject, CreatedObjectsExt, FreezeFrame, ImportMedia, SetClipFlip,
    TrackPosition,
};
use kadr_core::history::EditSession;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::preview::PreviewRenderer;
use kadr_engine::{ExportCancellation, ExportRequest, RendererPreference, export_project};
use kadr_media::test_patterns::{
    BARCODE_BIT_COUNT, BeepPattern, TestVideoDescription, read_frame_index_barcode,
    write_test_video,
};
use kadr_media::{
    EncodingSpeed, MediaBackend, VideoCodec, VideoEncoderPreference, VideoFrame, VideoQuality,
};

mod support;
use support::{keep_export_for_inspection, test_media_backend};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const FRAME_RATE: FrameRate = FrameRate::FPS_30;
/// The timeline frame the freeze is taken at (0.5 s), and how many frames it
/// lasts (1 s).
const FREEZE_FRAME_INDEX: u64 = 15;
const FREEZE_FRAME_COUNT: u64 = 30;

/// Makes the tests of this file render one at a time: the calling test waits for
/// its turn, and keeps it until its thread ends. Software GPUs (WARP, lavapipe)
/// crash now and then when several tests render at once (`gpu_matches_cpu.rs`).
fn wait_for_a_turn_on_the_gpu() {
    static TURN: Mutex<()> = Mutex::new(());
    thread_local! {
        static HELD_TURN: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
    }
    HELD_TURN.with(|held_turn| {
        let mut held_turn = held_turn.borrow_mut();
        if held_turn.is_none() {
            // A test that failed while holding the turn must not fail the others.
            *held_turn = Some(TURN.lock().unwrap_or_else(PoisonError::into_inner));
        }
    });
}

fn frame_time(frame_index: u64) -> Timestamp {
    FRAME_RATE.timestamp_of_frame(frame_index)
}

/// What a barcode of `frame_index` reads as once mirrored: its bars in
/// reverse order (the picture's width is a whole number of bars).
fn mirrored_reading_of(frame_index: u32) -> u32 {
    frame_index.reverse_bits() >> (u32::BITS - BARCODE_BIT_COUNT)
}

/// A 2-second, 30 fps barcode video.
fn barcode_video(directory: &Path) -> PathBuf {
    let path = directory.join("barcode.mp4");
    let duration = TimeSpan::from_whole_seconds(2);
    write_test_video(
        &test_media_backend(),
        &TestVideoDescription {
            output_path: path.clone(),
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
            frame_rate: FRAME_RATE,
            duration,
            audio_sample_rate_in_hertz: 48_000,
            sound: BeepPattern::every_second(
                1_000.0,
                0.5,
                duration,
                TimeSpan::from_milliseconds(200),
            ),
        },
    )
    .unwrap();
    path
}

/// The barcode video on a canvas of its size, frozen at 0.5 s for 1 s; the
/// rest of it, from 1.5 s to 3 s, mirrored left to right.
fn frozen_and_mirrored_project(video: &Path) -> Project {
    let backend = test_media_backend();
    let settings = ProjectSettings {
        canvas_size: PictureSize {
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
        },
        frame_rate: FRAME_RATE,
        ..ProjectSettings::landscape_1080p()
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
    let clip_id = session
        .execute(AddClip::media(
            track_id,
            media_id,
            Timestamp::ZERO,
            Timestamp::from_whole_seconds(2),
            Timestamp::ZERO,
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    let created = session
        .execute(FreezeFrame::new(
            clip_id,
            frame_time(FREEZE_FRAME_INDEX),
            TimeSpan::from_whole_seconds(1),
        ))
        .unwrap();
    let [CreatedObject::Clip(_still_id), CreatedObject::Clip(rest_id)] = created.as_slice() else {
        panic!("a freeze inside a clip makes the still and the rest of the clip: {created:?}");
    };
    session
        .execute(SetClipFlip::new(*rest_id).horizontally(true))
        .unwrap();
    session.project().clone()
}

fn export(project: &Project, directory: &Path, renderer_preference: RendererPreference) -> PathBuf {
    wait_for_a_turn_on_the_gpu();
    let output_path = directory.join(format!("frozen-and-mirrored-{renderer_preference:?}.mp4"));
    export_project(
        project,
        &test_media_backend(),
        &ExportRequest {
            output_path: output_path.clone(),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference,
            copies_unchanged_parts: false,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap();
    keep_export_for_inspection(
        &output_path,
        &format!("frozen-and-mirrored-{renderer_preference:?}.mp4"),
    );
    output_path
}

/// The timeline frames checked, and the barcode each must read: before the
/// freeze, the frame it holds from its first frame to its last, then the rest
/// of the clip mirrored, starting again from the frame held.
fn expected_readings() -> Vec<(u64, u32)> {
    let held = FREEZE_FRAME_INDEX as u32;
    let after_freeze = FREEZE_FRAME_INDEX + FREEZE_FRAME_COUNT;
    vec![
        (9, 9),
        (FREEZE_FRAME_INDEX - 1, held - 1),
        (FREEZE_FRAME_INDEX, held),
        (FREEZE_FRAME_INDEX + 1, held),
        (30, held),
        (after_freeze - 1, held),
        (after_freeze, mirrored_reading_of(held)),
        (after_freeze + 5, mirrored_reading_of(held + 5)),
        (89, mirrored_reading_of(59)),
    ]
}

#[test]
fn a_freeze_frame_holds_its_frame_and_the_mirrored_rest_follows_in_the_export() {
    let directory = tempfile::tempdir().unwrap();
    let project = frozen_and_mirrored_project(&barcode_video(directory.path()));
    assert_eq!(
        project.timeline().duration(),
        TimeSpan::from_whole_seconds(3)
    );
    let backend = test_media_backend();
    for renderer_preference in [
        RendererPreference::CpuOnly,
        RendererPreference::GpuIfAvailable,
    ] {
        let output = export(&project, directory.path(), renderer_preference);
        let mut exported = backend.open_video_source(&output).unwrap();
        for (timeline_frame, expected) in expected_readings() {
            let frame = exported.frame_at(frame_time(timeline_frame)).unwrap();
            assert_eq!(
                read_frame_index_barcode(&frame),
                expected,
                "{renderer_preference:?} export, timeline frame {timeline_frame}"
            );
        }
    }
}

#[test]
fn the_preview_shows_the_freeze_frame_and_the_mirror_like_the_export() {
    let directory = tempfile::tempdir().unwrap();
    let project = frozen_and_mirrored_project(&barcode_video(directory.path()));
    let backend = test_media_backend();
    wait_for_a_turn_on_the_gpu();
    for renderer_preference in [
        RendererPreference::CpuOnly,
        RendererPreference::GpuIfAvailable,
    ] {
        let mut renderer = PreviewRenderer::new(renderer_preference).unwrap();
        // Backwards too: a freeze must not depend on what was shown before.
        let mut readings = expected_readings();
        readings.extend(expected_readings().into_iter().rev());
        for (timeline_frame, expected) in readings {
            let picture = renderer
                .render_frame(
                    &project,
                    &backend,
                    frame_time(timeline_frame),
                    PictureSize {
                        width_in_pixels: WIDTH,
                        height_in_pixels: HEIGHT,
                    },
                )
                .unwrap();
            assert_eq!(
                read_frame_index_barcode(&VideoFrame::Yuv420(picture)),
                expected,
                "{renderer_preference:?} preview, timeline frame {timeline_frame}"
            );
        }
    }
}

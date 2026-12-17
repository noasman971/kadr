//! Proxies in the engine (decision records 0055 and 0046): the cache makes them
//! from a video larger than the platform's proxies, written for the test with the
//! platform's backend (4K with FFmpeg on a computer, 1080p with MediaCodec on
//! Android), the preview shows them instead of the original with the same frames
//! and the blurs in the same places, and the export never reads them.
//!
//! On Android, run with `scripts/run-android-tests.ps1` (`docs/android.md`).

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kadr_core::color::Color;
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
};
use kadr_core::effect::{
    BlurShape, BlurStyle, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
    TrackingConfidence,
};
use kadr_core::history::EditSession;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::preview::PreviewRenderer;
use kadr_engine::proxies::{ProxyCache, ProxyFormat, ProxyMakingOutcome, ReadyProxies, ReadyProxy};
use kadr_engine::{
    EncodingSpeed, ExportCancellation, ExportRequest, RendererPreference, VideoEncoderPreference,
    export_project,
};
use kadr_engine::{VideoCodec, VideoQuality};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, read_frame_index_barcode, write_test_video,
};
use kadr_media::{MediaBackend, VideoFrame, YuvPicture};

mod support;
use support::test_media_backend;

const FRAME_COUNT: u64 = 24;

/// Makes the tests of this file render one at a time: the calling test waits for
/// its turn, and keeps it until its thread ends.
///
/// Software GPUs (WARP on Windows, lavapipe on Linux) crash now and then when
/// several tests render at once: this file's preview and export tests crashed
/// CI's Linux with a segmentation fault. Same helper as in `gpu_matches_cpu.rs`.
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
const PREVIEW_SIZE: PictureSize = PictureSize {
    width_in_pixels: 960,
    height_in_pixels: 540,
};

fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
    PictureSize {
        width_in_pixels,
        height_in_pixels,
    }
}

/// A video larger than this platform's proxies: 4K on a computer, whose
/// proxies are 1080p; 1080p on a phone, whose proxies are 720p (and whose
/// emulator's software encoder writes no 4K).
fn video_larger_than_proxies() -> PictureSize {
    if cfg!(target_os = "android") {
        size(1920, 1080)
    } else {
        size(3840, 2160)
    }
}

/// The picture of each frame of an exported file.
fn exported_frames(path: &Path) -> Vec<VideoFrame> {
    let backend = test_media_backend();
    let mut source = backend.open_video_source(path).unwrap();
    (0..FRAME_COUNT)
        .map(|frame_index| {
            let time = FrameRate::FPS_30.timestamp_of_frame(frame_index);
            source.frame_at(time).unwrap().as_ref().clone()
        })
        .collect()
}

/// A barcode video (each frame shows its number) with a beep, at `picture_size`.
fn barcode_video(path: &Path, picture_size: PictureSize, frame_count: u64) -> PathBuf {
    let duration = TimeSpan::from_ticks(FrameRate::FPS_30.timestamp_of_frame(frame_count).ticks());
    write_test_video(
        &test_media_backend(),
        &TestVideoDescription {
            output_path: path.to_path_buf(),
            width_in_pixels: picture_size.width_in_pixels,
            height_in_pixels: picture_size.height_in_pixels,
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
    path.to_path_buf()
}

/// A 1920 × 1080 project showing `video` from the start, with `effects` on its clip.
fn project_showing(video: &Path, effects: Vec<EffectKind>) -> Project {
    let backend = test_media_backend();
    let mut session = EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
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
            FrameRate::FPS_30.timestamp_of_frame(FRAME_COUNT),
            Timestamp::ZERO,
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    for effect in effects {
        session.execute(AddEffect::new(clip_id, effect)).unwrap();
    }
    session.into_project()
}

fn make_proxy(cache: &ProxyCache, video: &Path) -> ReadyProxy {
    let backend = test_media_backend();
    let description = backend.probe(video).unwrap();
    match cache
        .make_proxy(&backend, &description, |_| ControlFlow::Continue(()))
        .unwrap()
    {
        ProxyMakingOutcome::Ready(proxy) => proxy,
        ProxyMakingOutcome::Cancelled => panic!("nothing cancelled the proxy"),
    }
}

fn preview_renderer(proxies: Option<&Arc<ReadyProxies>>) -> PreviewRenderer {
    wait_for_a_turn_on_the_gpu();
    let mut renderer = PreviewRenderer::new(RendererPreference::GpuIfAvailable).unwrap();
    if let Some(proxies) = proxies {
        renderer.use_proxies(Arc::clone(proxies));
    }
    renderer
}

fn preview_at(renderer: &mut PreviewRenderer, project: &Project, frame_index: u64) -> YuvPicture {
    let time = FrameRate::FPS_30.timestamp_of_frame(frame_index) + TimeSpan::from_milliseconds(5);
    renderer
        .render_frame(project, &test_media_backend(), time, PREVIEW_SIZE)
        .unwrap()
}

/// Exports `project`, and returns the file.
fn export(project: &Project, output_path: &Path) -> PathBuf {
    wait_for_a_turn_on_the_gpu();
    export_project(
        project,
        &test_media_backend(),
        &ExportRequest {
            output_path: output_path.to_path_buf(),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::GpuIfAvailable,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap();
    output_path.to_path_buf()
}

/// Whether two exports of the same project are the same. FFmpeg writes the
/// same bytes. Android's MP4 writer stamps each file with the time it was
/// written, so there every frame's picture is compared instead.
fn same_exports(first: &Path, second: &Path) -> bool {
    if cfg!(target_os = "android") {
        exported_frames(first) == exported_frames(second)
    } else {
        fs::read(first).unwrap() == fs::read(second).unwrap()
    }
}

#[test]
fn the_preview_shows_the_same_frames_from_a_proxy_and_the_export_never_reads_it() {
    let folder = tempfile::tempdir().unwrap();
    let video = barcode_video(
        &folder.path().join("barcode_large.mp4"),
        video_larger_than_proxies(),
        FRAME_COUNT,
    );
    let project = project_showing(&video, Vec::new());
    let export_before = export(&project, &folder.path().join("before.mp4"));

    let backend = test_media_backend();
    let cache = ProxyCache::new(folder.path().join("proxies"));
    let mut fractions = Vec::new();
    let outcome = cache
        .make_proxy(&backend, &backend.probe(&video).unwrap(), |progress| {
            fractions.push(progress.fraction());
            ControlFlow::Continue(())
        })
        .unwrap();
    let ProxyMakingOutcome::Ready(proxy) = outcome else {
        panic!("nothing cancelled the proxy");
    };
    let format = ProxyFormat::for_this_platform();
    assert_eq!(proxy.picture_size, format.largest_size);
    assert!(proxy.proxy_path.starts_with(cache.folder()));
    assert!(
        fractions.windows(2).all(|pair| pair[0] <= pair[1]),
        "{fractions:?}"
    );
    assert!(*fractions.last().unwrap() > 0.9, "{fractions:?}");
    assert_eq!(cache.ready_proxy_of(&video), Some(proxy.clone()));

    let proxies = Arc::new(ReadyProxies::new());
    proxies.add(proxy);
    let mut with_proxy = preview_renderer(Some(&proxies));
    let mut without_proxy = preview_renderer(None);
    for frame_index in [0, 1, 2, 12, 23, 5, 22, 0, 13] {
        let shown = preview_at(&mut with_proxy, &project, frame_index);
        assert_eq!(
            u64::from(read_frame_index_barcode(&VideoFrame::Yuv420(shown))),
            frame_index
        );
        let original = preview_at(&mut without_proxy, &project, frame_index);
        assert_eq!(
            u64::from(read_frame_index_barcode(&VideoFrame::Yuv420(original))),
            frame_index
        );
    }

    let export_after = export(&project, &folder.path().join("after.mp4"));
    assert!(
        same_exports(&export_before, &export_after),
        "the export is the same with a proxy"
    );
}

/// The smallest rectangle holding every bright pixel: left, top, right, bottom.
fn bright_area_of(picture: &YuvPicture) -> (u32, u32, u32, u32) {
    let width = picture.width();
    let mut bounds = (u32::MAX, u32::MAX, 0, 0);
    for (index, &luma) in picture.y_plane().iter().enumerate() {
        if luma > 128 {
            let (x, y) = (index as u32 % width, index as u32 / width);
            bounds = (
                bounds.0.min(x),
                bounds.1.min(y),
                bounds.2.max(x),
                bounds.3.max(y),
            );
        }
    }
    bounds
}

#[test]
fn blurs_are_hidden_in_the_same_place_on_the_proxy() {
    let folder = tempfile::tempdir().unwrap();
    let original_size = video_larger_than_proxies();
    let video = barcode_video(
        &folder.path().join("barcode_large.mp4"),
        original_size,
        FRAME_COUNT,
    );
    // A white box in the original's pixels, on frame 0 (all its bars are black):
    // from 40 % of the picture, a fifth of its width and height.
    let (width, height) = (
        original_size.width_in_pixels as f32,
        original_size.height_in_pixels as f32,
    );
    let white_box = EffectKind::TrackedBlur(TrackedBlur {
        style: BlurStyle::SolidFill {
            color: Color::WHITE,
        },
        shape: BlurShape::Rectangle,
        margin_in_percent: 0.0,
        edge_softness_in_pixels: 0.0,
        region_samples: vec![RegionSample {
            source_time: Timestamp::ZERO,
            region: PixelRegion {
                left_in_pixels: width * 0.4,
                top_in_pixels: height * 0.4,
                width_in_pixels: width * 0.2,
                height_in_pixels: height * 0.2,
            },
            confidence: TrackingConfidence::Confident,
            origin: RegionSampleOrigin::Tracker,
        }],
        hand_placed_boxes: Vec::new(),
        off_stretches: Vec::new(),
    });
    let project = project_showing(&video, vec![white_box]);
    let proxies = Arc::new(ReadyProxies::new());
    proxies.add(make_proxy(
        &ProxyCache::new(folder.path().join("proxies")),
        &video,
    ));

    let from_proxy = bright_area_of(&preview_at(
        &mut preview_renderer(Some(&proxies)),
        &project,
        0,
    ));
    let from_original = bright_area_of(&preview_at(&mut preview_renderer(None), &project, 0));

    // The box keeps its place on the 960 × 540 preview.
    let expected = (384, 216, 575, 323);
    for (found, wanted) in [from_proxy, from_original].into_iter().flat_map(|area| {
        [
            (area.0, expected.0),
            (area.1, expected.1),
            (area.2, expected.2),
            (area.3, expected.3),
        ]
    }) {
        assert!(
            found.abs_diff(wanted) <= 2,
            "{from_proxy:?} / {from_original:?}"
        );
    }
}

#[test]
fn a_source_written_again_gets_no_old_proxy_and_a_cancelled_one_leaves_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let video = barcode_video(&folder.path().join("small.mp4"), size(640, 360), 10);
    let cache = ProxyCache::new(folder.path().join("proxies"));
    make_proxy(&cache, &video);
    assert!(cache.ready_proxy_of(&video).is_some());

    barcode_video(&video, size(640, 360), 12);
    assert_eq!(cache.ready_proxy_of(&video), None);

    let backend = test_media_backend();
    let outcome = cache
        .make_proxy(&backend, &backend.probe(&video).unwrap(), |_| {
            ControlFlow::Break(())
        })
        .unwrap();
    assert_eq!(outcome, ProxyMakingOutcome::Cancelled);
    assert_eq!(cache.ready_proxy_of(&video), None);
    let unfinished: Vec<_> = fs::read_dir(cache.folder())
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".making"))
        .collect();
    assert!(unfinished.is_empty(), "{unfinished:?}");
    // Clearing frees what the first proxy took.
    assert!(cache.size_in_bytes() > 0);
    assert!(cache.remove_proxies_except(&Default::default()) > 0);
    assert_eq!(cache.size_in_bytes(), 0);
}

//! Stabilisation through MCP, as Claude does it: the analysis in the
//! background, the status once finished, an instant change of smoothing, the
//! mistakes explained, and a cancelled analysis.
//!
//! The video is a synthetic scene (`kadr_vision::synthetic_scenes`) filmed by
//! a camera that pans and shakes, encoded to H.264.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use image::{Rgba, RgbaImage};
use kadr_core::time::FrameRate;
use kadr_engine::FfmpegBackend;
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, MediaBackend, VideoCodec, VideoEncoderPreference,
    VideoFrame, VideoQuality,
};
use kadr_vision::synthetic_scenes::ShakenCameraFrame;
use kadr_vision::{Point, SimilarityTransform};
use serde_json::{Value, json};
use support::{TestServer, images_of, json_details};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FRAMES_PER_SECOND: u64 = 30;
const FRAME_RATE: FrameRate = FrameRate::FPS_30;

/// Longest wait for an analysis.
const ANALYSIS_TIMEOUT: Duration = Duration::from_secs(300);

/// Where the camera is at frame `index`: a slow pan with a shake and a little roll.
fn camera_at(index: u64) -> SimilarityTransform {
    // The camera goes back and forth so long videos stay over the background.
    let frame = (index % 120) as f32;
    SimilarityTransform {
        center: Point {
            x: WIDTH as f32 / 2.0,
            y: HEIGHT as f32 / 2.0,
        },
        shift_x_in_pixels: 0.5 * frame + 2.0 * (0.9 * frame).sin(),
        shift_y_in_pixels: 1.5 * (1.3 * frame).sin(),
        rotation_in_degrees: 0.3 * (0.7 * frame).sin(),
        scale_factor: 1.0,
    }
}

/// Writes `frame_count` frames filmed by the shaky camera as an H.264 video.
fn write_shaky_video(folder: &Path, frame_count: u64) -> PathBuf {
    let path = folder.join("shaky.mp4");
    let backend = FfmpegBackend::new().unwrap();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.clone(),
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
            frame_rate: FRAME_RATE,
            audio_sample_rate_in_hertz: 48_000,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    for index in 0..frame_count {
        let grey = ShakenCameraFrame {
            width: WIDTH as usize,
            height: HEIGHT as usize,
            background_seed: 7,
            camera: camera_at(index),
            moving_object: None,
            noise_amplitude: 0.0,
            noise_seed: 0,
        }
        .render();
        let picture = RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
            let value = grey.value(x as usize, y as usize).round().clamp(0.0, 255.0) as u8;
            Rgba([value, value, value, 255])
        });
        sink.write_video_frame(&VideoFrame::Rgba(picture)).unwrap();
    }
    sink.finish().unwrap();
    path
}

fn stabilization_task_id_in(text: &str) -> String {
    let start = text.find("stabilize-").unwrap();
    text[start..]
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '-'))
        .next()
        .unwrap()
        .to_string()
}

/// Polls get_stabilization_status until the task is no longer running.
async fn wait_for_analysis(server: &TestServer, task_id: &str) -> Value {
    let started = Instant::now();
    loop {
        let status = json_details(
            &server
                .call_ok("get_stabilization_status", json!({ "task_id": task_id }))
                .await,
        );
        if status["state"] != "running" {
            return status;
        }
        assert!(
            started.elapsed() < ANALYSIS_TIMEOUT,
            "the analysis did not finish: {status}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A project with the shaky video as its only clip; returns the clip id.
async fn project_with_shaky_video(server: &TestServer, frame_count: u64) -> u64 {
    let video = write_shaky_video(server.allowed_folder.path(), frame_count);
    server
        .create_project(
            json!({ "width_in_pixels": WIDTH, "height_in_pixels": HEIGHT,
                                "frames_per_second": FRAMES_PER_SECOND }),
        )
        .await;
    let media_id = server.import(&video).await;
    let added = server
        .call_ok("add_clip", json!({ "media_id": media_id }))
        .await;
    json_details(&added)["clip_id"].as_u64().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shaky_clip_is_steadied_checked_and_retuned() {
    let server = TestServer::start().await;
    let clip_id = project_with_shaky_video(&server, 60).await;

    let started = server
        .call_ok("stabilize_clip", json!({ "clip_id": clip_id }))
        .await;
    assert!(started.contains("get_stabilization_status"), "{started}");
    let task_id = stabilization_task_id_in(&started);
    assert_eq!(task_id, "stabilize-1");

    let status = wait_for_analysis(&server, &task_id).await;
    assert_eq!(status["state"], "finished", "{status}");
    let stabilization = &status["stabilization"];
    let effect_id = stabilization["effect_id"].as_u64().unwrap();
    assert_eq!(stabilization["smoothing_in_seconds"], 0.5);
    assert_eq!(stabilization["covers_whole_clip"], true);
    let zoom = stabilization["zoom_in_percent"].as_f64().unwrap();
    assert!(zoom > 0.0 && zoom < 20.0, "{status}");
    assert!(
        stabilization["largest_shift_in_pixels"].as_f64().unwrap() > 0.5,
        "{status}"
    );
    assert!(
        stabilization["moments_not_followed"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{status}"
    );

    // One undo step labelled for Claude, saved in the file.
    let info = server.call_ok("get_project_info", json!({})).await;
    assert!(
        info.contains(&format!("Claude: Stabilise clip {clip_id}")),
        "{info}"
    );
    let saved = std::fs::read_to_string(server.allowed_folder.path().join("edit.kadr")).unwrap();
    assert!(saved.contains("stabilization"), "{saved}");

    // Claude checks a steadied frame of the timeline.
    let frame = server
        .call("get_frame", json!({ "time_in_seconds": 1.0 }))
        .await;
    assert_eq!(images_of(&frame).len(), 1);

    // A stronger smoothing is instant: no new task.
    let changed = server
        .call_ok(
            "stabilize_clip",
            json!({ "clip_id": clip_id, "smoothing_in_seconds": 1.5 }),
        )
        .await;
    assert!(!changed.contains("stabilize-2"), "{changed}");
    let details = json_details(&changed);
    assert_eq!(details["effect_id"].as_u64().unwrap(), effect_id);
    assert_eq!(details["smoothing_in_seconds"], 1.5);
    let by_clip = json_details(
        &server
            .call_ok("get_stabilization_status", json!({ "clip_id": clip_id }))
            .await,
    );
    assert_eq!(by_clip["smoothing_in_seconds"], 1.5);

    // Undo goes back to the first smoothing.
    let undone = server.call_ok("undo", json!({})).await;
    assert!(undone.contains("Change the stabilisation"), "{undone}");
    let by_clip = json_details(
        &server
            .call_ok("get_stabilization_status", json!({ "clip_id": clip_id }))
            .await,
    );
    assert_eq!(by_clip["smoothing_in_seconds"], 0.5);

    // The clip's own picture is the source, not steadied: still readable.
    let clip_frame = server
        .call(
            "get_frame",
            json!({ "clip_id": clip_id, "time_in_seconds": 1.0 }),
        )
        .await;
    assert_eq!(images_of(&clip_frame).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn mistakes_are_explained_before_anything_runs() {
    let server = TestServer::start().await;
    let clip_id = project_with_shaky_video(&server, 30).await;

    let error = server
        .call_error(
            "stabilize_clip",
            json!({ "clip_id": clip_id, "smoothing_in_seconds": 20 }),
        )
        .await;
    assert!(error.contains("between"), "{error}");

    let error = server
        .call_error("stabilize_clip", json!({ "clip_id": 999 }))
        .await;
    assert!(error.contains("999"), "{error}");

    let error = server
        .call_error(
            "get_stabilization_status",
            json!({ "task_id": "stabilize-7" }),
        )
        .await;
    assert!(error.contains("no stabilisation task"), "{error}");

    let added = server.call_ok("add_text", json!({ "text": "Title" })).await;
    let text_clip_id = json_details(&added)["clip_id"].as_u64().unwrap();
    let error = server
        .call_error("stabilize_clip", json!({ "clip_id": text_clip_id }))
        .await;
    assert!(error.contains("video"), "{error}");

    // A second call on a stabilised clip without a smoothing says what to give.
    let started = server
        .call_ok("stabilize_clip", json!({ "clip_id": clip_id }))
        .await;
    let status = wait_for_analysis(&server, &stabilization_task_id_in(&started)).await;
    assert_eq!(status["state"], "finished", "{status}");
    let error = server
        .call_error("stabilize_clip", json!({ "clip_id": clip_id }))
        .await;
    assert!(error.contains("already stabilised"), "{error}");
}

/// A smoothing chosen while the clip is being analysed again stays once the
/// new analysis is added: it is not put back to the one the clip had when the
/// analysis started.
#[tokio::test(flavor = "multi_thread")]
async fn a_smoothing_changed_during_a_new_analysis_is_kept() {
    let server = TestServer::start().await;
    let clip_id = project_with_shaky_video(&server, 600).await;
    let started = server
        .call_ok("stabilize_clip", json!({ "clip_id": clip_id }))
        .await;
    let status = wait_for_analysis(&server, &stabilization_task_id_in(&started)).await;
    assert_eq!(status["state"], "finished", "{status}");

    let started_again = server
        .call_ok(
            "stabilize_clip",
            json!({ "clip_id": clip_id, "analyse_again": true }),
        )
        .await;
    let task_id = stabilization_task_id_in(&started_again);
    assert_eq!(task_id, "stabilize-2");
    let changed = server
        .call_ok(
            "stabilize_clip",
            json!({ "clip_id": clip_id, "smoothing_in_seconds": 2.0 }),
        )
        .await;
    assert_eq!(json_details(&changed)["smoothing_in_seconds"], 2.0);
    // The change was made while the new analysis ran.
    let running = json_details(
        &server
            .call_ok("get_stabilization_status", json!({ "task_id": task_id }))
            .await,
    );
    assert_eq!(running["state"], "running", "{running}");

    let status = wait_for_analysis(&server, &task_id).await;
    assert_eq!(status["state"], "finished", "{status}");
    assert_eq!(status["stabilization"]["smoothing_in_seconds"], 2.0);
    let by_clip = json_details(
        &server
            .call_ok("get_stabilization_status", json!({ "clip_id": clip_id }))
            .await,
    );
    assert_eq!(by_clip["smoothing_in_seconds"], 2.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_analysis_adds_nothing() {
    let server = TestServer::start().await;
    let clip_id = project_with_shaky_video(&server, 1_500).await;
    let started = server
        .call_ok("stabilize_clip", json!({ "clip_id": clip_id }))
        .await;
    let task_id = stabilization_task_id_in(&started);
    let cancelled = server
        .call_ok("cancel_stabilization", json!({ "task_id": task_id }))
        .await;
    assert!(cancelled.contains("cancelled"), "{cancelled}");
    let status = wait_for_analysis(&server, &task_id).await;
    assert_eq!(status["state"], "cancelled", "{status}");
    let by_clip = server
        .call_ok("get_stabilization_status", json!({ "clip_id": clip_id }))
        .await;
    assert!(by_clip.contains("is not stabilised"), "{by_clip}");
}

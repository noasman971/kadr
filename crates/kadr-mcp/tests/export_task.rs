//! Exporting through MCP: the tool answers at once with a task id, the status
//! tool follows it to the end, and the file is a real video.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::cell::RefCell;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kadr_engine::{FfmpegBackend, MediaBackend};
use serde_json::{Value, json};
use support::{TestServer, json_details, write_beeping_video};

/// Longest wait for a test export.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(600);

/// Makes the tests of this file that export run one at a time: the calling test
/// waits for its turn, and keeps it until its thread ends (the export itself
/// runs on the server's threads, while the test waits for it).
///
/// Software GPUs (WARP on Windows, lavapipe on Linux) crash now and then when
/// several exports render at once: this file's two exports crashed CI's Linux
/// with a segmentation fault. Same helper as in `kadr-engine`'s
/// `effects_export.rs` and `kadr-render`'s `gpu_matches_cpu.rs`.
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

/// Polls get_export_status until the task is no longer running.
async fn wait_for_export(server: &TestServer, task_id: &str) -> Value {
    let started = Instant::now();
    loop {
        let status = json_details(
            &server
                .call_ok("get_export_status", json!({ "task_id": task_id }))
                .await,
        );
        if status["state"] != "running" {
            return status;
        }
        assert!(
            started.elapsed() < EXPORT_TIMEOUT,
            "the export did not finish: {status}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn task_id_in(text: &str) -> String {
    let start = text.find("export-").unwrap();
    text[start..]
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '-'))
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_runs_in_the_background_and_produces_the_video() {
    wait_for_a_turn_on_the_gpu();
    let server = TestServer::start().await;
    let video = write_beeping_video(server.allowed_folder.path(), "source.mp4", 320, 240, 2);
    server
        .create_project(json!({ "width_in_pixels": 320, "height_in_pixels": 180 }))
        .await;
    let media_id = server.import(&video).await;
    server
        .call_ok("add_clip", json!({ "media_id": media_id }))
        .await;
    server
        .call_ok(
            "add_text",
            json!({ "text": "Bye", "start_time_in_seconds": 1, "duration_in_seconds": 1 }),
        )
        .await;

    // Same shape, twice the size: positions and texts are scaled.
    let output = server.allowed_path("final");
    let started = server
        .call_ok(
            "export",
            json!({ "output_path": output, "preset": "custom", "width_in_pixels": 640,
                    "height_in_pixels": 360, "quality": "draft" }),
        )
        .await;
    let task_id = task_id_in(&started);
    let status = wait_for_export(&server, &task_id).await;
    assert_eq!(status["state"], "finished", "{status}");
    assert_eq!(status["duration_in_seconds"], 2.0);

    let exported = server.allowed_folder.path().join("final.mp4");
    let description = FfmpegBackend::new().unwrap().probe(&exported).unwrap();
    let picture_size = description.picture_size.unwrap();
    assert_eq!(
        (picture_size.width_in_pixels, picture_size.height_in_pixels),
        (640, 360)
    );
    assert!(description.has_audio());

    // The same name again is refused, without touching the file.
    let size_before = std::fs::metadata(&exported).unwrap().len();
    let error = server
        .call_error("export", json!({ "output_path": output }))
        .await;
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(std::fs::metadata(&exported).unwrap().len(), size_before);

    // The list shows the finished task.
    let all = json_details(&server.call_ok("get_export_status", json!({})).await);
    assert_eq!(all.as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_of_another_shape_are_refused_with_the_way_forward() {
    let server = TestServer::start().await;
    server.create_project(json!({})).await;
    server.call_ok("add_text", json!({ "text": "Title" })).await;
    let error = server
        .call_error(
            "export",
            json!({ "output_path": server.allowed_path("vertical.mp4"), "preset": "tiktok_reels_shorts" }),
        )
        .await;
    assert!(error.contains("set_project_settings"), "{error}");

    let error = server
        .call_error("get_export_status", json!({ "task_id": "export-9" }))
        .await;
    assert!(error.contains("no export was started"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_export_leaves_no_file() {
    wait_for_a_turn_on_the_gpu();
    let server = TestServer::start().await;
    let video = write_beeping_video(server.allowed_folder.path(), "long.mp4", 320, 240, 10);
    server.create_project(json!({})).await;
    let media_id = server.import(&video).await;
    server
        .call_ok("add_clip", json!({ "media_id": media_id }))
        .await;

    let started = server
        .call_ok(
            "export",
            json!({ "output_path": server.allowed_path("cancelled.mp4") }),
        )
        .await;
    let task_id = task_id_in(&started);
    server
        .call_ok("cancel_export", json!({ "task_id": task_id }))
        .await;
    let status = wait_for_export(&server, &task_id).await;
    // A very fast machine may finish before the cancellation is seen.
    if status["state"] == "cancelled" {
        assert!(!server.allowed_folder.path().join("cancelled.mp4").exists());
    } else {
        assert_eq!(status["state"], "finished", "{status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_formats_tool_says_what_can_be_written_here() {
    let server = TestServer::start().await;
    let formats = json_details(&server.call_ok("get_export_formats", json!({})).await);

    let codecs: Vec<&str> = formats["video"]
        .as_array()
        .unwrap()
        .iter()
        .map(|codec| codec["video_codec"].as_str().unwrap())
        .collect();
    assert_eq!(codecs, ["h264", "hevc"]);
    assert_eq!(formats["video"][0]["is_default"], true);
    assert_eq!(formats["video"][0]["available"], true);
    // HEVC is either written here, with its encoders, or says why not.
    let hevc = &formats["video"][1];
    if hevc["available"] == true {
        assert!(!hevc["encoders"].as_array().unwrap().is_empty(), "{hevc}");
    } else {
        assert!(
            hevc["unavailable_reason"]
                .as_str()
                .unwrap()
                .contains("HEVC")
        );
    }
    let sound: Vec<&str> = formats["sound"]
        .as_array()
        .unwrap()
        .iter()
        .map(|format| format["format"].as_str().unwrap())
        .collect();
    assert_eq!(sound, ["m4a", "wav", "mp3"]);
    assert_eq!(formats["sound"][0]["available"], true);
    assert_eq!(formats["sound"][1]["available"], true);
    assert_eq!(formats["gif"]["default_size"], 320);
    assert_eq!(formats["gif"]["longest_seconds"], 60.0);
    assert_eq!(formats["picture"], json!(["png", "jpeg"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gif_the_sound_and_a_picture_are_exported_by_extension() {
    wait_for_a_turn_on_the_gpu();
    let server = TestServer::start().await;
    let video = write_beeping_video(server.allowed_folder.path(), "source.mp4", 320, 240, 2);
    server
        .create_project(json!({ "width_in_pixels": 320, "height_in_pixels": 240 }))
        .await;
    let media_id = server.import(&video).await;
    server
        .call_ok("add_clip", json!({ "media_id": media_id }))
        .await;

    // A GIF of one second, 120 pixels high.
    let started = server
        .call_ok(
            "export",
            json!({ "output_path": server.allowed_path("moment.gif"), "gif_size": 120,
                    "frames_per_second": 10, "start_time_in_seconds": 0.5,
                    "end_time_in_seconds": 1.5 }),
        )
        .await;
    let status = wait_for_export(&server, &task_id_in(&started)).await;
    assert_eq!(status["state"], "finished", "{status}");
    assert_eq!(status["duration_in_seconds"], 1.0);
    let gif = std::fs::read(server.allowed_folder.path().join("moment.gif")).unwrap();
    assert_eq!(&gif[..6], b"GIF89a");
    let (width, height) = (
        u16::from_le_bytes([gif[6], gif[7]]),
        u16::from_le_bytes([gif[8], gif[9]]),
    );
    assert_eq!((width, height), (160, 120));

    // The sound alone, as M4A: two seconds of it, and no picture.
    let started = server
        .call_ok(
            "export",
            json!({ "output_path": server.allowed_path("voice.m4a") }),
        )
        .await;
    let status = wait_for_export(&server, &task_id_in(&started)).await;
    assert_eq!(status["state"], "finished", "{status}");
    let description = FfmpegBackend::new()
        .unwrap()
        .probe(&server.allowed_folder.path().join("voice.m4a"))
        .unwrap();
    assert!(description.has_audio());
    assert!(description.picture_size.is_none(), "{description:?}");
    let seconds = description.duration.unwrap().as_seconds();
    assert!((seconds - 2.0).abs() < 0.05, "{seconds}");

    // The picture at one moment, at the 480p preset's size.
    let started = server
        .call_ok(
            "export",
            json!({ "output_path": server.allowed_path("still"), "format": "png",
                    "time_in_seconds": 1.2, "preset": "480p" }),
        )
        .await;
    let status = wait_for_export(&server, &task_id_in(&started)).await;
    assert_eq!(status["state"], "finished", "{status}");
    let picture = image::open(server.allowed_folder.path().join("still.png")).unwrap();
    assert_eq!((picture.width(), picture.height()), (640, 480));

    // Settings of another format are refused, with what applies.
    let error = server
        .call_error(
            "export",
            json!({ "output_path": server.allowed_path("voice.wav"), "video_codec": "hevc" }),
        )
        .await;
    assert!(error.contains("video_codec"), "{error}");
    let error = server
        .call_error(
            "export",
            json!({ "output_path": server.allowed_path("late.png"), "time_in_seconds": 9 }),
        )
        .await;
    assert!(error.contains("after the timeline"), "{error}");
}

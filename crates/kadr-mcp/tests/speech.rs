//! Automatic subtitles through the MCP server (decision record 0057): wrong
//! requests are refused with a sentence Claude can act on, before any model is
//! looked for, downloaded or run. Recognition itself is tested in
//! `kadr-engine/tests/automatic_subtitles.rs`, which needs a model.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::json;
use support::{TestServer, json_details, write_beeping_video};

#[tokio::test(flavor = "multi_thread")]
async fn wrong_transcription_requests_are_refused_before_anything_runs() {
    let server = TestServer::start().await;
    let error = server.call_error("transcribe_speech", json!({})).await;
    assert!(error.contains("project"), "{error}");

    server.create_project(json!({})).await;
    let error = server.call_error("transcribe_speech", json!({})).await;
    assert!(error.contains("empty"), "{error}");

    let video = write_beeping_video(server.allowed_folder.path(), "talk.mp4", 320, 180, 3);
    let media_id = server.import(&video).await;
    let added = server
        .call_ok("add_clip", json!({ "media_id": media_id }))
        .await;
    let track_id = json_details(&added)["track_id"].as_u64().unwrap();

    for (arguments, expected) in [
        (json!({ "language": "xx" }), "language code"),
        (json!({ "language": "auto" }), "omit language"),
        (
            json!({ "maximum_characters_per_cue": 5 }),
            "maximum_characters_per_cue",
        ),
        (
            json!({ "start_time_in_seconds": 2, "end_time_in_seconds": 1 }),
            "after start_time_in_seconds",
        ),
        (
            json!({ "start_time_in_seconds": 30 }),
            "after the timeline's end",
        ),
        (json!({ "track_id": track_id }), "not a subtitle track"),
        (json!({ "model": "huge" }), "balanced"),
        (json!({ "lang": "fr" }), "lang"),
    ] {
        let error = server
            .call_error("transcribe_speech", arguments.clone())
            .await;
        assert!(error.contains(expected), "{arguments}: {error}");
    }

    let status = server.call_ok("get_transcription_status", json!({})).await;
    assert!(status.contains("No transcription"), "{status}");
    let error = server
        .call_error("get_transcription_status", json!({ "task_id": "speech-9" }))
        .await;
    assert!(error.contains("speech-9"), "{error}");
    let error = server
        .call_error("cancel_transcription", json!({ "task_id": "speech-9" }))
        .await;
    assert!(error.contains("speech-9"), "{error}");
}

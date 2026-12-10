//! Phase 8j through MCP: muting and hiding a track with `set_track`, and a
//! title's entry and exit animations set by `add_text` and `edit_text`, shown
//! by `get_clip`, and refused by `add_transition`.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::{TestServer, json_details};

async fn add_track(server: &TestServer, kind: &str) -> u64 {
    json_details(&server.call_ok("add_track", json!({ "kind": kind })).await)["track_id"]
        .as_u64()
        .unwrap()
}

async fn track_in_timeline(server: &TestServer, track_id: u64) -> Value {
    let timeline = json_details(&server.call_ok("get_timeline", json!({})).await);
    timeline["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["track_id"] == track_id)
        .cloned()
        .unwrap_or_else(|| panic!("no track {track_id} in {timeline}"))
}

async fn clip_view(server: &TestServer, clip_id: u64) -> Value {
    json_details(
        &server
            .call_ok("get_clip", json!({ "clip_id": clip_id }))
            .await,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_track_is_muted_and_hidden_in_one_undo_step() {
    let server = TestServer::start().await;
    server.create_project(json!({})).await;
    let video = add_track(&server, "video").await;

    let answer = server
        .call_ok(
            "set_track",
            json!({ "track_id": video, "muted": true, "hidden": true }),
        )
        .await;
    assert!(answer.contains("is muted and hidden"), "{answer}");
    let details = json_details(&answer);
    assert_eq!(details["is_muted"], true);
    assert_eq!(details["is_hidden"], true);

    let again = server
        .call_ok("set_track", json!({ "track_id": video, "hidden": true }))
        .await;
    assert!(again.contains("already like that"), "{again}");

    // The repeated call added no step: one undo brings both back.
    server.call_ok("undo", json!({})).await;
    let track = track_in_timeline(&server, video).await;
    assert_eq!(track["is_muted"], false);
    assert_eq!(track["is_hidden"], false);

    server
        .call_ok("set_track", json!({ "track_id": video, "hidden": true }))
        .await;
    let shown = server
        .call_ok("set_track", json!({ "track_id": video, "hidden": false }))
        .await;
    assert!(shown.contains("is shown"), "{shown}");
    assert_eq!(track_in_timeline(&server, video).await["is_hidden"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn set_track_refuses_what_a_track_does_not_have() {
    let server = TestServer::start().await;
    server.create_project(json!({})).await;
    let video = add_track(&server, "video").await;
    let audio = add_track(&server, "audio").await;
    let subtitles = add_track(&server, "subtitle").await;

    let refused = server
        .call_error("set_track", json!({ "track_id": audio, "hidden": true }))
        .await;
    assert!(refused.contains("no picture to hide"), "{refused}");
    let refused = server
        .call_error("set_track", json!({ "track_id": subtitles, "muted": true }))
        .await;
    assert!(refused.contains("no sound to mute"), "{refused}");
    let refused = server
        .call_error("set_track", json!({ "track_id": video }))
        .await;
    assert!(refused.contains("nothing to change"), "{refused}");
    let refused = server
        .call_error("set_track", json!({ "track_id": video, "mute": true }))
        .await;
    assert!(refused.contains("mute"), "{refused}");

    // A subtitle track can be hidden, an audio track muted.
    server
        .call_ok(
            "set_track",
            json!({ "track_id": subtitles, "hidden": true }),
        )
        .await;
    server
        .call_ok("set_track", json!({ "track_id": audio, "muted": true }))
        .await;
    assert_eq!(
        track_in_timeline(&server, subtitles).await["is_hidden"],
        true
    );
    assert_eq!(track_in_timeline(&server, audio).await["is_muted"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_title_gets_its_animations_from_add_text_and_edit_text() {
    let server = TestServer::start().await;
    server.create_project(json!({})).await;
    let added = server
        .call_ok(
            "add_text",
            json!({ "text": "Hello", "duration_in_seconds": 3,
                    "entry_animation": { "style": "slide", "direction": "left",
                                         "duration_in_seconds": 0.5 },
                    "exit_animation": { "style": "fade" } }),
        )
        .await;
    let title = json_details(&added)["clip_id"].as_u64().unwrap();

    let view = clip_view(&server, title).await;
    assert_eq!(view["entry_animation"]["style"], "slide");
    assert_eq!(view["entry_animation"]["direction"], "left");
    assert_eq!(view["entry_animation"]["duration_in_seconds"], 0.5);
    assert_eq!(view["exit_animation"]["style"], "fade");
    assert_eq!(view["exit_animation"]["duration_in_seconds"], 0.8);
    assert!(view["exit_animation"]["direction"].is_null());

    // A new kind keeps the duration; a slide's direction goes with it.
    server
        .call_ok(
            "edit_text",
            json!({ "clip_id": title, "entry_animation": { "style": "pop" } }),
        )
        .await;
    let view = clip_view(&server, title).await;
    assert_eq!(view["entry_animation"]["style"], "pop");
    assert_eq!(view["entry_animation"]["duration_in_seconds"], 0.5);
    assert!(view["entry_animation"]["direction"].is_null());
    assert_eq!(view["shows"], "Hello");

    server
        .call_ok(
            "edit_text",
            json!({ "clip_id": title, "exit_animation": { "style": "none" } }),
        )
        .await;
    assert!(clip_view(&server, title).await["exit_animation"].is_null());
    server.call_ok("undo", json!({})).await;
    assert_eq!(
        clip_view(&server, title).await["exit_animation"]["style"],
        "fade"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_title_animations_are_refused_and_change_nothing() {
    let server = TestServer::start().await;
    server.create_project(json!({})).await;
    let title = json_details(
        &server
            .call_ok(
                "add_text",
                json!({ "text": "Hi", "entry_animation": { "style": "fade" } }),
            )
            .await,
    )["clip_id"]
        .as_u64()
        .unwrap();

    let refused = server
        .call_error(
            "edit_text",
            json!({ "clip_id": title,
                    "entry_animation": { "style": "fade", "direction": "up" } }),
        )
        .await;
    assert!(
        refused.contains("entry_animation") && refused.contains("only a slide"),
        "{refused}"
    );
    let refused = server
        .call_error(
            "edit_text",
            json!({ "clip_id": title,
                    "exit_animation": { "style": "none", "duration_in_seconds": 1 } }),
        )
        .await;
    assert!(refused.contains("exit_animation"), "{refused}");
    let refused = server
        .call_error(
            "edit_text",
            json!({ "clip_id": title, "text": "Changed",
                    "entry_animation": { "duration_in_seconds": 61 } }),
        )
        .await;
    assert!(refused.contains("60"), "{refused}");
    // Refused as a whole: the words did not change either.
    let view = clip_view(&server, title).await;
    assert_eq!(view["shows"], "Hi");
    assert_eq!(view["entry_animation"]["duration_in_seconds"], 0.8);

    let refused = server
        .call_error(
            "add_transition",
            json!({ "clip_id": title, "edge": "start", "style": "fade" }),
        )
        .await;
    assert!(refused.contains("entry_animation"), "{refused}");
}

//! The sound basics through MCP (phase 8k): fades, a video's sound extracted,
//! every track muted at once, loudness measured and normalised.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::{TestServer, json_details, write_beeping_video};

async fn add_beeping_clip(server: &TestServer, seconds: u64) -> u64 {
    let video = write_beeping_video(server.allowed_folder.path(), "talk.mp4", 160, 120, seconds);
    server.create_project(json!({})).await;
    let media_id = server.import(&video).await;
    json_details(
        &server
            .call_ok("add_clip", json!({ "media_id": media_id }))
            .await,
    )["clip_id"]
        .as_u64()
        .unwrap()
}

async fn clip(server: &TestServer, clip_id: u64) -> Value {
    json_details(
        &server
            .call_ok("get_clip", json!({ "clip_id": clip_id }))
            .await,
    )
}

async fn muted_tracks(server: &TestServer) -> Vec<u64> {
    let timeline = json_details(&server.call_ok("get_timeline", json!({})).await);
    timeline["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|track| track["is_muted"] == true)
        .map(|track| track["track_id"].as_u64().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn fades_extraction_and_mute_all_are_undoable_steps() {
    let server = TestServer::start().await;
    let video_clip = add_beeping_clip(&server, 4).await;

    server
        .call_ok(
            "set_sound_fades",
            json!({ "clip_id": video_clip, "fade_in_seconds": 1 }),
        )
        .await;
    let details = clip(&server, video_clip).await;
    assert_eq!(details["sound_fades"]["fade_in_seconds"], 1.0, "{details}");
    assert_eq!(details["sound_fades"]["fade_out_seconds"], 0.0, "{details}");
    let error = server
        .call_error("set_sound_fades", json!({ "clip_id": video_clip }))
        .await;
    assert!(error.contains("nothing to change"), "{error}");
    let error = server
        .call_error(
            "set_sound_fades",
            json!({ "clip_id": video_clip, "fade_out_seconds": 61 }),
        )
        .await;
    assert!(error.contains("at most 60"), "{error}");

    let extracted = json_details(
        &server
            .call_ok("extract_audio", json!({ "clip_id": video_clip }))
            .await,
    );
    assert_eq!(extracted["track_was_added"], true, "{extracted}");
    let sound_clip = extracted["sound_clip_id"].as_u64().unwrap();
    let sound = clip(&server, sound_clip).await;
    assert_eq!(sound["kind"], "audio", "{sound}");
    assert_eq!(sound["track_id"], extracted["track_id"], "{sound}");
    assert_eq!(sound["sound_fades"]["fade_in_seconds"], 1.0, "{sound}");
    assert_eq!(sound["timeline_end_in_seconds"], 4.0, "{sound}");
    let video = clip(&server, video_clip).await;
    assert_eq!(video["volume"], 0.0, "{video}");
    assert!(video.get("sound_fades").is_none(), "{video}");
    let error = server
        .call_error("extract_audio", json!({ "clip_id": video_clip }))
        .await;
    assert!(error.contains("volume is 0"), "{error}");
    let error = server
        .call_error("extract_audio", json!({ "clip_id": sound_clip }))
        .await;
    assert!(error.contains("audio track"), "{error}");

    let muted = json_details(
        &server
            .call_ok("set_all_tracks_muted", json!({ "muted": true }))
            .await,
    );
    assert_eq!(
        muted["changed_track_ids"].as_array().unwrap().len(),
        2,
        "{muted}"
    );
    assert_eq!(muted_tracks(&server).await.len(), 2);
    let again = server
        .call_ok("set_all_tracks_muted", json!({ "muted": true }))
        .await;
    assert!(again.contains("already muted"), "{again}");

    server.call_ok("undo", json!({})).await;
    assert!(muted_tracks(&server).await.is_empty());
    server.call_ok("undo", json!({})).await;
    let video = clip(&server, video_clip).await;
    assert_eq!(video["volume"], 1.0, "{video}");
    let error = server
        .call_error("get_clip", json!({ "clip_id": sound_clip }))
        .await;
    assert!(error.contains(&sound_clip.to_string()), "{error}");

    let title = json_details(&server.call_ok("add_text", json!({ "text": "Hi" })).await)["clip_id"]
        .as_u64()
        .unwrap();
    let error = server
        .call_error(
            "set_sound_fades",
            json!({ "clip_id": title, "fade_in_seconds": 1 }),
        )
        .await;
    assert!(error.contains("no sound"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn loudness_is_measured_and_brought_to_a_target() {
    let server = TestServer::start().await;
    let video_clip = add_beeping_clip(&server, 6).await;

    let measured = json_details(&server.call_ok("measure_loudness", json!({})).await);
    let before = measured[0]["loudness_lufs"].as_f64().unwrap();
    assert_eq!(measured[0]["clip_id"], video_clip, "{measured}");
    assert!((-30.0..-3.0).contains(&before), "{measured}");

    let normalised = json_details(
        &server
            .call_ok("normalize_loudness", json!({ "target_lufs": -20 }))
            .await,
    );
    let after = normalised[0]["loudness_after_lufs"].as_f64().unwrap();
    assert!((after + 20.0).abs() < 0.11, "{normalised}");
    let measured = json_details(
        &server
            .call_ok("measure_loudness", json!({ "clip_ids": [video_clip] }))
            .await,
    );
    let measured_after = measured[0]["loudness_lufs"].as_f64().unwrap();
    assert!((measured_after + 20.0).abs() < 0.3, "{measured}");

    server.call_ok("undo", json!({})).await;
    let volume = clip(&server, video_clip).await["volume"].as_f64().unwrap();
    assert!((volume - 1.0).abs() < 1e-6, "{volume}");

    let error = server
        .call_error("normalize_loudness", json!({ "target_lufs": -50 }))
        .await;
    assert!(error.contains("from -40 to -5"), "{error}");
    let error = server
        .call_error("measure_loudness", json!({ "clip_ids": [] }))
        .await;
    assert!(error.contains("empty"), "{error}");
}

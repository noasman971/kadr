//! The clip operations through MCP (phase 8m): copy a clip, freeze one of its
//! pictures, make it show another media, mirror it, and remove a clip while
//! closing the gap, each in one undo step.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::{TestServer, json_details, write_beeping_video};

async fn clip_view(server: &TestServer, clip_id: u64) -> Value {
    json_details(
        &server
            .call_ok("get_clip", json!({ "clip_id": clip_id }))
            .await,
    )
}

/// The start and end of every clip of the first video track, in order.
async fn video_track_ranges(server: &TestServer) -> Vec<(f64, f64)> {
    let timeline = json_details(&server.call_ok("get_timeline", json!({})).await);
    let video_track = timeline["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["kind"] == "video")
        .unwrap()
        .clone();
    video_track["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|clip| {
            (
                clip["timeline_start_in_seconds"].as_f64().unwrap(),
                clip["timeline_end_in_seconds"].as_f64().unwrap(),
            )
        })
        .collect()
}

/// A project with seconds 0–2 of a 4-second video at 0 s and seconds 2–4 at
/// 2 s. Returns the media id and the two clip ids.
async fn two_clips(server: &TestServer) -> (u64, u64, u64) {
    let video = write_beeping_video(server.allowed_folder.path(), "shots.mp4", 320, 240, 4);
    server.create_project(json!({})).await;
    let media_id = server.import(&video).await;
    let mut clip_ids = Vec::new();
    for start in [0, 2] {
        let clip = json_details(
            &server
                .call_ok(
                    "add_clip",
                    json!({ "media_id": media_id, "source_start_in_seconds": start,
                            "source_end_in_seconds": start + 2,
                            "start_time_in_seconds": start }),
                )
                .await,
        );
        clip_ids.push(clip["clip_id"].as_u64().unwrap());
    }
    (media_id, clip_ids[0], clip_ids[1])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duplicate_goes_to_the_first_free_place_after_the_original() {
    let server = TestServer::start().await;
    let (_, first, second) = two_clips(&server).await;
    server
        .call_ok(
            "set_transform",
            json!({ "clip_id": first, "scale": 0.5, "flip_horizontally": true }),
        )
        .await;

    let answer = server
        .call_ok("duplicate_clip", json!({ "clip_id": first }))
        .await;
    let copy = json_details(&answer);
    // Right after the original is taken by the second clip: after it.
    assert!(answer.contains("first free place"), "{answer}");
    assert_eq!(copy["timeline_start_in_seconds"], 4.0);
    assert_eq!(copy["timeline_end_in_seconds"], 6.0);
    assert_eq!(copy["transform"]["scale"], 0.5);
    assert_eq!(copy["transform"]["flipped_horizontally"], true);
    assert_ne!(copy["clip_id"], first);
    assert_eq!(
        video_track_ranges(&server).await,
        [(0.0, 2.0), (2.0, 4.0), (4.0, 6.0)]
    );

    server.call_ok("undo", json!({})).await;
    assert_eq!(video_track_ranges(&server).await, [(0.0, 2.0), (2.0, 4.0)]);

    // The last clip's copy goes right after it.
    let answer = server
        .call_ok("duplicate_clip", json!({ "clip_id": second }))
        .await;
    assert!(answer.contains("right after the original"), "{answer}");
    assert_eq!(json_details(&answer)["timeline_start_in_seconds"], 4.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_freeze_frame_holds_a_picture_and_pushes_the_rest_of_the_track() {
    let server = TestServer::start().await;
    let (_, first, second) = two_clips(&server).await;

    let answer = server
        .call_ok(
            "freeze_frame",
            json!({ "clip_id": first, "time_in_seconds": 1.0, "duration_in_seconds": 1.5 }),
        )
        .await;
    let created = json_details(&answer);
    let still = &created[0];
    assert_eq!(still["kind"], "freeze_frame");
    assert_eq!(still["holds_source_time_in_seconds"], 1.0);
    assert_eq!(still["timeline_start_in_seconds"], 1.0);
    assert_eq!(still["timeline_end_in_seconds"], 2.5);
    assert_eq!(created[1]["timeline_start_in_seconds"], 2.5);
    assert_eq!(
        video_track_ranges(&server).await,
        [(0.0, 1.0), (1.0, 2.5), (2.5, 3.5), (3.5, 5.5)]
    );
    assert_eq!(
        clip_view(&server, second).await["timeline_start_in_seconds"],
        3.5
    );

    // A freeze frame has no speed, but takes any length.
    let still_id = still["clip_id"].as_u64().unwrap();
    let refused = server
        .call_error(
            "set_clip_speed",
            json!({ "clip_id": still_id, "speed": 2.0 }),
        )
        .await;
    assert!(refused.contains("freeze frame"), "{refused}");

    // At the clip's end, given a rounding error away, its last picture is held after it.
    let last_picture = json_details(
        &server
            .call_ok(
                "freeze_frame",
                json!({ "clip_id": second, "time_in_seconds": 5.499_999,
                        "duration_in_seconds": 1 }),
            )
            .await,
    );
    assert_eq!(last_picture.as_array().unwrap().len(), 1);
    assert_eq!(last_picture[0]["timeline_start_in_seconds"], 5.5);
    assert!(
        last_picture[0]["holds_source_time_in_seconds"]
            .as_f64()
            .unwrap()
            > 3.99
    );

    server.call_ok("undo", json!({})).await;
    server.call_ok("undo", json!({})).await;
    assert_eq!(video_track_ranges(&server).await, [(0.0, 2.0), (2.0, 4.0)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clip_shows_another_media_and_loses_what_followed_the_old_pictures() {
    let server = TestServer::start().await;
    let (_, first, _) = two_clips(&server).await;
    let short_video = write_beeping_video(server.allowed_folder.path(), "short.mp4", 320, 240, 1);
    let short_id = server.import(&short_video).await;
    server
        .call_ok(
            "set_transform",
            json!({ "clip_id": first, "crop_left": 0.1, "flip_vertically": true }),
        )
        .await;

    let answer = server
        .call_ok(
            "replace_clip_media",
            json!({ "clip_id": first, "media_id": short_id }),
        )
        .await;
    assert!(answer.contains("shorter"), "{answer}");
    let replaced = json_details(&answer);
    assert_eq!(replaced["media_id"], short_id);
    assert_eq!(replaced["timeline_end_in_seconds"], 1.0);
    assert_eq!(replaced["transform"]["crop_left"], 0.1);
    assert_eq!(replaced["transform"]["flipped_vertically"], true);

    let same = server
        .call_error(
            "replace_clip_media",
            json!({ "clip_id": first, "media_id": short_id }),
        )
        .await;
    assert!(same.contains("already"), "{same}");
    server.call_ok("undo", json!({})).await;
    assert_eq!(
        clip_view(&server, first).await["timeline_end_in_seconds"],
        2.0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_clip_with_close_gap_moves_the_later_clips_in_one_step() {
    let server = TestServer::start().await;
    let (_, first, second) = two_clips(&server).await;
    let answer = server
        .call_ok(
            "remove_clip",
            json!({ "clip_id": first, "close_gap": true }),
        )
        .await;
    assert!(
        answer.contains("1 later clip(s) moved 2 s earlier"),
        "{answer}"
    );
    assert_eq!(
        clip_view(&server, second).await["timeline_start_in_seconds"],
        0.0
    );
    server.call_ok("undo", json!({})).await;
    assert_eq!(video_track_ranges(&server).await, [(0.0, 2.0), (2.0, 4.0)]);
}

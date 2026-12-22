//! Transitions through MCP: one at a cut, the same one at every cut in one undo
//! step, removing them, and fades made of keyframes by earlier versions of
//! `add_transition` being pointed out rather than lost.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::{TestServer, json_details, write_beeping_video};

/// A project with three 2-second clips of a 4-second video touching at 2 s and
/// 4 s; the second clip ends with the file. Returns the clip ids.
async fn three_touching_clips(server: &TestServer) -> [u64; 3] {
    let video = write_beeping_video(server.allowed_folder.path(), "shots.mp4", 320, 240, 4);
    server.create_project(json!({})).await;
    let media_id = server.import(&video).await;
    let mut clip_ids = [0; 3];
    for (index, (source_start, timeline_start)) in [(0, 0), (2, 2), (0, 4)].into_iter().enumerate()
    {
        let clip = json_details(
            &server
                .call_ok(
                    "add_clip",
                    json!({ "media_id": media_id, "source_start_in_seconds": source_start,
                            "source_end_in_seconds": source_start + 2,
                            "start_time_in_seconds": timeline_start }),
                )
                .await,
        );
        clip_ids[index] = clip["clip_id"].as_u64().unwrap();
    }
    clip_ids
}

async fn clip_view(server: &TestServer, clip_id: u64) -> Value {
    json_details(
        &server
            .call_ok("get_clip", json!({ "clip_id": clip_id }))
            .await,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transition_goes_at_a_cut_then_at_every_cut_in_one_undo_step() {
    let server = TestServer::start().await;
    let [first, second, third] = three_touching_clips(&server).await;

    // The end of the first clip is the cut: the transition goes at the start
    // of the second one.
    let answer = server
        .call_ok(
            "add_transition",
            json!({ "clip_id": first, "edge": "end", "style": "slide", "direction": "up" }),
        )
        .await;
    assert!(
        answer.contains(&format!("cut between clips {first} and {second}")),
        "{answer}"
    );
    let slid = clip_view(&server, second).await;
    assert_eq!(slid["start_transition"]["style"], "slide");
    assert_eq!(slid["start_transition"]["direction"], "up");
    assert!(clip_view(&server, first).await["end_transition"].is_null());

    let answer = server
        .call_ok(
            "add_transitions_at_cuts",
            json!({ "style": "zoom", "direction": "out", "duration_in_seconds": 0.4 }),
        )
        .await;
    assert!(answer.contains("at 2 cut(s)"), "{answer}");
    // The second clip ends with its file: its last frame is held under the
    // third one's entry.
    assert!(
        answer.contains(&format!("clip {second} at 4 s (")),
        "{answer}"
    );
    for clip_id in [second, third] {
        let view = clip_view(&server, clip_id).await;
        assert_eq!(view["start_transition"]["style"], "zoom");
        assert_eq!(view["start_transition"]["duration_in_seconds"], 0.4);
    }
    // The start of the timeline is not a cut.
    assert!(clip_view(&server, first).await["start_transition"].is_null());

    // One undo step brings the slide back and nothing else.
    server.call_ok("undo", json!({})).await;
    assert_eq!(
        clip_view(&server, second).await["start_transition"]["style"],
        "slide"
    );
    assert!(clip_view(&server, third).await["start_transition"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn transitions_are_removed_and_refusals_are_explained() {
    let server = TestServer::start().await;
    let [first, second, third] = three_touching_clips(&server).await;

    let refused = server
        .call_error(
            "add_transition",
            json!({ "clip_id": second, "style": "fade", "direction": "left" }),
        )
        .await;
    assert!(
        refused.contains("the fade transition has no direction"),
        "{refused}"
    );
    let refused = server
        .call_error(
            "add_transition",
            json!({ "clip_id": second, "style": "split_doors", "direction": "left" }),
        )
        .await;
    assert!(
        refused.contains(r#"goes "horizontal", "vertical""#),
        "{refused}"
    );
    let refused = server
        .call_error(
            "add_transition",
            json!({ "clip_id": second, "style": "star_wipe" }),
        )
        .await;
    assert!(refused.contains("\"whip_pan\""), "{refused}");
    server
        .call_ok(
            "add_transition",
            json!({ "clip_id": second, "style": "whip_pan", "direction": "down" }),
        )
        .await;
    let panned = clip_view(&server, second).await;
    assert_eq!(panned["start_transition"]["style"], "whip_pan");
    assert_eq!(panned["start_transition"]["direction"], "down");
    server.call_ok("undo", json!({})).await;
    let refused = server
        .call_error(
            "add_transitions_at_cuts",
            json!({ "track_ids": [1], "clip_ids": [second] }),
        )
        .await;
    assert!(refused.contains("not both"), "{refused}");

    server
        .call_ok("add_transitions_at_cuts", json!({ "clip_ids": [third] }))
        .await;
    server
        .call_ok("add_transition", json!({ "clip_id": first }))
        .await;
    assert_eq!(
        clip_view(&server, third).await["start_transition"]["style"],
        "fade"
    );

    server
        .call_ok(
            "remove_transitions",
            json!({ "clip_id": second, "edge": "end" }),
        )
        .await;
    assert!(clip_view(&server, third).await["start_transition"].is_null());
    assert_eq!(
        clip_view(&server, first).await["start_transition"]["style"],
        "fade"
    );

    server
        .call_ok("remove_transitions", json!({ "everywhere": true }))
        .await;
    assert!(clip_view(&server, first).await["start_transition"].is_null());
    let refused = server
        .call_error("remove_transitions", json!({ "everywhere": true }))
        .await;
    assert!(refused.contains("no transition to remove"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fade_made_of_opacity_keyframes_is_kept_and_pointed_out() {
    let server = TestServer::start().await;
    let [first, ..] = three_touching_clips(&server).await;
    // What `add_transition` made before edge transitions existed.
    server
        .call_ok(
            "set_keyframes",
            json!({ "clip_id": first, "property": "opacity", "keyframes": [
                { "time_in_clip_in_seconds": 0, "value": 0 },
                { "time_in_clip_in_seconds": 0.5, "value": 1 }
            ] }),
        )
        .await;
    let refused = server
        .call_error("remove_transitions", json!({ "clip_id": first }))
        .await;
    assert!(refused.contains("opacity keyframes"), "{refused}");
    assert!(refused.contains("set_keyframes"), "{refused}");
    let view = clip_view(&server, first).await;
    assert_eq!(view["animations"][0]["property"], "opacity");
}

//! Picture features (phase 8o): Claude keys out a green screen with a colour
//! read on the clip, fills the canvas behind a landscape clip in a vertical
//! project, changes a clip's blend mode, sharpens it and darkens its corners;
//! wrong requests are refused before the project changes.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::{Path, PathBuf};

use image::{ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use support::{TestServer, images_of, json_details, text_of, write_beeping_video};

/// A green screen's colour.
const SCREEN_GREEN: [u8; 3] = [0, 177, 64];
/// The colour of the "subject" in front of it.
const SUBJECT_RED: [u8; 3] = [200, 40, 40];

/// Writes a 320 × 240 picture: green, with a red box in the middle.
fn write_green_screen_picture(folder: &Path) -> PathBuf {
    let picture = RgbImage::from_fn(320, 240, |x, y| {
        let in_subject = (110..210).contains(&x) && (70..170).contains(&y);
        Rgb(if in_subject {
            SUBJECT_RED
        } else {
            SCREEN_GREEN
        })
    });
    let path = folder.join("green screen.jpg");
    picture.save_with_format(&path, ImageFormat::Jpeg).unwrap();
    path
}

/// Adds the file as a clip at the start of the timeline; returns its clip id.
async fn add_clip_of(server: &TestServer, file_path: &Path) -> u64 {
    let media_id = server.import(file_path).await;
    json_details(
        &server
            .call_ok("add_clip", json!({ "media_id": media_id }))
            .await,
    )["clip_id"]
        .as_u64()
        .unwrap()
}

/// The timeline's picture at 0.5 s, as Claude sees it.
async fn timeline_picture(server: &TestServer) -> image::RgbImage {
    let result = server
        .call("get_frame", json!({ "time_in_seconds": 0.5 }))
        .await;
    assert_ne!(result.is_error, Some(true), "{}", text_of(&result));
    images_of(&result)[0].to_rgb8()
}

async fn clip_details(server: &TestServer, clip_id: u64) -> Value {
    json_details(
        &server
            .call_ok("get_clip", json!({ "clip_id": clip_id }))
            .await,
    )
}

fn effects_of_type<'details>(details: &'details Value, effect_type: &str) -> Vec<&'details Value> {
    details["effects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|effect| effect["type"] == effect_type)
        .collect()
}

fn is_near(pixel: [u8; 3], expected: [u8; 3], tolerance: u8) -> bool {
    pixel
        .iter()
        .zip(expected)
        .all(|(value, expected)| value.abs_diff(expected) <= tolerance)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_green_screen_is_keyed_out_with_a_colour_read_on_the_clip() {
    let server = TestServer::start().await;
    server
        .create_project(
            json!({ "width_in_pixels": 320, "height_in_pixels": 240, "frames_per_second": 30 }),
        )
        .await;
    let picture = write_green_screen_picture(server.allowed_folder.path());
    let clip = add_clip_of(&server, &picture).await;

    // Neither a colour nor a point: refused, nothing changes.
    let error = server
        .call_error("set_chroma_key", json!({ "clip_id": clip }))
        .await;
    assert!(error.contains("key_color or pick_color_at"), "{error}");
    let error = server
        .call_error(
            "set_chroma_key",
            json!({ "clip_id": clip, "key_color": "#00B140",
                    "pick_color_at": { "x_in_pixels": 20, "y_in_pixels": 20, "time_in_seconds": 0.5 } }),
        )
        .await;
    assert!(error.contains("not both"), "{error}");
    let error = server
        .call_error(
            "set_chroma_key",
            json!({ "clip_id": clip,
                    "pick_color_at": { "x_in_pixels": 400, "y_in_pixels": 20, "time_in_seconds": 0.5 } }),
        )
        .await;
    assert!(error.contains("outside"), "{error}");
    assert!(effects_of_type(&clip_details(&server, clip).await, "chroma_key").is_empty());

    // The colour is read on the screen, and the screen becomes transparent:
    // the canvas's black background shows, the subject stays.
    let keyed = server
        .call_ok(
            "set_chroma_key",
            json!({ "clip_id": clip,
                    "pick_color_at": { "x_in_pixels": 20, "y_in_pixels": 20, "time_in_seconds": 0.5 } }),
        )
        .await;
    let details = json_details(&keyed);
    let keys: Vec<_> = details
        .as_array()
        .unwrap()
        .iter()
        .filter(|effect| effect["type"] == "chroma_key")
        .collect();
    assert_eq!(keys.len(), 1, "{details}");
    let key_color = keys[0]["key_color"].as_str().unwrap();
    let key_rgb: Vec<u8> = (0..3)
        .map(|channel| {
            u8::from_str_radix(&key_color[1 + 2 * channel..3 + 2 * channel], 16).unwrap()
        })
        .collect();
    assert!(
        is_near([key_rgb[0], key_rgb[1], key_rgb[2]], SCREEN_GREEN, 8),
        "{key_color}"
    );
    let timeline = timeline_picture(&server).await;
    assert!(
        is_near(timeline.get_pixel(20, 20).0, [0, 0, 0], 12),
        "{:?}",
        timeline.get_pixel(20, 20)
    );
    assert!(
        is_near(timeline.get_pixel(160, 120).0, SUBJECT_RED, 20),
        "{:?}",
        timeline.get_pixel(160, 120)
    );

    // A second call changes the same key; undo puts the previous one back.
    let changed = json_details(
        &server
            .call_ok(
                "set_chroma_key",
                json!({ "clip_id": clip, "similarity": 0.3 }),
            )
            .await,
    );
    let keys: Vec<_> = changed
        .as_array()
        .unwrap()
        .iter()
        .filter(|effect| effect["type"] == "chroma_key")
        .collect();
    assert_eq!(keys.len(), 1, "{changed}");
    assert_eq!(keys[0]["similarity"].as_f64().unwrap() as f32, 0.3);
    assert_eq!(keys[0]["key_color"], key_color);
    server.call_ok("undo", json!({})).await;
    let details = clip_details(&server, clip).await;
    let keys = effects_of_type(&details, "chroma_key");
    assert_eq!(keys[0]["similarity"].as_f64().unwrap() as f32, 0.2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_landscape_clip_in_a_vertical_project_gets_a_background_fill() {
    let server = TestServer::start().await;
    server
        .create_project(
            json!({ "width_in_pixels": 180, "height_in_pixels": 320, "frames_per_second": 30 }),
        )
        .await;
    let video = write_beeping_video(server.allowed_folder.path(), "landscape.mp4", 320, 240, 2);
    let clip = add_clip_of(&server, &video).await;

    // Without a fill, the canvas above the clip is the black background.
    let timeline = timeline_picture(&server).await;
    assert!(is_near(timeline.get_pixel(90, 10).0, [0, 0, 0], 8));

    let filled = server
        .call_ok(
            "set_background_fill",
            json!({ "clip_id": clip, "kind": "color", "color": "#1E90FF" }),
        )
        .await;
    let details = json_details(&filled);
    assert_eq!(details["background_fill"]["kind"], "color", "{details}");
    let timeline = timeline_picture(&server).await;
    assert!(
        is_near(timeline.get_pixel(90, 10).0, [30, 144, 255], 16),
        "{:?}",
        timeline.get_pixel(90, 10)
    );

    // The blurred copy shows the clip's white bars, softened, above it.
    let blurred = json_details(
        &server
            .call_ok(
                "set_background_fill",
                json!({ "clip_id": clip, "kind": "blurred_copy", "blur_strength": 0.3 }),
            )
            .await,
    );
    assert_eq!(blurred["background_fill"]["kind"], "blurred_copy");
    assert_eq!(
        blurred["background_fill"]["blur_strength"]
            .as_f64()
            .unwrap() as f32,
        0.3
    );
    let timeline = timeline_picture(&server).await;
    let top_row: Vec<u8> = (0..180).map(|x| timeline.get_pixel(x, 10).0[1]).collect();
    let brightest = top_row.iter().copied().max().unwrap();
    assert!(brightest > 60, "{top_row:?}");

    // Removed, and refused on a title (it has no picture of its own to copy).
    let removed = json_details(
        &server
            .call_ok(
                "set_background_fill",
                json!({ "clip_id": clip, "kind": "none" }),
            )
            .await,
    );
    assert!(removed.get("background_fill").is_none(), "{removed}");
    let title = json_details(
        &server
            .call_ok(
                "add_text",
                json!({ "text": "Hello", "start_time_in_seconds": 0 }),
            )
            .await,
    )["clip_id"]
        .as_u64()
        .unwrap();
    let error = server
        .call_error(
            "set_background_fill",
            json!({ "clip_id": title, "kind": "blurred_copy" }),
        )
        .await;
    assert!(error.contains("background fill"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn blend_mode_sharpening_and_vignette_change_and_come_off() {
    let server = TestServer::start().await;
    server
        .create_project(
            json!({ "width_in_pixels": 320, "height_in_pixels": 240, "frames_per_second": 30 }),
        )
        .await;
    let video = write_beeping_video(server.allowed_folder.path(), "clip.mp4", 320, 240, 2);
    let clip = add_clip_of(&server, &video).await;

    let blended = json_details(
        &server
            .call_ok(
                "set_blend_mode",
                json!({ "clip_id": clip, "blend_mode": "screen" }),
            )
            .await,
    );
    assert_eq!(blended["blend_mode"], "screen", "{blended}");
    let normal = json_details(
        &server
            .call_ok(
                "set_blend_mode",
                json!({ "clip_id": clip, "blend_mode": "normal" }),
            )
            .await,
    );
    assert!(normal.get("blend_mode").is_none(), "{normal}");
    let error = server
        .call_error(
            "set_blend_mode",
            json!({ "clip_id": clip, "blend_mode": "burn" }),
        )
        .await;
    assert!(error.contains("burn"), "{error}");

    // Frame 15's barcode has white bars on the left: the vignette darkens the
    // top-left corner and leaves the middle as it was.
    let before = timeline_picture(&server).await;
    assert!(
        before.get_pixel(4, 4).0[1] > 200,
        "{:?}",
        before.get_pixel(4, 4)
    );
    let vignette = json_details(
        &server
            .call_ok(
                "set_vignette",
                json!({ "clip_id": clip, "amount": 1.0, "softness": 0.0 }),
            )
            .await,
    );
    let vignettes: Vec<_> = vignette
        .as_array()
        .unwrap()
        .iter()
        .filter(|effect| effect["type"] == "vignette")
        .collect();
    assert_eq!(vignettes.len(), 1, "{vignette}");
    let after = timeline_picture(&server).await;
    assert!(
        after.get_pixel(4, 4).0[1] < 80,
        "{:?}",
        after.get_pixel(4, 4)
    );
    assert!(
        is_near(after.get_pixel(48, 120).0, before.get_pixel(48, 120).0, 12),
        "{:?} {:?}",
        after.get_pixel(48, 120),
        before.get_pixel(48, 120)
    );

    let sharpened = json_details(
        &server
            .call_ok("set_sharpening", json!({ "clip_id": clip, "amount": 0.4 }))
            .await,
    );
    assert!(
        sharpened.to_string().contains("\"sharpening\""),
        "{sharpened}"
    );
    let error = server
        .call_error("set_sharpening", json!({ "clip_id": clip, "amount": 2.0 }))
        .await;
    assert!(error.contains("sharpen"), "{error}");

    // An amount of 0 removes each one.
    server
        .call_ok("set_sharpening", json!({ "clip_id": clip, "amount": 0.0 }))
        .await;
    server
        .call_ok("set_vignette", json!({ "clip_id": clip, "amount": 0.0 }))
        .await;
    let details = clip_details(&server, clip).await;
    assert!(
        effects_of_type(&details, "sharpening").is_empty(),
        "{details}"
    );
    assert!(
        effects_of_type(&details, "vignette").is_empty(),
        "{details}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_colour_settings_are_shown_and_drawn() {
    let server = TestServer::start().await;
    server
        .create_project(
            json!({ "width_in_pixels": 320, "height_in_pixels": 240, "frames_per_second": 30 }),
        )
        .await;
    let picture = write_green_screen_picture(server.allowed_folder.path());
    let clip = add_clip_of(&server, &picture).await;

    // Half a turn of hue makes the green screen magenta.
    let adjusted = json_details(
        &server
            .call_ok(
                "add_color_adjustment",
                json!({ "clip_id": clip, "hue_in_degrees": 180, "tint": 0.2,
                        "highlights": -0.3, "shadows": 0.25 }),
            )
            .await,
    );
    let adjustment = adjusted
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["type"] == "color_adjustment")
        .unwrap();
    assert_eq!(adjustment["hue_in_degrees"].as_f64().unwrap(), 180.0);
    assert_eq!(adjustment["tint"].as_f64().unwrap() as f32, 0.2);
    assert_eq!(adjustment["highlights"].as_f64().unwrap() as f32, -0.3);
    assert_eq!(adjustment["shadows"].as_f64().unwrap() as f32, 0.25);
    let timeline = timeline_picture(&server).await;
    let [red, green, blue] = timeline.get_pixel(20, 20).0;
    assert!(red > green && blue > green, "{:?}", [red, green, blue]);
}

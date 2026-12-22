//! Title styling through MCP: a whole style in `add_text`, effects changed and
//! removed with `edit_text`, named styles (built-in and saved in a temporary
//! settings file, never the user's) listed and applied, and the style subtitle
//! tracks share with titles.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;

use kadr_core::clip::TextStyle;
use kadr_core::color::Color;
use kadr_core::text_animation::{TextAnimationSet, TextLoopAnimation, TextLoopStyle};
use kadr_core::text_style::{LetterCase, TextBackground};
use kadr_core::time::TimeSpan;
use kadr_engine::title_style_presets::{TITLE_STYLE_PRESETS_FILE_NAME, save_title_style_preset};
use serde_json::{Value, json};
use support::{TestServer, images_of, json_details, text_of};

/// A dark vertical 360 × 640 project at 30 fps.
async fn vertical_project(server: &TestServer) {
    server
        .create_project(
            json!({ "width_in_pixels": 360, "height_in_pixels": 640, "frames_per_second": 30 }),
        )
        .await;
    server
        .call_ok(
            "set_project_settings",
            json!({ "background_color": "#202020" }),
        )
        .await;
}

async fn clip_view(server: &TestServer, clip_id: u64) -> Value {
    json_details(
        &server
            .call_ok("get_clip", json!({ "clip_id": clip_id }))
            .await,
    )
}

/// How many pixels of the timeline's picture at `time` are close to `color`.
async fn pixels_near(server: &TestServer, time: f64, color: [u8; 3]) -> usize {
    let result = server
        .call("get_frame", json!({ "time_in_seconds": time }))
        .await;
    assert_ne!(result.is_error, Some(true), "{}", text_of(&result));
    let picture = images_of(&result)[0].to_rgb8();
    picture
        .pixels()
        .filter(|pixel| {
            pixel
                .0
                .iter()
                .zip(color)
                .all(|(&channel, wanted)| channel.abs_diff(wanted) < 40)
        })
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_title_takes_a_whole_style_and_says_how_bold_and_italic_are_drawn() {
    let server = TestServer::start().await;
    vertical_project(&server).await;

    let added = json_details(
        &server
            .call_ok(
                "add_text",
                json!({ "text": "Summer", "font_size_in_pixels": 60,
                        "style": { "bold": true, "italic": true, "underline": true,
                                   "case": "uppercase", "letter_spacing_in_pixels": 4,
                                   "line_spacing": 1.2,
                                   "outline": { "width_in_pixels": 3 },
                                   "shadow": { "softness_in_pixels": 6 },
                                   "glow": { "color": "#00FFFF" },
                                   "background": { "color": "#FF000080", "padding_in_pixels": 12,
                                                   "corner_radius_in_pixels": 8 } } }),
            )
            .await,
    );
    let style = &added["text_style"];
    assert_eq!(style["bold"], true);
    assert_eq!(style["italic"], true);
    assert_eq!(style["underline"], true);
    assert_eq!(style["case"], "uppercase");
    assert_eq!(style["letter_spacing_in_pixels"], 4.0);
    assert_eq!(style["outline"]["width_in_pixels"], 3.0);
    assert_eq!(style["outline"]["color"], "#000000FF");
    assert_eq!(style["shadow"]["softness_in_pixels"], 6.0);
    assert_eq!(style["glow"]["color"], "#00FFFFFF");
    assert_eq!(style["background"]["corner_radius_in_pixels"], 8.0);
    // Inter's weight axis reaches bold; only its upright font is bundled.
    assert_eq!(style["bold_drawn_with"], "the font's bold face");
    assert_eq!(
        style["italic_drawn_with"],
        "slanted letters: the font has no italic face"
    );
    assert!(style.get("font_note").is_none(), "{style}");

    // The box shows (half-transparent red over the dark background).
    let clip_id = added["clip_id"].as_u64().unwrap();
    assert!(pixels_near(&server, 1.0, [143, 16, 16]).await > 500);

    // Effects change and go away one by one; the rest stays.
    let edited = json_details(
        &server
            .call_ok(
                "edit_text",
                json!({ "clip_id": clip_id,
                        "style": { "background": { "enabled": false },
                                   "shadow": { "offset_x_in_pixels": 3 },
                                   "case": "as_typed" },
                        "entry_animation": { "style": "pop" } }),
            )
            .await,
    );
    let style = &edited["text_style"];
    assert!(style.get("background").is_none(), "{style}");
    assert_eq!(style["shadow"]["offset_x_in_pixels"], 3.0);
    assert_eq!(style["shadow"]["softness_in_pixels"], 6.0);
    assert_eq!(style["case"], "as_typed");
    assert_eq!(style["glow"]["color"], "#00FFFFFF");
    // A look and an animation change together, in one undo step.
    assert_eq!(edited["entry_animation"]["style"], "pop");
    assert_eq!(pixels_near(&server, 1.0, [143, 16, 16]).await, 0);

    // A font the computer lacks is said, not silently replaced.
    let missing = clip_view(&server, clip_id).await;
    assert!(missing["text_style"].get("font_note").is_none());
    let edited = json_details(
        &server
            .call_ok(
                "edit_text",
                json!({ "clip_id": clip_id, "font_family": "No Such Font Family 1234" }),
            )
            .await,
    );
    assert!(
        edited["text_style"]["font_note"]
            .as_str()
            .unwrap()
            .contains("not installed"),
        "{edited}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_template_makes_a_finished_title_and_values_given_replace_its_own() {
    let server = TestServer::start().await;
    vertical_project(&server).await;

    let listed = server.call_ok("list_title_styles", json!({})).await;
    let details = json_details(&listed);
    let templates = details["templates"].as_array().unwrap();
    assert!(templates.len() >= 30, "{listed}");
    assert_eq!(templates[0]["name"], "bold_caption");
    assert_eq!(templates[0]["category"], "trending");
    assert_eq!(details["fonts"][0]["category"], "bold");
    assert_eq!(details["fonts"][0]["families"][0], "Inter");

    let added = json_details(
        &server
            .call_ok(
                "add_text",
                json!({ "text": "Lisbonne", "template": "night_neon", "color": "#FFFFFF" }),
            )
            .await,
    );
    let style = &added["text_style"];
    assert_eq!(style["font_family"], "Pacifico");
    assert_eq!(style["color"], "#FFFFFFFF");
    assert_eq!(style["glow"]["color"], "#FF2E88FF");
    assert_eq!(added["entry_animation"]["style"], "neon_flicker");
    assert_eq!(added["loop_animation"]["style"], "glow_pulse");
    assert_eq!(added["loop_animation"]["period_in_seconds"], 2.2);

    // Another template on the same title: its words stay, its place follows.
    let clip_id = added["clip_id"].as_u64().unwrap();
    let edited = json_details(
        &server
            .call_ok(
                "edit_text",
                json!({ "clip_id": clip_id, "template": "name_strip",
                        "entry_animation": { "style": "cursor_typing" },
                        "loop_animation": { "style": "shake" } }),
            )
            .await,
    );
    assert_eq!(edited["shows"], "Lisbonne");
    assert_eq!(edited["text_style"]["background"]["color"], "#FFFFFFFF");
    assert!(edited["text_style"].get("glow").is_none());
    assert_eq!(edited["entry_animation"]["style"], "cursor_typing");
    assert_eq!(edited["exit_animation"]["style"], "wipe");
    assert_eq!(edited["loop_animation"]["period_in_seconds"], 0.6);
    assert_eq!(added["transform"]["center_y_in_pixels"], 320.0);
    assert_eq!(edited["transform"]["center_y_in_pixels"], 525.0);

    // One setting of the loop at a time; "none" stops it.
    let faster = json_details(
        &server
            .call_ok(
                "edit_text",
                json!({ "clip_id": clip_id, "loop_animation": { "period_in_seconds": 0.4 } }),
            )
            .await,
    );
    assert_eq!(faster["loop_animation"]["style"], "shake");
    assert_eq!(faster["loop_animation"]["period_in_seconds"], 0.4);
    let still = json_details(
        &server
            .call_ok(
                "edit_text",
                json!({ "clip_id": clip_id, "loop_animation": { "style": "none" } }),
            )
            .await,
    );
    assert!(still.get("loop_animation").is_none());

    let error = server
        .call_error("add_text", json!({ "text": "Hi", "template": "sparkles" }))
        .await;
    assert!(error.contains("list_title_styles"), "{error}");
    let error = server
        .call_error(
            "edit_text",
            json!({ "clip_id": clip_id, "loop_animation": { "style": "waves" } }),
        )
        .await;
    assert!(error.contains("rainbow"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn misspelt_and_contradictory_style_settings_are_reported() {
    let server = TestServer::start().await;
    vertical_project(&server).await;

    let error = server
        .call_error(
            "add_text",
            json!({ "text": "Hi", "style": { "outline": { "widht": 3 } } }),
        )
        .await;
    assert!(error.contains("widht"), "{error}");
    let error = server
        .call_error(
            "add_text",
            json!({ "text": "Hi", "style": { "shadow": { "enabled": false, "color": "#000000" } } }),
        )
        .await;
    assert!(error.contains("style.shadow"), "{error}");
    let error = server
        .call_error(
            "add_text",
            json!({ "text": "Hi", "style": { "line_spacing": 9 } }),
        )
        .await;
    assert!(error.contains("line spacing"), "{error}");
    let error = server
        .call_error("add_text", json!({ "text": "Hi", "preset": "sparkles" }))
        .await;
    assert!(error.contains("list_title_styles"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn named_styles_are_listed_and_applied_keeping_size_and_alignment() {
    let settings = tempfile::tempdir().unwrap();
    let presets_file = settings.path().join(TITLE_STYLE_PRESETS_FILE_NAME);
    let brand = TextStyle {
        font_size_in_pixels: 50.0,
        color: Color::from_rgb(255, 200, 0),
        letter_case: LetterCase::TitleCase,
        background: Some(TextBackground {
            color: Color::from_rgb(20, 20, 120),
            padding_in_pixels: 10.0,
            corner_radius_in_pixels: 5.0,
        }),
        ..TextStyle::default()
    };
    let slow_pulse = TextAnimationSet {
        looping: Some(TextLoopAnimation {
            style: TextLoopStyle::Pulse,
            period: TimeSpan::from_whole_seconds(3),
        }),
        ..TextAnimationSet::default()
    };
    save_title_style_preset(&presets_file, "Brand", &brand, &slow_pulse).unwrap();
    let file_for_server = presets_file.clone();
    let server = TestServer::start_with(move |toolbox| {
        toolbox.set_title_style_presets_file(Some(file_for_server));
    })
    .await;
    vertical_project(&server).await;

    let listed = server.call_ok("list_title_styles", json!({})).await;
    assert!(
        listed.contains("23 built-in title styles and 1 saved"),
        "{listed}"
    );
    let styles = json_details(&listed)["styles"].as_array().unwrap().clone();
    assert_eq!(styles[4]["name"], "neon");
    assert_eq!(styles[4]["built_in"], true);
    assert!(styles[4]["description"].as_str().unwrap().contains("glow"));
    assert_eq!(styles[23]["name"], "Brand");
    assert_eq!(styles[23]["built_in"], false);
    assert_eq!(styles[23]["moves"], true);
    assert_eq!(styles[23]["style"]["case"], "title_case");

    // A built-in look at the size asked for: its lengths are scaled to it.
    let neon = json_details(
        &server
            .call_ok(
                "add_text",
                json!({ "text": "Night", "preset": "NEON", "font_size_in_pixels": 50,
                        "alignment": "left" }),
            )
            .await,
    );
    let style = &neon["text_style"];
    assert_eq!(style["bold"], true);
    assert_eq!(style["font_size_in_pixels"], 50.0);
    assert_eq!(style["alignment"], "left");
    assert_eq!(style["glow"]["radius_in_pixels"], 14.0, "28 at size 100");
    assert_eq!(style["color"], "#F2FEFFFF");

    // The saved look keeps the title's size and alignment; values given with
    // it apply after it.
    let clip_id = neon["clip_id"].as_u64().unwrap();
    let branded = json_details(
        &server
            .call_ok(
                "edit_text",
                json!({ "clip_id": clip_id, "preset": "brand", "style": { "underline": true } }),
            )
            .await,
    );
    let style = &branded["text_style"];
    assert_eq!(style["font_size_in_pixels"], 50.0);
    assert_eq!(style["alignment"], "left");
    assert_eq!(style["bold"], false);
    assert_eq!(style["underline"], true);
    assert_eq!(style["case"], "title_case");
    assert!(style.get("glow").is_none(), "{style}");
    assert_eq!(style["background"]["padding_in_pixels"], 10.0);
    // It was saved from a title that moves.
    assert_eq!(branded["loop_animation"]["style"], "pulse");
    assert_eq!(branded["loop_animation"]["period_in_seconds"], 3.0);
    assert!(pixels_near(&server, 1.0, [20, 20, 120]).await > 200);

    // Without a settings file, only Kadr's looks are offered.
    fs::remove_file(&presets_file).unwrap();
    let plain = TestServer::start().await;
    let listed = plain.call_ok("list_title_styles", json!({})).await;
    assert!(
        listed.contains("23 built-in title styles and 0 saved"),
        "{listed}"
    );
    assert!(listed.contains("no settings file"), "{listed}");
}

const ONE_CUE_SRT: &str = "1\n00:00:00,000 --> 00:00:02,000\nhello there\n";

#[tokio::test(flavor = "multi_thread")]
async fn subtitle_tracks_share_italics_case_spacing_shadow_and_glow() {
    let server = TestServer::start().await;
    vertical_project(&server).await;
    let srt_path = server.allowed_folder.path().join("one.srt");
    fs::write(&srt_path, ONE_CUE_SRT).unwrap();
    server
        .call_ok(
            "import_subtitles",
            json!({ "file_path": srt_path.display().to_string() }),
        )
        .await;

    let styled = json_details(
        &server
            .call_ok(
                "set_subtitle_style",
                json!({ "style": { "italic": true, "case": "uppercase",
                                   "letter_spacing_in_pixels": 2,
                                   "shadow": { "offset_y_in_pixels": 4 },
                                   "glow": { "color": "#FF00FF", "strength": 0.9 } } }),
            )
            .await,
    );
    assert_eq!(styled["italic"], true);
    assert_eq!(styled["case"], "uppercase");
    assert_eq!(styled["letter_spacing_in_pixels"], 2.0);
    assert_eq!(styled["shadow"]["offset_y_in_pixels"], 4.0);
    assert_eq!(styled["glow"]["strength"], 0.9);
    assert!(pixels_near(&server, 1.0, [255, 0, 255]).await > 20);

    let plain = json_details(
        &server
            .call_ok(
                "set_subtitle_style",
                json!({ "style": { "glow": { "enabled": false } } }),
            )
            .await,
    );
    assert!(plain.get("glow").is_none(), "{plain}");
    assert_eq!(plain["shadow"]["offset_y_in_pixels"], 4.0);
}

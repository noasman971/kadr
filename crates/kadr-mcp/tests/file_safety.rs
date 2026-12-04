//! File safety: only the allowed folders, no file replaced without
//! `"overwrite": true`, no file ever deleted, and no silent overwrite of a
//! project changed by another program.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;

use serde_json::json;
use support::{TestServer, json_details, write_beeping_video};

#[tokio::test(flavor = "multi_thread")]
async fn files_outside_the_allowed_folders_are_refused() {
    let server = TestServer::start().await;
    let secret_video = write_beeping_video(server.outside_folder.path(), "secret.mp4", 320, 240, 1);
    let secret_lut = server.outside_folder.path().join("secret.cube");
    fs::write(
        &secret_lut,
        "LUT_3D_SIZE 2
",
    )
    .unwrap();
    server.create_project(json!({})).await;

    for (tool, arguments) in [
        (
            "probe_media",
            json!({ "file_path": secret_video.display().to_string() }),
        ),
        (
            "import_media",
            json!({ "file_paths": [secret_video.display().to_string()] }),
        ),
        (
            "find_media_files",
            json!({ "folder": server.outside_folder.path().display().to_string() }),
        ),
        (
            "open_project",
            json!({ "file_path": server.outside_folder.path().join("x.kadr").display().to_string() }),
        ),
        (
            "add_color_lut",
            json!({ "clip_id": 1, "lut_file_path": secret_lut.display().to_string() }),
        ),
        (
            "create_project",
            json!({ "file_path": server.outside_folder.path().join("x.kadr").display().to_string() }),
        ),
    ] {
        let error = server.call_error(tool, arguments).await;
        assert!(
            error.contains("outside the folders") || error.contains("cannot be opened"),
            "{tool}: {error}"
        );
    }
    let escape = server.allowed_folder.path().join("..").join("escape.kadr");
    let error = server
        .call_error(
            "save_project",
            json!({ "file_path": escape.display().to_string() }),
        )
        .await;
    assert!(error.contains("outside the folders"), "{error}");

    let relative = server
        .call_error("probe_media", json!({ "file_path": "secret.mp4" }))
        .await;
    assert!(relative.contains("not a full path"), "{relative}");
    assert!(secret_video.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_files_are_never_replaced_without_overwrite() {
    let server = TestServer::start().await;
    let precious = server.allowed_folder.path().join("edit.kadr");
    fs::write(&precious, "precious work").unwrap();

    let error = server
        .call_error(
            "create_project",
            json!({ "file_path": precious.display().to_string() }),
        )
        .await;
    assert!(error.contains("\"overwrite\": true"), "{error}");
    assert_eq!(fs::read_to_string(&precious).unwrap(), "precious work");

    let other = server.allowed_folder.path().join("other.kadr");
    server
        .call_ok(
            "create_project",
            json!({ "file_path": other.display().to_string() }),
        )
        .await;
    let error = server
        .call_error(
            "save_project",
            json!({ "file_path": precious.display().to_string() }),
        )
        .await;
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(fs::read_to_string(&precious).unwrap(), "precious work");

    // With the user's agreement, it is replaced.
    server
        .call_ok(
            "create_project",
            json!({ "file_path": precious.display().to_string(), "overwrite": true }),
        )
        .await;
    assert!(
        fs::read_to_string(&precious)
            .unwrap()
            .contains("format_version")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_media_from_the_timeline_never_deletes_files() {
    let server = TestServer::start().await;
    let video = write_beeping_video(server.allowed_folder.path(), "keep.mp4", 320, 240, 1);
    server.create_project(json!({})).await;
    let media_id = server.import(&video).await;
    let added = json_details(
        &server
            .call_ok("add_clip", json!({ "media_id": media_id }))
            .await,
    );
    server
        .call_ok("remove_clip", json!({ "clip_id": added["clip_id"] }))
        .await;
    server
        .call_ok("remove_track", json!({ "track_id": added["track_id"] }))
        .await;
    assert!(video.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_changed_by_another_program_is_not_overwritten() {
    let server = TestServer::start().await;
    let project_file = server.create_project(json!({})).await;
    let other_program_version = fs::read_to_string(&project_file)
        .unwrap()
        .replace("1920", "1280");
    fs::write(&project_file, &other_program_version).unwrap();

    let error = server
        .call_error("add_text", json!({ "text": "Lost?" }))
        .await;
    assert!(error.contains("changed by another program"), "{error}");
    assert_eq!(
        fs::read_to_string(&project_file).unwrap(),
        other_program_version
    );

    // Reopening loads the other program's version, and editing goes on.
    let reopened = json_details(
        &server
            .call_ok(
                "open_project",
                json!({ "file_path": project_file.display().to_string() }),
            )
            .await,
    );
    assert_eq!(reopened["settings"]["width_in_pixels"], 1280);
    server.call_ok("add_text", json!({ "text": "Safe" })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_changed_by_another_program_is_neither_saved_over_nor_read_stale() {
    let server = TestServer::start().await;
    let project_file = server.create_project(json!({})).await;
    // The app opened the file, the user edited it there (the app saves after
    // every edit), then closed the app: Kadr's copy is out of date.
    let app_version = fs::read_to_string(&project_file)
        .unwrap()
        .replace("1920", "1280");
    fs::write(&project_file, &app_version).unwrap();

    let copy = server.allowed_folder.path().join("copy.kadr");
    let video = server.allowed_folder.path().join("stale.mp4");
    for (tool, arguments) in [
        ("save_project", json!({})),
        (
            "save_project",
            json!({ "file_path": copy.display().to_string() }),
        ),
        ("get_project_info", json!({})),
        ("get_timeline", json!({})),
        (
            "export",
            json!({ "output_path": video.display().to_string() }),
        ),
    ] {
        let error = server.call_error(tool, arguments).await;
        assert!(
            error.contains("changed by another program"),
            "{tool}: {error}"
        );
        assert!(error.contains("open_project"), "{tool}: {error}");
    }
    assert_eq!(fs::read_to_string(&project_file).unwrap(), app_version);
    assert!(!copy.exists());
    assert!(!video.exists());

    // Tools that do not use the project still work.
    server.call_ok("find_media_files", json!({})).await;
}

/// Writes "turn a quarter turn clockwise to show" in the video track of an MP4
/// file, as a phone held vertically does.
fn write_phone_rotation(path: &std::path::Path) {
    let mut bytes = fs::read(path).unwrap();
    let one = 1_i32 << 16;
    let matrix: Vec<u8> = [0, one, 0, -one, 0, 0, 0, 0, 1 << 30]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let headers: Vec<usize> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, name)| *name == b"tkhd")
        .map(|(position, _)| position + 4)
        .collect();
    for header in headers {
        // The matrix of a version 0 header, then the width (0 for sound).
        let (start, end) = (header + 40, header + 76);
        if bytes[header] == 0 && bytes[end..end + 4] != [0; 4] {
            bytes[start..end].copy_from_slice(&matrix);
        }
    }
    fs::write(path, bytes).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_an_old_project_only_reads_media_inside_the_allowed_folders() {
    let server = TestServer::start().await;
    // A project saved before rotations were applied: 320 x 240, lying on its side.
    let video = write_beeping_video(server.allowed_folder.path(), "phone.mp4", 320, 240, 1);
    let project_path = server.create_project(json!({})).await;
    server.import(&video).await;
    write_phone_rotation(&video);
    let saved_project = fs::read_to_string(&project_path).unwrap();
    let secret_video = server.outside_folder.path().join("phone.mp4");
    fs::copy(&video, &secret_video).unwrap();
    let as_json = |path: &std::path::Path| json!(path.display().to_string()).to_string();
    // The path as the project stores it: canonical, which may differ from the one
    // given (`/private/var` on macOS, long names for short ones on Windows).
    let stored: serde_json::Value = serde_json::from_str(&saved_project).unwrap();
    let stored_path = stored["project"]["media_assets"][0]["file_path"]
        .as_str()
        .unwrap()
        .to_string();
    let stored_path_json = json!(stored_path).to_string();
    assert!(saved_project.contains(&stored_path_json));

    for (file_name, media_path, expected_size) in [
        ("inside.kadr", &video, (240, 320)),
        ("outside.kadr", &secret_video, (320, 240)),
    ] {
        let project = server.allowed_path(file_name);
        fs::write(
            &project,
            saved_project.replace(&stored_path_json, &as_json(media_path)),
        )
        .unwrap();
        server
            .call_ok("open_project", json!({ "file_path": project }))
            .await;
        let media = json_details(&server.call_ok("list_media", json!({})).await);
        let described = &media[0];
        assert_eq!(
            (
                described["width_in_pixels"].as_u64().unwrap(),
                described["height_in_pixels"].as_u64().unwrap()
            ),
            expected_size,
            "{file_name}: {media}"
        );
    }
}

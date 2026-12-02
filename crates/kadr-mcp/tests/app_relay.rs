//! Calls going to the open app, then to the project file when the app closes
//! (decision record 0030). The app is played by a fake listening on a pipe of
//! its own, so a real Kadr open on this computer is never reached.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kadr_app_link::server::serve_at;
use kadr_app_link::{LinkAddress, LinkRequest, LinkResponse};
use kadr_engine::FfmpegBackend;
use kadr_mcp::KadrMcpServer;
use kadr_tools::{AllowedFolders, KadrToolbox, ToolOutput};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};
use support::text_of;

/// A pipe (or socket) of the test's own.
fn unique_address(test_name: &str) -> LinkAddress {
    let unique = format!("kadr-app-test-relay-{test_name}-{}", std::process::id());
    if cfg!(windows) {
        LinkAddress::NamedPipe(format!(r"\\.\pipe\{unique}"))
    } else {
        LinkAddress::UnixSocket(std::env::temp_dir().join(format!("{unique}.sock")))
    }
}

fn toolbox_allowed_in(folder: &Path) -> KadrToolbox {
    KadrToolbox::new(
        AllowedFolders::new([folder.to_path_buf()]),
        Arc::new(FfmpegBackend::new().unwrap()),
    )
}

/// A fake app at `address`: it answers every call itself and reports
/// `project_file` as the project it has open. Aborting the task closes it.
async fn open_fake_app(
    address: &LinkAddress,
    project_file: Option<PathBuf>,
) -> tokio::task::JoinHandle<std::io::Result<()>> {
    let app = tokio::spawn(serve_at(
        address.clone(),
        Arc::new(move |request: LinkRequest| {
            let answer = ToolOutput::text(format!(
                "the app ran {} with {} allowed folder(s)",
                request.tool_name,
                request.allowed_folders.len()
            ));
            LinkResponse::from_tool_output(&answer, project_file.clone())
        }),
    ));
    tokio::time::sleep(Duration::from_millis(200)).await;
    app
}

/// Closes the fake app, and waits for its pipe to go.
async fn close_fake_app(app: tokio::task::JoinHandle<std::io::Result<()>>) {
    app.abort();
    tokio::time::sleep(Duration::from_millis(300)).await;
}

/// A server passing calls to the app at `address`, and a client talking to it
/// as Claude Desktop would.
async fn connect_to_server(
    toolbox: KadrToolbox,
    address: LinkAddress,
) -> RunningService<RoleClient, ()> {
    let (client_end, server_end) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        let running = KadrMcpServer::with_app_link(toolbox, address)
            .serve(server_end)
            .await
            .unwrap();
        let _ = running.waiting().await;
    });
    ().serve(client_end).await.unwrap()
}

/// Calls `tool_name` with `arguments` (an object); returns the text and
/// whether the call failed.
async fn call(
    client: &RunningService<RoleClient, ()>,
    tool_name: &str,
    arguments: Value,
) -> (String, bool) {
    let Value::Object(arguments) = arguments else {
        panic!("arguments must be a JSON object");
    };
    let result = client
        .call_tool(CallToolRequestParams::new(tool_name.to_string()).with_arguments(arguments))
        .await
        .unwrap();
    (text_of(&result), result.is_error == Some(true))
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_go_to_the_open_app_then_to_the_file_when_it_closes() {
    let allowed_folder = tempfile::tempdir().unwrap();
    let project_file = allowed_folder.path().join("edit.kadr");

    // A project file the "app" has open.
    let created = toolbox_allowed_in(allowed_folder.path())
        .call_tool("create_project", json!({ "file_path": project_file }));
    assert!(!created.is_error, "{}", created.all_text());

    let address = unique_address("reopen");
    let app = open_fake_app(&address, Some(project_file.clone())).await;
    let client = connect_to_server(toolbox_allowed_in(allowed_folder.path()), address).await;

    // The app is open: the call runs there, and the first answer says so.
    let (first, _) = call(&client, "get_timeline", json!({})).await;
    assert!(first.contains("the Kadr app is open"), "{first}");
    assert!(
        first.contains("the app ran get_timeline with 1 allowed folder"),
        "{first}"
    );
    let (second, _) = call(&client, "get_timeline", json!({})).await;
    assert!(!second.contains("Note:"), "{second}");

    // The app closes: calls run on the file, and its project is reopened there.
    close_fake_app(app).await;
    let (after, _) = call(&client, "get_project_info", json!({})).await;
    assert!(after.contains("the Kadr app was closed"), "{after}");
    assert!(after.contains("was reopened from its file"), "{after}");
    assert!(after.contains("edit.kadr"), "{after}");
}

/// Claude opens a project with the app closed, then works in the app on
/// `app_project`, then the app closes: the project opened before the app must
/// not take the next call.
async fn check_the_project_opened_before_the_app_is_left_alone(
    test_name: &str,
    app_project: Option<PathBuf>,
    expected_note: &str,
) {
    let allowed_folder = tempfile::tempdir().unwrap();
    let address = unique_address(test_name);
    let client =
        connect_to_server(toolbox_allowed_in(allowed_folder.path()), address.clone()).await;

    // The app is closed: the project opens here, in file mode.
    let trip = allowed_folder.path().join("trip.kadr");
    let (created, failed) = call(&client, "create_project", json!({ "file_path": trip })).await;
    assert!(!failed && !created.contains("Note:"), "{created}");
    let trip_content = fs::read_to_string(&trip).unwrap();

    let app = open_fake_app(&address, app_project).await;
    let (in_app, _) = call(&client, "add_text", json!({ "text": "In the app" })).await;
    assert!(in_app.contains("the Kadr app is open"), "{in_app}");
    close_fake_app(app).await;

    let (after, failed) = call(&client, "add_text", json!({ "text": "Where?" })).await;
    assert!(failed, "{after}");
    assert!(after.contains("the Kadr app was closed"), "{after}");
    assert!(after.contains(expected_note), "{after}");
    assert!(after.contains("no project is open"), "{after}");
    assert_eq!(fs::read_to_string(&trip).unwrap(), trip_content);

    // Claude opens the project it means, and goes on.
    call(&client, "open_project", json!({ "file_path": trip })).await;
    let (added, failed) = call(&client, "add_text", json!({ "text": "Here" })).await;
    assert!(!failed, "{added}");
}

#[tokio::test(flavor = "multi_thread")]
async fn when_the_apps_project_cannot_be_reopened_no_older_project_takes_the_calls() {
    // The app's new projects go to a folder Claude may not use.
    let elsewhere = tempfile::tempdir().unwrap();
    let app_project = elsewhere.path().join("Untitled.kadr");
    fs::write(&app_project, "{}").unwrap();
    check_the_project_opened_before_the_app_is_left_alone(
        "unreopenable",
        Some(app_project),
        "could not be reopened",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn when_the_app_had_no_project_no_older_project_takes_the_calls() {
    check_the_project_opened_before_the_app_is_left_alone(
        "no-project",
        None,
        "No project was open in it",
    )
    .await;
}

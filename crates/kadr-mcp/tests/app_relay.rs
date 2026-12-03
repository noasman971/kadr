//! Calls going to the open app, then to the project file when the app closes
//! (decision record 0030), and never to a program that cannot prove it is the
//! app (decision record 0071). The app is played by a fake listening on a pipe
//! of its own, with a key file of its own, so a real Kadr open on this
//! computer is never reached.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kadr_app_link::server::serve_at;
use kadr_app_link::{LinkAddress, LinkEndpoint, LinkKey, LinkRequest, LinkResponse};
use kadr_engine::FfmpegBackend;
use kadr_mcp::KadrMcpServer;
use kadr_tools::{AllowedFolders, KadrToolbox, ToolOutput};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};
use support::text_of;

/// A pipe (or socket) of the test's own, with a key file in `key_folder`.
fn unique_endpoint(test_name: &str, key_folder: &Path) -> LinkEndpoint {
    let unique = format!("kadr-app-test-relay-{test_name}-{}", std::process::id());
    let address = if cfg!(windows) {
        LinkAddress::NamedPipe(format!(r"\\.\pipe\{unique}"))
    } else {
        LinkAddress::UnixSocket(std::env::temp_dir().join(format!("{unique}.sock")))
    };
    LinkEndpoint {
        address,
        key_file: key_folder.join("claude-link.key"),
    }
}

fn toolbox_allowed_in(folder: &Path) -> KadrToolbox {
    KadrToolbox::new(
        AllowedFolders::new([folder.to_path_buf()]),
        Arc::new(FfmpegBackend::new().unwrap()),
    )
}

/// A fake app at `endpoint`: it answers every call itself and reports
/// `project_file` as the project it has open. Aborting the task closes it.
async fn open_fake_app(
    endpoint: &LinkEndpoint,
    project_file: Option<PathBuf>,
) -> tokio::task::JoinHandle<std::io::Result<()>> {
    open_counting_fake_app(endpoint, project_file, Arc::default()).await
}

/// Same as [`open_fake_app`], counting the calls it takes in `calls`.
async fn open_counting_fake_app(
    endpoint: &LinkEndpoint,
    project_file: Option<PathBuf>,
    calls: Arc<AtomicUsize>,
) -> tokio::task::JoinHandle<std::io::Result<()>> {
    let app = tokio::spawn(serve_at(
        endpoint.clone(),
        Arc::new(move |request: LinkRequest| {
            calls.fetch_add(1, Ordering::SeqCst);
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

/// A server passing calls to the app at `endpoint`, and a client talking to it
/// as Claude Desktop would.
async fn connect_to_server(
    toolbox: KadrToolbox,
    endpoint: LinkEndpoint,
) -> RunningService<RoleClient, ()> {
    let (client_end, server_end) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        let running = KadrMcpServer::with_app_link(toolbox, endpoint)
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

    let key_folder = tempfile::tempdir().unwrap();
    let endpoint = unique_endpoint("reopen", key_folder.path());
    let app = open_fake_app(&endpoint, Some(project_file.clone())).await;
    let client = connect_to_server(toolbox_allowed_in(allowed_folder.path()), endpoint).await;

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
    let key_folder = tempfile::tempdir().unwrap();
    let endpoint = unique_endpoint(test_name, key_folder.path());
    let client =
        connect_to_server(toolbox_allowed_in(allowed_folder.path()), endpoint.clone()).await;

    // The app is closed: the project opens here, in file mode.
    let trip = allowed_folder.path().join("trip.kadr");
    let (created, failed) = call(&client, "create_project", json!({ "file_path": trip })).await;
    assert!(!failed && !created.contains("Note:"), "{created}");
    let trip_content = fs::read_to_string(&trip).unwrap();

    let app = open_fake_app(&endpoint, app_project).await;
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

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_cannot_prove_it_is_the_app_gets_no_call() {
    let allowed_folder = tempfile::tempdir().unwrap();
    // Another program took the app's pipe: it has a key, but not the user's.
    let its_key_folder = tempfile::tempdir().unwrap();
    let squatter = unique_endpoint("squatter", its_key_folder.path());
    let calls = Arc::new(AtomicUsize::new(0));
    let _squatter = open_counting_fake_app(&squatter, None, Arc::clone(&calls)).await;
    let users_key_folder = tempfile::tempdir().unwrap();
    let users_endpoint = LinkEndpoint {
        address: squatter.address.clone(),
        key_file: users_key_folder.path().join("claude-link.key"),
    };
    LinkKey::read_or_create(&users_endpoint.key_file).unwrap();
    let client = connect_to_server(toolbox_allowed_in(allowed_folder.path()), users_endpoint).await;

    // The call runs here, on the project file, and Claude is told why.
    let trip = allowed_folder.path().join("trip.kadr");
    let (created, failed) = call(&client, "create_project", json!({ "file_path": trip })).await;
    assert!(!failed, "{created}");
    assert!(
        created.contains("did not prove it is the Kadr app"),
        "{created}"
    );
    assert!(created.contains("nothing was sent to it"), "{created}");
    assert!(!created.contains("the app ran"), "{created}");
    assert!(trip.exists());
    let (added, failed) = call(&client, "add_text", json!({ "text": "Private" })).await;
    assert!(!failed, "{added}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a call reached the program"
    );
}

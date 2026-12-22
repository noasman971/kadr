//! A request through a real pipe (Windows) or socket (elsewhere): the server
//! proves itself and answers with its handler, a missing app is told apart from
//! a broken one, and a program that does not know the link's key gets no call
//! (decision record 0071). Every test has its own pipe and its own key file.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kadr_app_link::server::serve_at;
use kadr_app_link::{
    LinkAddress, LinkEndpoint, LinkError, LinkKey, LinkRequest, LinkResponse, PROTOCOL_VERSION,
    client::send_to_app_at, client::something_listens_at, tool_output_from,
};
use kadr_tools::ToolOutput;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// How long a test waits for the app it opened before failing.
const APP_START_TIMEOUT: Duration = Duration::from_secs(30);

fn unique_address(name: &str) -> LinkAddress {
    let unique = format!("kadr-app-test-{name}-{}", std::process::id());
    if cfg!(windows) {
        LinkAddress::NamedPipe(format!(r"\\.\pipe\{unique}"))
    } else {
        LinkAddress::UnixSocket(std::env::temp_dir().join(format!("{unique}.sock")))
    }
}

/// A pipe of the test's own, with a key file in `key_folder`.
fn unique_endpoint(name: &str, key_folder: &Path) -> LinkEndpoint {
    LinkEndpoint {
        address: unique_address(name),
        key_file: key_folder.join("claude-link.key"),
    }
}

fn request(tool_name: &str, protocol_version: u32) -> LinkRequest {
    LinkRequest {
        protocol_version,
        client: "round-trip test".to_string(),
        tool_name: tool_name.to_string(),
        arguments: serde_json::json!({ "clip_id": 4 }),
        allowed_folders: vec![PathBuf::from("C:/Videos")],
        expected_project_file: None,
    }
}

/// Waits until the app started at `address` listens there: making its key file
/// and its pipe can take longer than any fixed pause on a busy computer.
async fn wait_until_the_app_listens(address: &LinkAddress) {
    let started = Instant::now();
    loop {
        let asked = address.clone();
        let listens = tokio::task::spawn_blocking(move || something_listens_at(&asked))
            .await
            .unwrap();
        if listens {
            return;
        }
        assert!(
            started.elapsed() < APP_START_TIMEOUT,
            "the app did not start listening"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// An app at `endpoint` that answers every call, counting them in `calls`.
async fn open_app(endpoint: &LinkEndpoint, calls: Arc<AtomicUsize>) {
    tokio::spawn(serve_at(
        endpoint.clone(),
        Arc::new(move |request: LinkRequest| {
            calls.fetch_add(1, Ordering::SeqCst);
            let output = ToolOutput::text(format!(
                "ran {} with {}",
                request.tool_name, request.arguments
            ))
            .with_jpeg_image(vec![0xFF, 0xD8, 9]);
            LinkResponse::from_tool_output(&output, Some(PathBuf::from("C:/Videos/edit.kadr")))
        }),
    ));
    wait_until_the_app_listens(&endpoint.address).await;
}

async fn send_from_a_blocking_thread(
    endpoint: &LinkEndpoint,
    request: LinkRequest,
) -> Result<Option<LinkResponse>, LinkError> {
    let endpoint = endpoint.clone();
    tokio::task::spawn_blocking(move || send_to_app_at(&endpoint, &request))
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_call_goes_to_the_app_and_back() {
    let key_folder = tempfile::tempdir().unwrap();
    let endpoint = unique_endpoint("call", key_folder.path());
    let calls = Arc::new(AtomicUsize::new(0));
    open_app(&endpoint, Arc::clone(&calls)).await;
    // The app made its key when it started.
    LinkKey::read_from(&endpoint.key_file).unwrap();
    // Asking whether it is there sends it nothing, and does not stop it.
    let address = endpoint.address.clone();
    assert!(
        tokio::task::spawn_blocking(move || something_listens_at(&address))
            .await
            .unwrap()
    );

    // Several calls in a row, each on its own connection.
    for _ in 0..3 {
        let answer =
            send_from_a_blocking_thread(&endpoint, request("split_clip", PROTOCOL_VERSION))
                .await
                .unwrap()
                .expect("an app is listening");
        let LinkResponse::ToolOutput {
            content,
            is_error,
            project_file,
        } = answer
        else {
            panic!("expected a tool output: {answer:?}");
        };
        let output = tool_output_from(&content, is_error);
        assert_eq!(output.all_text(), "ran split_clip with {\"clip_id\":4}");
        assert_eq!(output.content.len(), 2);
        assert_eq!(project_file, Some(PathBuf::from("C:/Videos/edit.kadr")));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    // A request of another protocol version, after the proof, is refused.
    let refused = send_from_a_blocking_thread(&endpoint, request("undo", PROTOCOL_VERSION + 1))
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(refused, LinkResponse::Refused { .. }),
        "{refused:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_does_not_know_the_key_gets_no_call() {
    // Another program took the app's address: it has a key, not the user's.
    let its_folder = tempfile::tempdir().unwrap();
    let users_folder = tempfile::tempdir().unwrap();
    let squatter = unique_endpoint("squatter", its_folder.path());
    let calls = Arc::new(AtomicUsize::new(0));
    open_app(&squatter, Arc::clone(&calls)).await;
    let users_endpoint = LinkEndpoint {
        address: squatter.address.clone(),
        key_file: users_folder.path().join("claude-link.key"),
    };
    LinkKey::read_or_create(&users_endpoint.key_file).unwrap();

    let error = send_from_a_blocking_thread(&users_endpoint, request("add_text", PROTOCOL_VERSION))
        .await
        .unwrap_err();
    assert!(
        matches!(error, LinkError::NotProven("its proof was wrong")),
        "{error}"
    );
    assert!(error.nothing_was_sent());
    assert_eq!(calls.load(Ordering::SeqCst), 0, "the call reached it");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_kadr_mcp_is_told_to_update() {
    let key_folder = tempfile::tempdir().unwrap();
    let endpoint = unique_endpoint("older-client", key_folder.path());
    let calls = Arc::new(AtomicUsize::new(0));
    open_app(&endpoint, Arc::clone(&calls)).await;

    // Protocol 1 sent the request at once, without a challenge.
    let mut first_line = serde_json::to_string(&request("undo", 1)).unwrap();
    first_line.push('\n');
    let answer = exchange_raw_line(&endpoint.address, &first_line).await;
    let LinkResponse::Refused { reason, .. } = serde_json::from_str(&answer).unwrap() else {
        panic!("expected a refusal: {answer}");
    };
    assert!(reason.contains("update both"), "{reason}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn no_app_listening_is_not_an_error() {
    let key_folder = tempfile::tempdir().unwrap();
    let endpoint = unique_endpoint("nobody", key_folder.path());
    LinkKey::read_or_create(&endpoint.key_file).unwrap();
    let answer = send_to_app_at(&endpoint, &request("undo", PROTOCOL_VERSION));
    assert!(answer.unwrap().is_none());
    assert!(!something_listens_at(&endpoint.address));
}

/// Sends `line` on a plain connection to `address` and returns the answer line.
async fn exchange_raw_line(address: &LinkAddress, line: &str) -> String {
    #[cfg(windows)]
    let stream = {
        let LinkAddress::NamedPipe(name) = address else {
            panic!("a pipe on Windows");
        };
        tokio::net::windows::named_pipe::ClientOptions::new()
            .open(name)
            .unwrap()
    };
    #[cfg(unix)]
    let stream = {
        let LinkAddress::UnixSocket(path) = address else {
            panic!("a socket on Unix");
        };
        tokio::net::UnixStream::connect(path).await.unwrap()
    };
    let (reading, mut writing) = tokio::io::split(stream);
    writing.write_all(line.as_bytes()).await.unwrap();
    writing.flush().await.unwrap();
    let mut answer = String::new();
    BufReader::new(reading)
        .read_line(&mut answer)
        .await
        .unwrap();
    answer
}

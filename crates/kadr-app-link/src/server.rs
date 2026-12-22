//! The app's side: listens on the pipe, proves itself to each client with the
//! link's key (decision record 0071), and answers each request with a handler
//! run on a blocking thread (tools decode video and render).
//!
//! Any program of the computer may open the pipe (other accounts read only).
//! None of them can stop the app listening: a client that leaves before it is
//! let in only costs that one connection, and a client that sends nothing is
//! let go after [`CLIENT_TIME_LIMIT`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::endpoint::{LinkAddress, LinkEndpoint, link_endpoint};
use crate::key::{LinkKey, SECRET_LENGTH};
use crate::protocol::{LinkChallenge, LinkProof, LinkRequest, LinkResponse, PROTOCOL_VERSION};

/// What answers a request.
pub type LinkHandler = Arc<dyn Fn(LinkRequest) -> LinkResponse + Send + Sync>;

/// The longest connection accepted, in bytes: a challenge and a tool call's
/// arguments are small.
const MAXIMUM_REQUEST_LENGTH: u64 = 1024 * 1024;

/// How long a client has to send its challenge, and then its request:
/// `kadr-mcp` sends each at once. A client that sends nothing is let go, so
/// that it does not keep a connection open for ever.
pub const CLIENT_TIME_LIMIT: Duration = Duration::from_secs(5);

/// The pause after a connection that failed before it was let in, so that a
/// failure that repeats does not keep a processor busy.
const PAUSE_AFTER_A_FAILED_CONNECTION: Duration = Duration::from_millis(10);

/// Serves the current user's address until an error stops it (for example,
/// another app already listening there). Runs on a tokio runtime.
///
/// # Errors
///
/// When the pipe or the link's key file cannot be created.
pub async fn serve(handler: LinkHandler) -> io::Result<()> {
    serve_at(link_endpoint()?, handler).await
}

/// Same as [`serve`], at `endpoint`. The key file is created first when there
/// is none, and read again for every connection, so that the app always proves
/// itself with the key `kadr-mcp` reads.
///
/// # Errors
///
/// When the pipe or the link's key file cannot be created.
pub async fn serve_at(endpoint: LinkEndpoint, handler: LinkHandler) -> io::Result<()> {
    serve_with_client_time_limit(endpoint, handler, CLIENT_TIME_LIMIT).await
}

/// Same as [`serve_at`], letting each client go after `client_time_limit`
/// without a line.
async fn serve_with_client_time_limit(
    endpoint: LinkEndpoint,
    handler: LinkHandler,
    client_time_limit: Duration,
) -> io::Result<()> {
    LinkKey::read_or_create(&endpoint.key_file)?;
    let connections = Connections {
        key_file: Arc::new(endpoint.key_file),
        handler,
        client_time_limit,
    };
    match endpoint.address {
        LinkAddress::NamedPipe(name) => serve_named_pipe(&name, connections).await,
        LinkAddress::UnixSocket(path) => serve_unix_socket(&path, connections).await,
    }
}

/// What every connection is answered with.
#[derive(Clone)]
struct Connections {
    key_file: Arc<PathBuf>,
    handler: LinkHandler,
    client_time_limit: Duration,
}

impl Connections {
    /// Answers `stream` on a task of its own.
    fn answer<Stream>(&self, stream: Stream)
    where
        Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        tokio::spawn(answer_one_connection(stream, self.clone()));
    }
}

/// Serves the pipe `name`. The next instance is always created before the
/// previous one is handed over or dropped, so the name is never free for
/// another program to take while the app runs.
#[cfg(windows)]
async fn serve_named_pipe(name: &str, connections: Connections) -> io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let mut listening = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(name)?;
    loop {
        let connected = listening.connect().await;
        let next = ServerOptions::new()
            .reject_remote_clients(true)
            .create(name)?;
        let instance = std::mem::replace(&mut listening, next);
        match connected {
            Ok(()) => connections.answer(instance),
            // That client only: one that left before it was let in
            // (`ERROR_NO_DATA`), for example. The next instance listens.
            Err(_) => {
                drop(instance);
                tokio::time::sleep(PAUSE_AFTER_A_FAILED_CONNECTION).await;
            }
        }
    }
}

#[cfg(not(windows))]
async fn serve_named_pipe(_name: &str, _connections: Connections) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "named pipes only exist on Windows",
    ))
}

#[cfg(unix)]
async fn serve_unix_socket(path: &Path, connections: Connections) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    // A socket file left by an app that crashed: nobody answers there.
    if path.exists() && std::os::unix::net::UnixStream::connect(path).is_err() {
        std::fs::remove_file(path)?;
    }
    let listener = tokio::net::UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    loop {
        match listener.accept().await {
            Ok((stream, _)) => connections.answer(stream),
            // That connection only (a client gone at once, too many files
            // open for now): the socket keeps listening.
            Err(_) => tokio::time::sleep(PAUSE_AFTER_A_FAILED_CONNECTION).await,
        }
    }
}

#[cfg(not(unix))]
async fn serve_unix_socket(_path: &Path, _connections: Connections) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Unix sockets are not used on Windows",
    ))
}

/// Answers the challenge, then reads one request line, answers it, and closes
/// the connection. A client that only checks the app is there closes at once;
/// one that sends no line within the time limit is let go.
async fn answer_one_connection<Stream>(stream: Stream, connections: Connections)
where
    Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Connections {
        key_file,
        handler,
        client_time_limit,
    } = connections;
    let (reading, mut writing) = tokio::io::split(stream);
    let mut reading = BufReader::new(tokio::io::AsyncReadExt::take(
        reading,
        MAXIMUM_REQUEST_LENGTH,
    ));
    let Some(first_line) = read_line_within(&mut reading, client_time_limit).await else {
        return;
    };
    let proof = match proof_for_challenge(&first_line, &key_file) {
        Ok(proof) => proof,
        Err(refusal) => {
            send_line(&mut writing, &refusal).await;
            return;
        }
    };
    if !send_line(&mut writing, &proof).await {
        return;
    }
    let Some(request_line) = read_line_within(&mut reading, client_time_limit).await else {
        return;
    };
    let response = match serde_json::from_str::<LinkRequest>(&request_line) {
        Ok(request) if request.protocol_version == PROTOCOL_VERSION => {
            tokio::task::spawn_blocking(move || handler(request))
                .await
                .unwrap_or_else(|join_error| refused(format!("the Kadr app failed: {join_error}")))
        }
        Ok(request) => version_refusal(request.protocol_version),
        Err(error) => refused(format!("the request was unreadable: {error}")),
    };
    send_line(&mut writing, &response).await;
    let _ = writing.shutdown().await;
}

/// The proof for the challenge in `first_line`, or why there is none.
fn proof_for_challenge(first_line: &str, key_file: &Path) -> Result<LinkProof, LinkResponse> {
    let challenge = match serde_json::from_str::<LinkChallenge>(first_line) {
        Ok(challenge) if challenge.protocol_version == PROTOCOL_VERSION => challenge,
        Ok(challenge) => return Err(version_refusal(challenge.protocol_version)),
        // An older kadr-mcp sends its request at once.
        Err(_) => {
            return Err(match serde_json::from_str::<LinkRequest>(first_line) {
                Ok(request) if request.protocol_version != PROTOCOL_VERSION => {
                    version_refusal(request.protocol_version)
                }
                _ => refused("the link starts with a challenge".to_string()),
            });
        }
    };
    let challenge = BASE64
        .decode(&challenge.challenge_base64)
        .ok()
        .filter(|bytes| bytes.len() == SECRET_LENGTH)
        .ok_or_else(|| refused("the challenge was unreadable".to_string()))?;
    let key = LinkKey::read_or_create(key_file)
        .map_err(|error| refused(format!("the Kadr app cannot read its link key: {error}")))?;
    Ok(LinkProof {
        protocol_version: PROTOCOL_VERSION,
        proof_base64: BASE64.encode(key.proof_for(&challenge)),
    })
}

/// Reads one line, without its end; `None` when the client is gone, sent
/// nothing, or sent no whole line within `time_limit`.
async fn read_line_within<Reading>(reading: &mut Reading, time_limit: Duration) -> Option<String>
where
    Reading: tokio::io::AsyncBufRead + Unpin,
{
    let mut line = String::new();
    let read = tokio::time::timeout(time_limit, reading.read_line(&mut line)).await;
    if !matches!(read, Ok(Ok(_))) || line.trim().is_empty() {
        return None;
    }
    Some(line.trim_end().to_string())
}

/// Writes `message` as one line; whether it went.
async fn send_line<Writing, Message>(writing: &mut Writing, message: &Message) -> bool
where
    Writing: AsyncWrite + Unpin,
    Message: Serialize,
{
    let Ok(mut line) = serde_json::to_string(message) else {
        return false;
    };
    line.push('\n');
    // The client may have gone: nothing to do then.
    writing.write_all(line.as_bytes()).await.is_ok() && writing.flush().await.is_ok()
}

fn version_refusal(client_version: u32) -> LinkResponse {
    refused(format!(
        "the Kadr app speaks protocol {PROTOCOL_VERSION}, kadr-mcp {client_version}: update both"
    ))
}

fn refused(reason: String) -> LinkResponse {
    LinkResponse::Refused {
        reason,
        protocol_version: PROTOCOL_VERSION,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tokio::io::AsyncReadExt;

    use super::*;
    use crate::client::{send_to_app_at, something_listens_at};
    use crate::protocol::tool_output_from;

    /// How long a test waits for the app it opened before failing.
    const APP_START_TIMEOUT: Duration = Duration::from_secs(30);

    fn test_endpoint(name: &str, key_folder: &Path) -> LinkEndpoint {
        let unique = format!("kadr-app-test-server-{name}-{}", std::process::id());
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

    /// An app at `endpoint` answering every call with the tool's name.
    async fn open_app(
        endpoint: &LinkEndpoint,
        client_time_limit: Duration,
    ) -> tokio::task::JoinHandle<io::Result<()>> {
        let app = tokio::spawn(serve_with_client_time_limit(
            endpoint.clone(),
            Arc::new(|request: LinkRequest| {
                LinkResponse::from_tool_output(
                    &kadr_tools::ToolOutput::text(format!("ran {}", request.tool_name)),
                    None,
                )
            }),
            client_time_limit,
        ));
        wait_until_the_app_listens(&endpoint.address).await;
        app
    }

    async fn open_raw(address: &LinkAddress) -> Box<dyn AsyncReadWrite> {
        match address {
            #[cfg(windows)]
            LinkAddress::NamedPipe(name) => Box::new(
                tokio::net::windows::named_pipe::ClientOptions::new()
                    .open(name)
                    .unwrap(),
            ),
            #[cfg(unix)]
            LinkAddress::UnixSocket(path) => {
                Box::new(tokio::net::UnixStream::connect(path).await.unwrap())
            }
            #[allow(unreachable_patterns)]
            _ => panic!("no such address on this system"),
        }
    }

    trait AsyncReadWrite: AsyncRead + AsyncWrite + Unpin + Send {}
    impl<Stream: AsyncRead + AsyncWrite + Unpin + Send> AsyncReadWrite for Stream {}

    /// Opens `address` and closes it at once; every instance may be busy.
    async fn open_and_close(address: &LinkAddress) {
        match address {
            #[cfg(windows)]
            LinkAddress::NamedPipe(name) => {
                let _ = tokio::net::windows::named_pipe::ClientOptions::new().open(name);
            }
            #[cfg(unix)]
            LinkAddress::UnixSocket(path) => {
                let _ = tokio::net::UnixStream::connect(path).await;
            }
            #[allow(unreachable_patterns)]
            _ => panic!("no such address on this system"),
        }
    }

    fn call(endpoint: &LinkEndpoint) -> String {
        let request = LinkRequest {
            protocol_version: PROTOCOL_VERSION,
            client: "server test".to_string(),
            tool_name: "get_timeline".to_string(),
            arguments: serde_json::json!({}),
            allowed_folders: Vec::new(),
            expected_project_file: None,
        };
        let answer = send_to_app_at(endpoint, &request).unwrap().unwrap();
        let LinkResponse::ToolOutput {
            content, is_error, ..
        } = answer
        else {
            panic!("expected a tool output: {answer:?}");
        };
        tool_output_from(&content, is_error).all_text()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_client_that_sends_nothing_is_let_go() {
        let key_folder = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint("silent-client", key_folder.path());
        let _app = open_app(&endpoint, Duration::from_millis(300)).await;

        let mut silent = open_raw(&endpoint.address).await;
        let started = Instant::now();
        let mut received = Vec::new();
        let closed =
            tokio::time::timeout(Duration::from_secs(5), silent.read_to_end(&mut received)).await;
        assert!(closed.is_ok(), "the app kept the connection open");
        assert!(received.is_empty());
        assert!(started.elapsed() >= Duration::from_millis(250));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn clients_that_leave_at_once_do_not_stop_the_app_listening() {
        let key_folder = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint("hasty-clients", key_folder.path());
        let app = open_app(&endpoint, CLIENT_TIME_LIMIT).await;

        // Each opens the address and closes it at once, some of them before
        // the app lets them in.
        let hasty_clients: Vec<_> = (0..4)
            .map(|_| {
                let address = endpoint.address.clone();
                tokio::spawn(async move {
                    for _ in 0..100 {
                        open_and_close(&address).await;
                        tokio::task::yield_now().await;
                    }
                })
            })
            .collect();
        for client in hasty_clients {
            client.await.unwrap();
        }

        assert!(!app.is_finished(), "the app stopped listening: {app:?}");
        let calling = endpoint.clone();
        let answer = tokio::task::spawn_blocking(move || call(&calling))
            .await
            .unwrap();
        assert_eq!(answer, "ran get_timeline");
    }
}

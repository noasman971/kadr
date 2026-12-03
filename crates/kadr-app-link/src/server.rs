//! The app's side: listens on the pipe, proves itself to each client with the
//! link's key (decision record 0071), and answers each request with a handler
//! run on a blocking thread (tools decode video and render).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    LinkKey::read_or_create(&endpoint.key_file)?;
    let key_file = Arc::new(endpoint.key_file);
    match endpoint.address {
        LinkAddress::NamedPipe(name) => serve_named_pipe(&name, key_file, handler).await,
        LinkAddress::UnixSocket(path) => serve_unix_socket(&path, key_file, handler).await,
    }
}

#[cfg(windows)]
async fn serve_named_pipe(
    name: &str,
    key_file: Arc<PathBuf>,
    handler: LinkHandler,
) -> io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let mut listening = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(name)?;
    loop {
        listening.connect().await?;
        let connected = listening;
        listening = ServerOptions::new()
            .reject_remote_clients(true)
            .create(name)?;
        tokio::spawn(answer_one_connection(
            connected,
            Arc::clone(&key_file),
            Arc::clone(&handler),
        ));
    }
}

#[cfg(not(windows))]
async fn serve_named_pipe(
    _name: &str,
    _key_file: Arc<PathBuf>,
    _handler: LinkHandler,
) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "named pipes only exist on Windows",
    ))
}

#[cfg(unix)]
async fn serve_unix_socket(
    path: &Path,
    key_file: Arc<PathBuf>,
    handler: LinkHandler,
) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    // A socket file left by an app that crashed: nobody answers there.
    if path.exists() && std::os::unix::net::UnixStream::connect(path).is_err() {
        std::fs::remove_file(path)?;
    }
    let listener = tokio::net::UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    loop {
        let (stream, _) = listener.accept().await?;
        tokio::spawn(answer_one_connection(
            stream,
            Arc::clone(&key_file),
            Arc::clone(&handler),
        ));
    }
}

#[cfg(not(unix))]
async fn serve_unix_socket(
    _path: &Path,
    _key_file: Arc<PathBuf>,
    _handler: LinkHandler,
) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Unix sockets are not used on Windows",
    ))
}

/// Answers the challenge, then reads one request line, answers it, and closes
/// the connection. A client that only checks the app is there closes after
/// the proof.
async fn answer_one_connection<Stream>(stream: Stream, key_file: Arc<PathBuf>, handler: LinkHandler)
where
    Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (reading, mut writing) = tokio::io::split(stream);
    let mut reading = BufReader::new(tokio::io::AsyncReadExt::take(
        reading,
        MAXIMUM_REQUEST_LENGTH,
    ));
    let Some(first_line) = read_line(&mut reading).await else {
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
    let Some(request_line) = read_line(&mut reading).await else {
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

/// Reads one line, without its end; `None` when the client is gone or sent
/// nothing.
async fn read_line<Reading>(reading: &mut Reading) -> Option<String>
where
    Reading: tokio::io::AsyncBufRead + Unpin,
{
    let mut line = String::new();
    let read = reading.read_line(&mut line).await;
    if read.is_err() || line.trim().is_empty() {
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

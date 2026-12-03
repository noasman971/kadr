//! `kadr-mcp`'s side: one connection per tool call. The caller blocks (it runs
//! on the tool's own thread); the exchange runs on a small runtime of its own,
//! so that the wait for the app's proof has a time limit.
//!
//! Before sending anything, the client checks that the program listening knows
//! the link's key (decision record 0071): another program that took the app's
//! address first gets a random challenge and nothing else.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use crate::endpoint::{LinkAddress, LinkEndpoint, link_endpoint};
use crate::key::{LinkKey, random_secret};
use crate::protocol::{LinkChallenge, LinkProof, LinkRequest, LinkResponse, PROTOCOL_VERSION};

/// How long the app has to prove itself. It answers at once: the signature
/// takes microseconds and needs nothing the app's work could be holding.
pub const PROOF_TIME_LIMIT: Duration = Duration::from_secs(5);

/// How many times a busy pipe is tried again before giving up.
const BUSY_RETRIES: u32 = 40;
/// Pause between two tries of a busy pipe.
const BUSY_RETRY_PAUSE: Duration = Duration::from_millis(50);
/// The Windows error "all pipe instances are busy".
const ERROR_PIPE_BUSY: i32 = 231;
/// The longest proof line read: a proof is about a hundred bytes.
const MAXIMUM_PROOF_LENGTH: u64 = 1024;

/// Why a call through the link failed.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    /// The pipe broke or could not be opened.
    #[error("the link with the Kadr app failed: {0}")]
    Io(#[from] io::Error),
    /// The app answered something that is not a valid message.
    #[error("the Kadr app answered something unreadable: {0}")]
    Unreadable(#[from] serde_json::Error),
    /// The app closed the connection without answering.
    #[error("the Kadr app closed the link without answering")]
    NoAnswer,
    /// A program listens at the app's address but did not prove it knows the
    /// link's key (an older Kadr app, or another program): nothing was sent
    /// to it. The reason is the client's own words, never the program's.
    #[error(
        "a program listens where the Kadr app listens but did not prove it is the Kadr app \
         ({0}): nothing was sent to it"
    )]
    NotProven(&'static str),
    /// The link's key file exists but cannot be used: nothing was sent.
    #[error("the Kadr app link's key file \"{}\" cannot be used ({source})", path.display())]
    UnusableKey {
        /// The key file.
        path: PathBuf,
        /// Why it cannot be used.
        source: io::Error,
    },
}

impl LinkError {
    /// Whether nothing reached the program at the app's address, so the call
    /// can run elsewhere without being applied twice.
    pub fn nothing_was_sent(&self) -> bool {
        matches!(self, Self::NotProven(_) | Self::UnusableKey { .. })
    }
}

/// Sends `request` to the current user's open app and waits for its answer.
///
/// `Ok(None)` when no app is listening (it is closed), or when the app never
/// ran (no key file, or no data folder to keep one in): the caller works on
/// the project file itself.
///
/// # Errors
///
/// When an app is there but the exchange fails, or the program listening does
/// not prove it is the app ([`LinkError::nothing_was_sent`] tells which).
pub fn send_to_app(request: &LinkRequest) -> Result<Option<LinkResponse>, LinkError> {
    // Without a data folder, the app has no key either, so it cannot listen.
    let Ok(endpoint) = link_endpoint() else {
        return Ok(None);
    };
    send_to_app_at(&endpoint, request)
}

/// Same as [`send_to_app`], to the app listening at `endpoint`.
///
/// # Errors
///
/// When an app is there but the exchange fails, or the program listening does
/// not prove it is the app.
pub fn send_to_app_at(
    endpoint: &LinkEndpoint,
    request: &LinkRequest,
) -> Result<Option<LinkResponse>, LinkError> {
    send_with_proof_time_limit(endpoint, request, PROOF_TIME_LIMIT)
}

fn send_with_proof_time_limit(
    endpoint: &LinkEndpoint,
    request: &LinkRequest,
    proof_time_limit: Duration,
) -> Result<Option<LinkResponse>, LinkError> {
    let key = match LinkKey::read_from(&endpoint.key_file) {
        Ok(key) => key,
        // The app never ran, so it cannot be listening: nothing is tried.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(LinkError::UnusableKey {
                path: endpoint.key_file.clone(),
                source,
            });
        }
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let Some(connection) = connect(&endpoint.address).await? else {
            return Ok(None);
        };
        exchange(connection, &key, request, proof_time_limit)
            .await
            .map(Some)
    })
}

/// Whether a program listens at `address`, sending it nothing: the app, most
/// likely. `kadr-mcp` asks before changing a project file in the background,
/// which the app may have open. When it cannot tell (the pipe stays busy), the
/// answer is yes.
pub fn something_listens_at(address: &LinkAddress) -> bool {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return true;
    };
    runtime.block_on(async { !matches!(connect(address).await, Ok(None)) })
}

/// A connection to the app, readable and writable.
trait Connection: AsyncRead + AsyncWrite + Unpin + Send {}
impl<Stream: AsyncRead + AsyncWrite + Unpin + Send> Connection for Stream {}

async fn exchange(
    connection: Box<dyn Connection>,
    key: &LinkKey,
    request: &LinkRequest,
    proof_time_limit: Duration,
) -> Result<LinkResponse, LinkError> {
    let (reading, mut writing) = tokio::io::split(connection);
    let mut reading = BufReader::new(reading);
    tokio::time::timeout(
        proof_time_limit,
        require_proof(&mut reading, &mut writing, key),
    )
    .await
    .map_err(|_| LinkError::NotProven("no proof came in time"))??;
    write_line(&mut writing, request).await?;
    let mut answer = String::new();
    reading.read_line(&mut answer).await?;
    if answer.trim().is_empty() {
        return Err(LinkError::NoAnswer);
    }
    Ok(serde_json::from_str(answer.trim_end())?)
}

/// Sends a new challenge and checks the answer.
async fn require_proof<Reading, Writing>(
    reading: &mut Reading,
    writing: &mut Writing,
    key: &LinkKey,
) -> Result<(), LinkError>
where
    Reading: tokio::io::AsyncBufRead + Unpin,
    Writing: AsyncWrite + Unpin,
{
    let challenge = random_secret()?;
    let message = LinkChallenge {
        protocol_version: PROTOCOL_VERSION,
        challenge_base64: BASE64.encode(challenge),
    };
    write_line(writing, &message)
        .await
        .map_err(|_| LinkError::NotProven("it did not take the challenge"))?;
    let mut line = String::new();
    reading
        .take(MAXIMUM_PROOF_LENGTH)
        .read_line(&mut line)
        .await
        .map_err(|_| LinkError::NotProven("the link broke before a proof came"))?;
    let proof = serde_json::from_str::<LinkProof>(line.trim_end())
        .ok()
        .and_then(|proof| BASE64.decode(proof.proof_base64).ok())
        .ok_or(LinkError::NotProven(
            "it answered something that is not a proof",
        ))?;
    if !key.accepts_proof(&challenge, &proof) {
        return Err(LinkError::NotProven("its proof was wrong"));
    }
    Ok(())
}

/// Writes `message` as one line of JSON.
async fn write_line<Writing, Message>(
    writing: &mut Writing,
    message: &Message,
) -> Result<(), LinkError>
where
    Writing: AsyncWrite + Unpin,
    Message: Serialize,
{
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    writing.write_all(line.as_bytes()).await?;
    writing.flush().await?;
    Ok(())
}

/// Opens the app's address; `None` when nothing listens there.
async fn connect(address: &LinkAddress) -> Result<Option<Box<dyn Connection>>, LinkError> {
    for _ in 0..BUSY_RETRIES {
        match open(address) {
            Ok(connection) => return Ok(Some(connection)),
            Err(error) if is_absent(&error) => return Ok(None),
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(BUSY_RETRY_PAUSE).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(LinkError::Io(io::Error::other(
        "the Kadr app's pipe stayed busy",
    )))
}

/// Whether the error means that no app is listening.
fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    )
}

fn open(address: &LinkAddress) -> io::Result<Box<dyn Connection>> {
    match address {
        LinkAddress::NamedPipe(name) => open_named_pipe(name),
        LinkAddress::UnixSocket(path) => open_unix_socket(path),
    }
}

#[cfg(windows)]
fn open_named_pipe(name: &str) -> io::Result<Box<dyn Connection>> {
    Ok(Box::new(
        tokio::net::windows::named_pipe::ClientOptions::new().open(name)?,
    ))
}

#[cfg(not(windows))]
fn open_named_pipe(_name: &str) -> io::Result<Box<dyn Connection>> {
    Err(io::Error::from(io::ErrorKind::NotFound))
}

#[cfg(unix)]
fn open_unix_socket(path: &std::path::Path) -> io::Result<Box<dyn Connection>> {
    let stream = std::os::unix::net::UnixStream::connect(path)?;
    stream.set_nonblocking(true)?;
    Ok(Box::new(tokio::net::UnixStream::from_std(stream)?))
}

#[cfg(not(unix))]
fn open_unix_socket(_path: &std::path::Path) -> io::Result<Box<dyn Connection>> {
    Err(io::Error::from(io::ErrorKind::NotFound))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    fn test_endpoint(name: &str, key_folder: &std::path::Path) -> LinkEndpoint {
        let unique = format!("kadr-app-test-client-{name}-{}", std::process::id());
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

    fn request() -> LinkRequest {
        LinkRequest {
            protocol_version: PROTOCOL_VERSION,
            client: "client test".to_string(),
            tool_name: "get_timeline".to_string(),
            arguments: serde_json::json!({}),
            allowed_folders: vec![PathBuf::from("C:/Videos")],
            expected_project_file: None,
        }
    }

    /// A program at `address` that reads what comes and never answers; it
    /// records whether anything came after the challenge.
    #[cfg(windows)]
    async fn listen_silently(address: &LinkAddress, got_more: Arc<AtomicBool>) {
        let LinkAddress::NamedPipe(name) = address else {
            panic!("a pipe on Windows");
        };
        let pipe = tokio::net::windows::named_pipe::ServerOptions::new()
            .first_pipe_instance(true)
            .create(name)
            .unwrap();
        tokio::spawn(async move {
            pipe.connect().await.unwrap();
            read_lines_without_answering(pipe, got_more).await;
        });
    }

    #[cfg(unix)]
    async fn listen_silently(address: &LinkAddress, got_more: Arc<AtomicBool>) {
        let LinkAddress::UnixSocket(path) = address else {
            panic!("a socket on Unix");
        };
        let _ = std::fs::remove_file(path);
        let listener = tokio::net::UnixListener::bind(path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            read_lines_without_answering(stream, got_more).await;
        });
    }

    async fn read_lines_without_answering(
        stream: impl AsyncRead + AsyncWrite + Unpin,
        got_more: Arc<AtomicBool>,
    ) {
        let mut lines = BufReader::new(stream).lines();
        let mut count = 0;
        while let Ok(Some(_)) = lines.next_line().await {
            count += 1;
            if count > 1 {
                got_more.store(true, Ordering::SeqCst);
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_program_that_does_not_answer_the_challenge_gets_nothing() {
        let key_folder = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint("silent", key_folder.path());
        LinkKey::read_or_create(&endpoint.key_file).unwrap();
        let got_more = Arc::new(AtomicBool::new(false));
        listen_silently(&endpoint.address, Arc::clone(&got_more)).await;

        let started = std::time::Instant::now();
        let answer = tokio::task::spawn_blocking(move || {
            send_with_proof_time_limit(&endpoint, &request(), Duration::from_millis(300))
        })
        .await
        .unwrap();
        let error = answer.unwrap_err();
        assert!(
            matches!(error, LinkError::NotProven("no proof came in time")),
            "{error}"
        );
        assert!(error.nothing_was_sent());
        assert!(started.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!got_more.load(Ordering::SeqCst), "the request was sent");
    }

    #[test]
    fn without_a_key_file_nothing_is_tried() {
        let key_folder = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint("no-key", key_folder.path());
        assert!(send_to_app_at(&endpoint, &request()).unwrap().is_none());
    }

    #[test]
    fn a_damaged_key_file_is_reported_before_anything_is_sent() {
        let key_folder = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint("damaged-key", key_folder.path());
        std::fs::write(&endpoint.key_file, "not a key").unwrap();
        let error = send_to_app_at(&endpoint, &request()).unwrap_err();
        assert!(matches!(error, LinkError::UnusableKey { .. }), "{error}");
        assert!(error.nothing_was_sent());
    }
}

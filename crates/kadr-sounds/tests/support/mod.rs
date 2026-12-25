//! A small web server on this computer that plays the sound sites, so that no
//! test asks the real ones. Also used by the tests of `kadr-app-backend`.
//!
//! `/incompetech.com/…`, `/archive.org/…` and `/commons.wikimedia.org/…` are the
//! sites, as `SoundLibrary::on_local_server` expects them.

// Each test program uses a part of it.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The status of an answer that is none: the server hangs up.
const HUNG_UP: u16 = 0;

/// What the server answers at one address.
#[derive(Clone)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Closes the connection after this many bytes of the body.
    pub cut_after: Option<usize>,
    /// Waits before answering.
    pub delay: Duration,
    /// Waits between two pieces of 16 KB.
    pub pace: Duration,
    /// Answers the bytes asked with `Range`, as the sites do.
    pub knows_ranges: bool,
}

impl Answer {
    pub fn new(content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".to_string(), content_type.to_string())],
            body: body.into(),
            cut_after: None,
            delay: Duration::ZERO,
            pace: Duration::ZERO,
            knows_ranges: true,
        }
    }

    pub fn json(body: impl Into<Vec<u8>>) -> Self {
        Self::new("application/json", body)
    }

    pub fn mp3(body: impl Into<Vec<u8>>) -> Self {
        Self::new("audio/mpeg", body)
    }

    pub fn status(status: u16) -> Self {
        Self {
            status,
            ..Self::new("text/html", "no")
        }
    }

    /// Closes the connection without a word.
    pub fn hung_up() -> Self {
        Self::status(HUNG_UP)
    }

    pub fn redirection(address: &str) -> Self {
        Self::status(302).header("Location", address)
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn cut_after(self, bytes: usize) -> Self {
        Self {
            cut_after: Some(bytes),
            ..self
        }
    }

    pub fn after(self, delay: Duration) -> Self {
        Self { delay, ..self }
    }

    pub fn paced(self, pace: Duration) -> Self {
        Self { pace, ..self }
    }

    pub fn without_ranges(self) -> Self {
        Self {
            knows_ranges: false,
            ..self
        }
    }
}

/// A request the server got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The path, without what follows the `?`.
    pub path: String,
    /// What follows the `?`, as it was sent.
    pub query: String,
    /// The headers, their names in lower case.
    pub headers: HashMap<String, String>,
}

#[derive(Default)]
struct Shared {
    /// The answers by path. Several at one path are given in turn, the last
    /// one then stays.
    answers: Mutex<HashMap<String, Vec<Answer>>>,
    received: Mutex<Vec<Received>>,
    is_stopped: AtomicBool,
}

/// The server, stopped when dropped.
pub struct LocalServer {
    pub port: u16,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl LocalServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared::default());
        let thread = thread::spawn({
            let shared = Arc::clone(&shared);
            move || {
                let mut connections = Vec::new();
                for stream in listener.incoming().flatten() {
                    if shared.is_stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let shared = Arc::clone(&shared);
                    connections.push(thread::spawn(move || serve(&stream, &shared)));
                }
                for connection in connections {
                    let _ = connection.join();
                }
            }
        });
        Self {
            port,
            shared,
            thread: Some(thread),
        }
    }

    /// The server's own address of `path`.
    pub fn address(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Answers `answer` at `path` (written with its `%XX`), whatever follows
    /// the `?`. Given again for a path, it comes after those already there.
    pub fn at(&self, path: &str, answer: Answer) -> &Self {
        let mut answers = self.shared.answers.lock().unwrap();
        answers.entry(path.to_string()).or_default().push(answer);
        self
    }

    /// Answers `answers` at `path` in turn, in place of what was there.
    pub fn replace<const COUNT: usize>(&self, path: &str, answers: [Answer; COUNT]) {
        let mut all = self.shared.answers.lock().unwrap();
        all.insert(path.to_string(), answers.to_vec());
    }

    /// Every request so far, in order.
    pub fn received(&self) -> Vec<Received> {
        self.shared.received.lock().unwrap().clone()
    }

    /// The requests whose path starts with `start`.
    pub fn received_at(&self, start: &str) -> Vec<Received> {
        let mut received = self.received();
        received.retain(|request| request.path.starts_with(start));
        received
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.shared.is_stopped.store(true, Ordering::SeqCst);
        // Wakes the thread waiting for a connection.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Reads one request, answers, and closes the connection.
fn serve(stream: &TcpStream, shared: &Shared) {
    // A connection opened and never used must not hold the server.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Some(request) = read_request(stream) else {
        return;
    };
    let answer = {
        let mut answers = shared.answers.lock().unwrap();
        match answers.get_mut(&request.path) {
            Some(turns) if turns.len() > 1 => turns.remove(0),
            Some(turns) => turns[0].clone(),
            None => Answer::status(404),
        }
    };
    let range = request.headers.get("range").cloned();
    shared.received.lock().unwrap().push(request);
    // Whoever asked may have left: writing then fails, and that is fine.
    let _ = write_answer(stream, &answer, range.as_deref(), shared);
}

fn read_request(stream: &TcpStream) -> Option<Received> {
    let mut lines = BufReader::new(stream).lines();
    let first = lines.next()?.ok()?;
    let target = first.split(' ').nth(1)?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = HashMap::new();
    for line in lines {
        let line = line.ok()?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
        }
    }
    Some(Received {
        path: path.to_string(),
        query: query.to_string(),
        headers,
    })
}

fn write_answer(
    mut stream: &TcpStream,
    answer: &Answer,
    range: Option<&str>,
    shared: &Shared,
) -> std::io::Result<()> {
    wait(answer.delay, shared);
    if answer.status == HUNG_UP {
        return Ok(());
    }
    let whole = answer.body.len();
    let asked = range
        .filter(|_| answer.knows_ranges && answer.status == 200)
        .and_then(|range| read_range(range, whole));
    let (status, body, content_range) = match asked {
        Some(Some((first, last))) => (
            206,
            &answer.body[first..=last],
            Some(format!("bytes {first}-{last}/{whole}")),
        ),
        Some(None) => (416, &answer.body[..0], Some(format!("bytes */{whole}"))),
        None => (answer.status, &answer.body[..], None),
    };
    let mut head = format!(
        "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in &answer.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(content_range) = content_range {
        head.push_str(&format!("Content-Range: {content_range}\r\n"));
    }
    stream.write_all(format!("{head}\r\n").as_bytes())?;
    let body = &body[..answer.cut_after.unwrap_or(body.len()).min(body.len())];
    for piece in body.chunks(16 * 1024) {
        if shared.is_stopped.load(Ordering::SeqCst) {
            break;
        }
        stream.write_all(piece)?;
        wait(answer.pace, shared);
    }
    stream.flush()
}

/// Waits for `length`, or until the server stops.
fn wait(length: Duration, shared: &Shared) {
    let end = Instant::now() + length;
    while Instant::now() < end && !shared.is_stopped.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(20).min(length));
    }
}

/// The first and last bytes of `bytes=0-99` or `bytes=100-`: `Some(None)` when
/// they are past the end.
fn read_range(range: &str, whole: usize) -> Option<Option<(usize, usize)>> {
    let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
    let first: usize = first.parse().ok()?;
    let last = last.parse().unwrap_or(usize::MAX).min(whole.max(1) - 1);
    Some((first < whole).then_some((first, last)))
}

/// Bytes that look like an MP3 file, `size` of them, no two pieces alike.
pub fn fake_mp3(size: usize) -> Vec<u8> {
    let mut bytes = b"ID3\x04\x00\x00".to_vec();
    let mut state = 7_u32;
    while bytes.len() < size {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        bytes.push((state >> 16) as u8);
    }
    bytes.truncate(size);
    bytes
}

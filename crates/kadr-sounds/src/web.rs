//! The only file of this crate that opens a connection.
//!
//! Kadr asks the sites of [`AllowedHosts`] and nobody else, always in `https`.
//! (What reads a video's page is not in this crate, and asks YouTube itself: a
//! program on a computer, see `video_reading.rs`, or the app's own library on a
//! phone, see `video_pages.rs`.)
//! It follows redirections itself, four at most, each checked against the same
//! list: a site that sends the request elsewhere is refused. A request says
//! which program asks and nothing about the user or their project, and sends
//! no cookie.
//!
//! Each request runs on a thread of its own, which hands the answer over piece
//! by piece. Whoever waits looks every [`STOP_CHECK_INTERVAL`] whether the
//! answer is still wanted, so a search or a download stops at once even when a
//! site is silent.
//!
//! A site that says it has too many requests (429, 503) is left alone for as
//! long as it asks, unless whoever asks has waits of its own
//! ([`WebClient::without_rests`]).

use std::collections::HashMap;
use std::io::Read;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ureq::http::{HeaderMap, Response, StatusCode, Uri, header};

/// How Kadr names itself to the sites: the tool and its version only.
pub const USER_AGENT: &str = concat!(
    "Kadr/",
    env!("CARGO_PKG_VERSION"),
    " (open source video editor)"
);
/// How often a wait looks whether the answer is still wanted.
const STOP_CHECK_INTERVAL: Duration = Duration::from_millis(100);
/// The most redirections followed.
const LONGEST_REDIRECTION: usize = 4;
/// The longest answer read as text (the largest known, a catalogue, has 0.9 MB).
const LARGEST_TEXT_IN_BYTES: usize = 4 * 1024 * 1024;
/// How much of an answer is handed over at once.
const PIECE_IN_BYTES: usize = 64 * 1024;
/// How many pieces may wait to be taken.
const WAITING_PIECES: usize = 4;
/// How long a busy site is left alone when it does not say, doubled each time
/// it is still busy, up to the longest.
const SHORTEST_REST: Duration = Duration::from_secs(60);
const LONGEST_REST: Duration = Duration::from_secs(600);

/// Why a site gave no answer, or not a whole one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum WebError {
    /// The computer has no connection, or the site's name leads nowhere.
    #[error("no connection: {0}")]
    Offline(String),
    /// The site is busy, too slow, or in trouble.
    #[error("the site is not answering: {0}")]
    Busy(String),
    /// The connection broke in the middle of the answer.
    #[error("the connection was cut: {0}")]
    Interrupted(String),
    /// What the site answers cannot be used, now or later.
    #[error("{0}")]
    Refused(String),
    /// Nobody wants the answer any more.
    #[error("stopped")]
    Stopped,
}

/// Which addresses may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AllowedHosts {
    /// The sound sites, in `https`.
    SoundSites,
    /// YouTube's file servers, in `https`, for the sound of a video whose page
    /// the app read itself.
    VideoFileServers,
    /// GitHub, in `https`, for the programs that read a video's link.
    #[cfg(not(target_os = "android"))]
    VideoToolSites,
    /// A server of this computer, for tests: `http://127.0.0.1:<port>` alone.
    ThisComputer {
        /// The server's port.
        port: u16,
    },
}

impl AllowedHosts {
    /// Whether `address` may be asked.
    fn allow(self, address: &Uri) -> bool {
        let (Some(scheme), Some(authority)) = (address.scheme_str(), address.authority()) else {
            return false;
        };
        // "archive.org@example.com" names example.com.
        if authority.as_str().contains('@') {
            return false;
        }
        let host = authority.host().to_ascii_lowercase();
        let port = authority.port_u16();
        match self {
            Self::SoundSites => {
                scheme == "https" && matches!(port, None | Some(443)) && is_sound_host(&host)
            }
            Self::VideoFileServers => {
                scheme == "https"
                    && matches!(port, None | Some(443))
                    && host.ends_with(".googlevideo.com")
            }
            #[cfg(not(target_os = "android"))]
            Self::VideoToolSites => {
                scheme == "https" && matches!(port, None | Some(443)) && is_video_tool_host(&host)
            }
            Self::ThisComputer { port: allowed } => {
                scheme == "http" && host == "127.0.0.1" && port == Some(allowed)
            }
        }
    }

    /// The name of the site at `address`, which rests when it is busy: its host,
    /// or its folder on a server that plays them all.
    fn site_at(self, address: &Uri) -> String {
        let name = match self {
            Self::SoundSites | Self::VideoFileServers => address.host(),
            #[cfg(not(target_os = "android"))]
            Self::VideoToolSites => address.host(),
            Self::ThisComputer { .. } => address.path().split('/').nth(1),
        };
        name.unwrap_or_default().to_ascii_lowercase()
    }
}

/// The sites Kadr knows, and the Internet Archive's own file servers
/// (`ia801234.us.archive.org`).
fn is_sound_host(host: &str) -> bool {
    matches!(
        host,
        "incompetech.com" | "commons.wikimedia.org" | "upload.wikimedia.org" | "archive.org"
    ) || host.ends_with(".archive.org")
}

/// GitHub, and where it keeps the files of a release.
#[cfg(not(target_os = "android"))]
fn is_video_tool_host(host: &str) -> bool {
    matches!(
        host,
        "github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com"
    )
}

/// How long each step of a request may take.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience {
    /// To find the site and connect to it.
    pub(crate) connection: Duration,
    /// For its answer to start.
    pub(crate) answer: Duration,
    /// Without a byte in the middle of an answer.
    pub(crate) silence: Duration,
}

impl Patience {
    /// What the sites get.
    pub(crate) const USUAL: Self = Self {
        connection: Duration::from_secs(10),
        answer: Duration::from_secs(15),
        silence: Duration::from_secs(30),
    };
}

/// Which bytes of a file are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteRange {
    /// All of it.
    Whole,
    /// Its first bytes, this many.
    First(u64),
    /// From this byte to its end.
    From(u64),
    /// From one byte to another, both included, or to the end when it comes
    /// before.
    Between { first: u64, last: u64 },
}

impl ByteRange {
    fn header(self) -> Option<String> {
        match self {
            Self::Whole | Self::First(0) | Self::From(0) => None,
            Self::First(count) => Some(format!("bytes=0-{}", count - 1)),
            Self::From(first) => Some(format!("bytes={first}-")),
            Self::Between { first, last } => Some(format!("bytes={first}-{last}")),
        }
    }
}

/// What is known of an answer before its first byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnswerHead {
    /// The type the site gives: `audio/mpeg`.
    pub(crate) content_type: String,
    /// Which byte of the file the answer starts at.
    pub(crate) starts_at_byte: u64,
    /// The whole file's length, when the site says.
    pub(crate) file_size_in_bytes: Option<u64>,
}

/// What the request's thread hands over.
enum Message {
    Head(Result<AnswerHead, WebError>),
    Piece(Vec<u8>),
    /// The end of the answer, or what cut it.
    End(Result<(), WebError>),
}

/// An answer being received.
pub(crate) struct WebAnswer {
    pub(crate) head: AnswerHead,
    messages: Receiver<Message>,
}

impl WebAnswer {
    /// The next bytes, `None` at the end. Dropping the answer before its end
    /// closes the connection.
    pub(crate) fn next_piece(
        &mut self,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<u8>>, WebError> {
        match receive(&self.messages, wanted)? {
            Message::Piece(piece) => Ok(Some(piece)),
            Message::End(end) => end.map(|()| None),
            Message::Head(_) => Err(WebError::Refused("an answer started twice".to_string())),
        }
    }
}

/// Asks the allowed sites.
pub(crate) struct WebClient {
    agent: ureq::Agent,
    hosts: AllowedHosts,
    /// None for whoever waits by itself before asking again.
    rests: Option<Arc<SiteRests>>,
}

impl WebClient {
    pub(crate) fn new(hosts: AllowedHosts, patience: Patience) -> Self {
        let mut config = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            // Kadr follows redirections itself, to check each address.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_resolve(Some(patience.connection))
            .timeout_connect(Some(patience.connection))
            .timeout_recv_response(Some(patience.answer))
            .timeout_per_read(Some(patience.silence));
        if matches!(hosts, AllowedHosts::ThisComputer { .. }) {
            // A proxy of the computer must not stand between a test and its server.
            config = config.proxy(None);
        }
        Self {
            agent: config.build().into(),
            hosts,
            rests: Some(Arc::default()),
        }
    }

    /// Asks a busy site again as soon as it is told to, for whoever waits a
    /// little longer after each refusal.
    pub(crate) fn without_rests(self) -> Self {
        Self {
            rests: None,
            ..self
        }
    }

    /// Asks `address` for the bytes of `range`, and returns once the answer
    /// starts. A site that has nothing at `range` answers from the first byte.
    /// Nothing is asked when nobody wants the answer any more.
    pub(crate) fn ask(
        &self,
        address: &str,
        range: ByteRange,
        wanted: &dyn Fn() -> bool,
    ) -> Result<WebAnswer, WebError> {
        if !wanted() {
            return Err(WebError::Stopped);
        }
        let (sender, messages) = mpsc::sync_channel(WAITING_PIECES);
        let request = Request {
            agent: self.agent.clone(),
            hosts: self.hosts,
            rests: self.rests.clone(),
        };
        let address = address.to_string();
        thread::Builder::new()
            .name("sound request".to_string())
            .spawn(move || request.run(&address, range, &sender))
            .map_err(|error| WebError::Refused(format!("the request could not start: {error}")))?;
        match receive(&messages, wanted)? {
            Message::Head(head) => Ok(WebAnswer {
                head: head?,
                messages,
            }),
            _ => Err(WebError::Refused("an answer without a start".to_string())),
        }
    }

    /// The whole answer of `address`, as text. One that is cut is asked once more.
    pub(crate) fn text(
        &self,
        address: &str,
        wanted: &dyn Fn() -> bool,
    ) -> Result<String, WebError> {
        match self.text_at_once(address, wanted) {
            Err(WebError::Interrupted(_)) => self.text_at_once(address, wanted),
            answer => answer,
        }
    }

    fn text_at_once(&self, address: &str, wanted: &dyn Fn() -> bool) -> Result<String, WebError> {
        let mut answer = self.ask(address, ByteRange::Whole, wanted)?;
        let mut bytes = Vec::new();
        while let Some(piece) = answer.next_piece(wanted)? {
            if bytes.len() + piece.len() > LARGEST_TEXT_IN_BYTES {
                return Err(WebError::Refused("the answer is too long".to_string()));
            }
            bytes.extend(piece);
        }
        String::from_utf8(bytes)
            .map_err(|_| WebError::Refused("the answer is not a text".to_string()))
    }
}

/// The next message, looking every [`STOP_CHECK_INTERVAL`] whether it is still
/// wanted.
fn receive(messages: &Receiver<Message>, wanted: &dyn Fn() -> bool) -> Result<Message, WebError> {
    loop {
        if !wanted() {
            return Err(WebError::Stopped);
        }
        match messages.recv_timeout(STOP_CHECK_INTERVAL) {
            Ok(message) => return Ok(message),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(WebError::Interrupted(
                    "the request ended without a word".to_string(),
                ));
            }
        }
    }
}

/// One request, on its own thread.
struct Request {
    agent: ureq::Agent,
    hosts: AllowedHosts,
    rests: Option<Arc<SiteRests>>,
}

impl Request {
    /// Hands the answer over. A message nobody takes any more ends the thread.
    fn run(&self, address: &str, range: ByteRange, sender: &SyncSender<Message>) {
        let (head, response) = match self.start(address, range) {
            Ok(started) => started,
            Err(error) => {
                let _ = sender.send(Message::Head(Err(error)));
                return;
            }
        };
        if sender.send(Message::Head(Ok(head))).is_err() {
            return;
        }
        let mut body = response.into_body().into_reader();
        let mut buffer = vec![0_u8; PIECE_IN_BYTES];
        let end = loop {
            match body.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(count) => {
                    if sender
                        .send(Message::Piece(buffer[..count].to_vec()))
                        .is_err()
                    {
                        return;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => break Err(WebError::Interrupted(error.to_string())),
            }
        };
        let _ = sender.send(Message::End(end));
    }

    /// Follows the redirections to the answer.
    fn start(
        &self,
        address: &str,
        range: ByteRange,
    ) -> Result<(AnswerHead, Response<ureq::Body>), WebError> {
        let mut address: Uri = address
            .parse()
            .map_err(|_| WebError::Refused("an address that cannot be read".to_string()))?;
        for _ in 0..=LONGEST_REDIRECTION {
            if !self.hosts.allow(&address) {
                return Err(WebError::Refused(format!(
                    "{} is not one of the sites Kadr asks",
                    address.host().unwrap_or("this address")
                )));
            }
            let site = self.hosts.site_at(&address);
            if let Some(rests) = &self.rests {
                rests.check(&site)?;
            }
            let response = self.call(&address, range)?;
            let status = response.status();
            if is_redirection(status) {
                address = redirection(&address, response.headers())?;
                continue;
            }
            return match status {
                StatusCode::OK | StatusCode::PARTIAL_CONTENT => {
                    if let Some(rests) = &self.rests {
                        rests.forget(&site);
                    }
                    Ok((head_of(&response)?, response))
                }
                StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
                    if let Some(rests) = &self.rests {
                        rests.start(&site, asked_rest(response.headers()));
                    }
                    Err(WebError::Busy(format!("{site} answers {status}")))
                }
                StatusCode::RANGE_NOT_SATISFIABLE if range != ByteRange::Whole => {
                    // The file is shorter than what was kept of it: it changed.
                    self.start(&address.to_string(), ByteRange::Whole)
                }
                status if status.is_server_error() => {
                    Err(WebError::Busy(format!("{site} answers {status}")))
                }
                status => Err(WebError::Refused(format!("{site} answers {status}"))),
            };
        }
        Err(WebError::Refused("too many redirections".to_string()))
    }

    /// Asks once, and once more when the connection broke before an answer: the
    /// site may have closed the one kept from the request before.
    fn call(&self, address: &Uri, range: ByteRange) -> Result<Response<ureq::Body>, WebError> {
        let ask = || {
            let mut request = self.agent.get(address);
            if let Some(range) = range.header() {
                request = request.header(header::RANGE, range);
            }
            request.call()
        };
        match ask() {
            Err(error) if is_worth_a_second_try(&error) => ask(),
            answer => answer,
        }
        .map_err(|error| request_error(&error))
    }
}

fn is_redirection(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    )
}

/// Where a redirection from `address` leads: a whole address, or a path of the
/// same site.
fn redirection(address: &Uri, headers: &HeaderMap) -> Result<Uri, WebError> {
    let nowhere = || WebError::Refused("a redirection that leads nowhere".to_string());
    let location = headers
        .get(header::LOCATION)
        .and_then(|location| location.to_str().ok())
        .ok_or_else(nowhere)?;
    let whole = match (address.scheme_str(), address.authority()) {
        (Some(scheme), _) if location.starts_with("//") => format!("{scheme}:{location}"),
        (Some(scheme), Some(authority)) if location.starts_with('/') => {
            format!("{scheme}://{authority}{location}")
        }
        _ => location.to_string(),
    };
    whole.parse().map_err(|_| nowhere())
}

/// What the headers of an answer say of the file.
fn head_of(response: &Response<ureq::Body>) -> Result<AnswerHead, WebError> {
    let text = |name| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
    };
    let content_type = text(header::CONTENT_TYPE)
        .and_then(|value| value.split(';').next())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let (starts_at_byte, file_size_in_bytes) = if response.status() == StatusCode::PARTIAL_CONTENT {
        text(header::CONTENT_RANGE)
            .and_then(read_content_range)
            .ok_or_else(|| WebError::Refused("a part of a file without saying which".to_string()))?
    } else {
        let length = text(header::CONTENT_LENGTH).and_then(|length| length.trim().parse().ok());
        (0, length)
    };
    Ok(AnswerHead {
        content_type,
        starts_at_byte,
        file_size_in_bytes,
    })
}

/// The first byte and the whole length of `bytes 1000-1999/2000` (the length
/// may be `*`, unknown).
fn read_content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (range, length) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    let first_byte = range.split_once('-')?.0.trim().parse().ok()?;
    Some((first_byte, length.trim().parse().ok()))
}

/// Whether asking again at once may work: the connection broke, neither for
/// want of a network nor because the site takes too long.
fn is_worth_a_second_try(error: &ureq::Error) -> bool {
    matches!(error, ureq::Error::Io(_) | ureq::Error::Protocol(_))
        && !matches!(request_error(error), WebError::Offline(_))
}

/// What went wrong before an answer started.
fn request_error(error: &ureq::Error) -> WebError {
    use std::io::ErrorKind;
    let message = error.to_string();
    let is_offline = match error {
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::ConnectProxyFailed(_)
        | ureq::Error::Timeout(ureq::Timeout::Resolve) => true,
        ureq::Error::Io(error) => matches!(
            error.kind(),
            ErrorKind::ConnectionRefused
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NetworkDown
                | ErrorKind::AddrNotAvailable
        ),
        _ => false,
    };
    if is_offline {
        WebError::Offline(message)
    } else {
        WebError::Busy(message)
    }
}

/// How long the site asks to be left alone, when it says so in seconds.
fn asked_rest(headers: &HeaderMap) -> Option<Duration> {
    headers
        .get(header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
        .map(Duration::from_secs)
}

/// The sites that asked to be left alone, and until when.
#[derive(Debug, Default)]
struct SiteRests {
    by_site: Mutex<HashMap<String, SiteRest>>,
}

#[derive(Debug, Clone, Copy)]
struct SiteRest {
    until: Instant,
    length: Duration,
}

impl SiteRests {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, SiteRest>> {
        self.by_site.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Refuses to ask `site` while it rests.
    fn check(&self, site: &str) -> Result<(), WebError> {
        match self.lock().get(site) {
            Some(rest) if Instant::now() < rest.until => Err(WebError::Busy(format!(
                "{site} asked to be left alone for a while"
            ))),
            _ => Ok(()),
        }
    }

    /// Leaves `site` alone for as long as it asked, or twice as long as last time.
    fn start(&self, site: &str, asked: Option<Duration>) {
        let mut by_site = self.lock();
        let length = asked
            .unwrap_or_else(|| {
                by_site
                    .get(site)
                    .map_or(SHORTEST_REST, |previous| previous.length * 2)
            })
            .min(LONGEST_REST);
        let rest = SiteRest {
            until: Instant::now() + length,
            length,
        };
        by_site.insert(site.to_string(), rest);
    }

    /// `site` answers again.
    fn forget(&self, site: &str) {
        self.lock().remove(site);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(address: &str) -> bool {
        address
            .parse()
            .is_ok_and(|address| AllowedHosts::SoundSites.allow(&address))
    }

    #[test]
    fn only_the_sound_sites_are_asked_and_only_in_https() {
        for address in [
            "https://archive.org/metadata/x",
            "https://dn721908.ca.archive.org/0/items/x/y.mp3",
            "https://IA801234.us.Archive.org/0/items/x/y.mp3",
            "https://incompetech.com/a.json",
            "https://commons.wikimedia.org/w/api.php?action=query",
            "https://upload.wikimedia.org/x.mp3",
            "https://archive.org:443/x",
        ] {
            assert!(allows(address), "{address}");
        }
        for address in [
            "http://archive.org/x",
            "https://example.com/x",
            "https://notarchive.org/x",
            "https://archive.org.example.com/x",
            "https://archive.org@example.com/x",
            "https://user:word@archive.org/x",
            "https://archive.org:8443/x",
            "https://www.incompetech.com/x",
            "http://127.0.0.1/x",
            "file:///C:/x",
            "/x",
        ] {
            assert!(!allows(address), "{address}");
        }
    }

    #[test]
    fn a_video_s_sound_comes_from_youtube_s_file_servers_only() {
        let allows =
            |address: &str| AllowedHosts::VideoFileServers.allow(&address.parse::<Uri>().unwrap());
        assert!(allows(
            "https://rr5---sn-cv0tb0xn-jqby.googlevideo.com/videoplayback?itag=140"
        ));
        for address in [
            "http://rr5---sn-x.googlevideo.com/videoplayback",
            "https://googlevideo.com.example.com/x",
            "https://notgooglevideo.com/x",
            "https://rr5.googlevideo.com@example.com/x",
            "https://rr5.googlevideo.com:8443/x",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://archive.org/x",
        ] {
            assert!(!allows(address), "{address}");
        }
    }

    #[test]
    fn a_range_names_its_first_and_its_last_byte() {
        let header = |range: ByteRange| range.header();
        assert_eq!(header(ByteRange::Whole), None);
        assert_eq!(header(ByteRange::From(0)), None);
        assert_eq!(header(ByteRange::From(7)).as_deref(), Some("bytes=7-"));
        assert_eq!(header(ByteRange::First(9)).as_deref(), Some("bytes=0-8"));
        let first_nine = ByteRange::Between { first: 0, last: 8 };
        assert_eq!(header(first_nine).as_deref(), Some("bytes=0-8"));
    }

    #[test]
    fn a_redirection_is_read_from_the_site_it_comes_from() {
        let from: Uri = "https://archive.org/download/a/b.mp3".parse().unwrap();
        let to = |location: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::LOCATION, location.parse().unwrap());
            redirection(&from, &headers).map(|address| address.to_string())
        };
        assert_eq!(
            to("https://ia1.us.archive.org/b.mp3").unwrap(),
            "https://ia1.us.archive.org/b.mp3"
        );
        assert_eq!(to("/other").unwrap(), "https://archive.org/other");
        assert_eq!(to("//example.com/x").unwrap(), "https://example.com/x");
        assert!(redirection(&from, &HeaderMap::new()).is_err());
    }

    #[test]
    fn content_ranges_say_where_a_part_starts() {
        assert_eq!(read_content_range("bytes 10-19/200"), Some((10, Some(200))));
        assert_eq!(read_content_range("bytes 0-9/*"), Some((0, None)));
        assert_eq!(read_content_range("bytes */200"), None);
        assert_eq!(read_content_range("10-19/200"), None);
    }

    #[test]
    fn a_busy_site_is_left_alone_longer_each_time() {
        let rests = SiteRests::default();
        assert!(rests.check("a").is_ok());
        rests.start("a", None);
        assert!(matches!(rests.check("a"), Err(WebError::Busy(_))));
        assert!(rests.check("b").is_ok());
        assert_eq!(rests.lock()["a"].length, SHORTEST_REST);
        rests.start("a", None);
        assert_eq!(rests.lock()["a"].length, SHORTEST_REST * 2);
        for _ in 0..10 {
            rests.start("a", None);
        }
        assert_eq!(rests.lock()["a"].length, LONGEST_REST);
        rests.start("a", Some(Duration::ZERO));
        assert!(rests.check("a").is_ok());
        rests.start("a", None);
        rests.forget("a");
        assert!(rests.check("a").is_ok());
    }
}

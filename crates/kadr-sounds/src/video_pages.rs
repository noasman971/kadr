//! Fetching the sound of a video whose page the app itself reads.
//!
//! A phone runs no program that was downloaded, so it cannot use yt-dlp. A
//! library inside the app reads the video's page instead, and tells through
//! [`VideoPageReader`] what the video is and where its sounds are. The rest is
//! here: refuse lives and very long videos, choose one of the sounds, receive it.
//!
//! The sound comes from YouTube's file servers, piece by piece: asked for more
//! than about 10 MB at once, they send it at the pace it is listened to. A
//! connection that is cut goes on from there. An address that is refused has the
//! page read again: YouTube refuses about one address in three that it has just
//! given, and gives each for one network only, while a phone changes networks.

use std::fs::{self, File};
use std::io::{Seek, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::download::{SoundFetchError, SoundProgress};
use crate::video_link::{VideoFacts, VideoLink};
use crate::video_sound::{LONGEST_VIDEO, ReceivedVideoSound, VideoSoundError, VideoSoundStep};
use crate::web::{AllowedHosts, ByteRange, Patience, WebClient};

/// How long a page may take to be read: several requests, one after the other.
const LONGEST_READING: Duration = Duration::from_secs(90);
/// How many times the page is read when its sound is refused. Measured on
/// 2026-12-28: YouTube, trying something out on some of the visits, refused the
/// address it had just given in 5 visits of 14, and each visit is drawn anew.
const MOST_READINGS_FOR_A_SOUND: u32 = 5;
/// How many times a page that is not understood is read: the next answer is
/// probably the same.
const MOST_READINGS_OF_AN_ODD_PAGE: u32 = 2;
/// How often a wait looks whether the sound is still wanted.
const STOP_CHECK_INTERVAL: Duration = Duration::from_millis(100);
/// The largest file accepted: two hours of the best sound have 150 MB.
const LARGEST_SOUND_IN_BYTES: u64 = 300 * 1024 * 1024;
/// How much of a sound is asked at once. Measured on a sound of 14 MB: 10 MB
/// came at 6 MB per second, all of it at 31 kB.
const PIECE_IN_BYTES: u64 = 8 * 1024 * 1024;
/// How many times in a row a download may be cut without a new byte.
const MOST_CUTS_IN_A_ROW: u32 = 5;
/// How long to wait after a first cut, twice as long after each other one: a
/// phone that changes networks has none for a few seconds.
const REST_AFTER_A_CUT: Duration = Duration::from_secs(1);

/// Reads the page of a video, for an app that has its own way to.
pub trait VideoPageReader: Send + Sync {
    /// Reads the page of `link` and sends what it holds to `answer`, once. May
    /// return before that. An answer that does not come is given up after a
    /// while, and one that is not wanted any more is dropped.
    fn read_page(&self, link: &VideoLink, answer: Sender<Result<VideoPage, VideoSoundError>>);
}

/// What a video's page holds.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoPage {
    /// The video's title.
    pub title: String,
    /// The channel that published it.
    pub author: String,
    /// How long it lasts; zero when the page does not say.
    pub duration_in_seconds: f64,
    /// Its licence in YouTube's words.
    pub licence: String,
    /// Whether it is being filmed now.
    pub is_live: bool,
    /// Its sounds that are whole files, in several forms and languages.
    pub sounds: Vec<VideoPageSound>,
}

/// One of the sounds of a video.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoPageSound {
    /// Where it is, for a few hours.
    pub address: String,
    /// Whether it is AAC in an MP4 file; Opus in a WebM file otherwise.
    pub is_aac: bool,
    /// Its bit rate, to tell the best.
    pub bit_rate: i64,
    /// How many channels it has; zero when the page does not say.
    pub channel_count: u32,
    /// Whether it is the video's own, not dubbed nor described.
    pub is_original: bool,
}

impl VideoPage {
    fn check(&self) -> Result<(), VideoSoundError> {
        if self.is_live {
            return Err(VideoSoundError::Live);
        }
        if self.duration_in_seconds > LONGEST_VIDEO.as_secs_f64() {
            return Err(VideoSoundError::TooLong);
        }
        Ok(())
    }

    fn facts(&self) -> VideoFacts {
        VideoFacts {
            title: self.title.clone(),
            author: self.author.clone(),
            duration_in_seconds: Some(self.duration_in_seconds).filter(|length| *length > 0.0),
            licence: self.licence.clone(),
        }
    }

    /// The video's own sound before a dubbed one, two channels before more, AAC
    /// before Opus, then the best: what yt-dlp is asked on a computer.
    fn best_sound(&self) -> Option<&VideoPageSound> {
        const MOST_CHANNELS: u32 = 2;
        self.sounds.iter().max_by_key(|sound| {
            (
                sound.is_original,
                sound.channel_count <= MOST_CHANNELS,
                sound.is_aac,
                sound.bit_rate,
            )
        })
    }
}

impl VideoPageSound {
    fn file_name(&self) -> &'static str {
        if self.is_aac {
            "sound.m4a"
        } else {
            "sound.webm"
        }
    }
}

/// Fetches the sounds of the videos whose pages a [`VideoPageReader`] reads.
pub struct VideoPages {
    reader: Arc<dyn VideoPageReader>,
    web: WebClient,
    piece_in_bytes: u64,
    rest_after_a_cut: Duration,
}

impl VideoPages {
    /// Receives the sounds from YouTube's file servers, and from nowhere else.
    pub fn new(reader: Arc<dyn VideoPageReader>) -> Self {
        Self {
            reader,
            web: WebClient::new(AllowedHosts::VideoFileServers, Patience::USUAL).without_rests(),
            piece_in_bytes: PIECE_IN_BYTES,
            rest_after_a_cut: REST_AFTER_A_CUT,
        }
    }

    /// Receives them from a server of this computer, `piece_in_bytes` at a time,
    /// for tests.
    pub fn on_local_server(
        reader: Arc<dyn VideoPageReader>,
        port: u16,
        piece_in_bytes: u64,
    ) -> Self {
        let hosts = AllowedHosts::ThisComputer { port };
        Self {
            reader,
            web: WebClient::new(hosts, Patience::USUAL).without_rests(),
            piece_in_bytes,
            rest_after_a_cut: Duration::from_millis(5),
        }
    }

    /// Fetches the sound of the video of `link` into `folder`, an empty folder
    /// that the caller removes.
    ///
    /// # Errors
    ///
    /// See [`VideoSoundError`].
    pub fn fetch_sound(
        &self,
        link: &VideoLink,
        folder: &Path,
        wanted: &dyn Fn() -> bool,
        on_step: &mut dyn FnMut(VideoSoundStep),
    ) -> Result<ReceivedVideoSound, VideoSoundError> {
        fs::create_dir_all(folder)?;
        let mut readings = 1;
        loop {
            match self.fetch_once(link, folder, wanted, on_step) {
                Ok(received) => return Ok(received),
                Err(failure) if readings < failure.most_readings() => readings += 1,
                Err(failure) => return Err(failure.into()),
            }
        }
    }

    fn fetch_once(
        &self,
        link: &VideoLink,
        folder: &Path,
        wanted: &dyn Fn() -> bool,
        on_step: &mut dyn FnMut(VideoSoundStep),
    ) -> Result<ReceivedVideoSound, FailedVisit> {
        let page = self.read_page(link, wanted)?;
        page.check()?;
        let sound = page.best_sound().ok_or_else(|| {
            VideoSoundError::NotUnderstood("the page gives no sound that is a file".to_string())
        })?;
        let facts = page.facts();
        on_step(VideoSoundStep::Found(facts.clone()));
        let file = folder.join(sound.file_name());
        self.receive(sound, &file, wanted, &mut |progress| {
            on_step(VideoSoundStep::Received(progress));
        })?;
        Ok(ReceivedVideoSound {
            sound: link.sound(&facts),
            file,
        })
    }

    fn read_page(
        &self,
        link: &VideoLink,
        wanted: &dyn Fn() -> bool,
    ) -> Result<VideoPage, VideoSoundError> {
        let (sender, answer) = mpsc::channel();
        self.reader.read_page(link, sender);
        let start = Instant::now();
        loop {
            if !wanted() {
                return Err(VideoSoundError::Stopped);
            }
            match answer.recv_timeout(STOP_CHECK_INTERVAL) {
                Ok(page) => return page,
                Err(RecvTimeoutError::Timeout) if start.elapsed() < LONGEST_READING => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err(VideoSoundError::Busy(
                        "the page takes too long to be read".to_string(),
                    ));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(VideoSoundError::NotUnderstood(
                        "the page's reader ended without an answer".to_string(),
                    ));
                }
            }
        }
    }

    /// Receives `sound` into the file `path`, one piece after the other, going on
    /// from where it was cut.
    fn receive(
        &self,
        sound: &VideoPageSound,
        path: &Path,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<(), SoundFetchError> {
        let mut part = Part {
            file: File::create(path)?,
            length: 0,
        };
        let mut cuts = 0;
        loop {
            let length_before = part.length;
            let error = match self.go_on(sound, &mut part, wanted, on_progress) {
                Ok(Received::Everything) => return Ok(part.file.sync_all()?),
                Ok(Received::OnePiece) => {
                    cuts = 0;
                    continue;
                }
                Err(error) => error,
            };
            if part.length > length_before {
                cuts = 0;
            }
            // Before the first byte, a site that is busy or out of reach is told
            // at once.
            let may_pass = match &error {
                SoundFetchError::Interrupted(_) => true,
                SoundFetchError::Offline(_) | SoundFetchError::Busy(_) => part.length > 0,
                _ => false,
            };
            if !may_pass || cuts == MOST_CUTS_IN_A_ROW {
                return Err(error);
            }
            rest(self.rest_after_a_cut * 2_u32.pow(cuts), wanted)?;
            cuts += 1;
        }
    }

    /// Asks for the next piece `part` lacks.
    fn go_on(
        &self,
        sound: &VideoPageSound,
        part: &mut Part,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<Received, SoundFetchError> {
        let end_of_piece = part.length + self.piece_in_bytes;
        let range = ByteRange::Between {
            first: part.length,
            last: end_of_piece - 1,
        };
        let mut answer = self.web.ask(&sound.address, range, wanted)?;
        if !answer.head.content_type.starts_with("audio/") {
            return Err(SoundFetchError::Refused(format!(
                "YouTube gives \"{}\" instead of a sound",
                answer.head.content_type
            )));
        }
        match answer.head.starts_at_byte {
            start if start == part.length => {}
            0 => part.empty()?,
            _ => {
                return Err(SoundFetchError::Refused(
                    "YouTube gives another part of the sound".to_string(),
                ));
            }
        }
        let total_bytes = answer.head.file_size_in_bytes;
        let most_bytes = total_bytes.unwrap_or(LARGEST_SOUND_IN_BYTES);
        if most_bytes > LARGEST_SOUND_IN_BYTES {
            return Err(too_large());
        }
        while let Some(piece) = answer.next_piece(wanted)? {
            part.length += piece.len() as u64;
            if part.length > most_bytes {
                return Err(too_large());
            }
            part.file.write_all(&piece)?;
            on_progress(SoundProgress {
                received_bytes: part.length,
                total_bytes,
            });
        }
        match total_bytes {
            _ if part.length == 0 => Err(cut()),
            Some(total) if part.length >= total => Ok(Received::Everything),
            _ if part.length == end_of_piece => Ok(Received::OnePiece),
            // The end of an answer is all there is to tell the end of the sound.
            None => Ok(Received::Everything),
            Some(_) => Err(cut()),
        }
    }
}

/// Why one visit of the page gave no sound.
enum FailedVisit {
    /// The page was not read, or has no sound that can be received.
    Page(VideoSoundError),
    /// The page was read, and its sound did not come.
    Sound(SoundFetchError),
}

impl FailedVisit {
    /// How many times the page may be read in all when this is what happens.
    fn most_readings(&self) -> u32 {
        match self {
            Self::Sound(SoundFetchError::Refused(_)) => MOST_READINGS_FOR_A_SOUND,
            Self::Page(VideoSoundError::NotUnderstood(_)) => MOST_READINGS_OF_AN_ODD_PAGE,
            _ => 1,
        }
    }
}

impl From<VideoSoundError> for FailedVisit {
    fn from(error: VideoSoundError) -> Self {
        Self::Page(error)
    }
}

impl From<SoundFetchError> for FailedVisit {
    fn from(error: SoundFetchError) -> Self {
        Self::Sound(error)
    }
}

impl From<FailedVisit> for VideoSoundError {
    fn from(failure: FailedVisit) -> Self {
        match failure {
            FailedVisit::Page(error) => error,
            FailedVisit::Sound(error) => error.into(),
        }
    }
}

/// How far an answer went.
enum Received {
    /// To the end of the piece that was asked: there is more.
    OnePiece,
    /// To the end of the sound.
    Everything,
}

/// What was received of a sound, open at its end.
struct Part {
    file: File,
    length: u64,
}

impl Part {
    fn empty(&mut self) -> Result<(), SoundFetchError> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.length = 0;
        Ok(())
    }
}

fn cut() -> SoundFetchError {
    SoundFetchError::Interrupted("the sound was cut".to_string())
}

fn too_large() -> SoundFetchError {
    SoundFetchError::Refused("the sound is too large".to_string())
}

/// Waits for `length`, unless nobody wants the sound any more.
fn rest(length: Duration, wanted: &dyn Fn() -> bool) -> Result<(), SoundFetchError> {
    let start = Instant::now();
    loop {
        if !wanted() {
            return Err(SoundFetchError::Stopped);
        }
        let left = length.saturating_sub(start.elapsed());
        if left.is_zero() {
            return Ok(());
        }
        thread::sleep(left.min(STOP_CHECK_INTERVAL));
    }
}

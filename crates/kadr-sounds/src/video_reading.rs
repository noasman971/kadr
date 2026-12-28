//! Fetching the sound of a video with yt-dlp.
//!
//! yt-dlp runs once: it tells what the video is, then receives its sound, in the
//! form YouTube keeps it (AAC in general). Lives and very long videos are refused
//! as soon as it has told, before anything is received.
//!
//! It is run without the user's own settings, plugins or cookies, in a folder
//! made for it, and is only given an address written by [`VideoLink`]. It is
//! asked to do without QuickJS-ng first: that is several times quicker, and
//! enough most of the time. What it cannot read so is tried again with it.
//!
//! Stopping kills the program with the one it starts (its Windows and macOS
//! files unpack themselves, then run what they held).

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::download::SoundProgress;
use crate::found_sound::FoundSound;
use crate::video_link::{VideoFacts, VideoLink};
use crate::video_tool::VideoTool;

/// A longer video is refused: its sound would take minutes to turn into MP3.
pub const LONGEST_VIDEO: Duration = Duration::from_secs(2 * 3600);
/// Its best sound of two channels, AAC first: every version of FFmpeg reads it.
const WANTED_SOUND: &str =
    "bestaudio[ext=m4a][audio_channels<=2]/bestaudio[audio_channels<=2]/bestaudio/best";
/// What the lines Kadr reads start with.
const FACTS_MARK: &str = "KADR-VIDEO ";
const PROGRESS_MARK: &str = "KADR-PROGRESS ";
const ERROR_MARK: &str = "ERROR:";
/// The name given to the file received; its extension is the sound's.
const SOUND_FILE_STEM: &str = "sound";
/// Where the program puts what it unpacks, inside the folder made for it.
const TEMPORARY_FOLDER_NAME: &str = "tmp";
/// How often a wait looks whether the sound is still wanted.
const STOP_CHECK_INTERVAL: Duration = Duration::from_millis(100);
/// A program that says nothing for this long will say nothing more. It starts in
/// a few seconds, in half a minute on a very busy computer.
const LONGEST_SILENCE: Duration = Duration::from_secs(120);
/// How long a program just downloaded may be held by an antivirus.
const LONGEST_HOLD: Duration = Duration::from_secs(5);
/// Keeps Windows from opening a console.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Why a video's sound could not be fetched. The texts are yt-dlp's, in English.
#[derive(Debug, thiserror::Error)]
pub enum VideoSoundError {
    /// The computer has no connection.
    #[error("no connection: {0}")]
    Offline(String),
    /// YouTube refuses to answer for a while, or answers too slowly.
    #[error("{0}")]
    Busy(String),
    /// The video is private, deleted, or limited to some ages or countries.
    #[error("{0}")]
    Unavailable(String),
    /// The video is a live, or has not started.
    #[error("the video is a live, or has not started")]
    Live,
    /// The video lasts more than [`LONGEST_VIDEO`].
    #[error("the video lasts more than two hours")]
    TooLong,
    /// yt-dlp did not manage: YouTube's pages probably changed.
    #[error("{0}")]
    NotUnderstood(String),
    /// yt-dlp could not be started: gone, or blocked.
    #[error("yt-dlp could not be started: {0}")]
    ProgramRefused(String),
    /// Nobody wants it any more.
    #[error("stopped")]
    Stopped,
    /// A file could not be written.
    #[error("{0}")]
    File(#[from] io::Error),
}

/// What is told while a video's sound is fetched.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoSoundStep {
    /// What the video is.
    Found(VideoFacts),
    /// How much of its sound is there.
    Received(SoundProgress),
}

/// The sound of a video, as YouTube keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct ReceivedVideoSound {
    /// What it is, to name and credit it.
    pub sound: FoundSound,
    /// Its file, inside the folder given.
    pub file: PathBuf,
}

impl VideoTool {
    /// Fetches the sound of the video of `link` into `folder`, an empty folder
    /// that the caller removes. The programs must be installed.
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
        fs::create_dir_all(folder.join(TEMPORARY_FOLDER_NAME))?;
        match self.fetch_once(link, folder, Engine::None, wanted, on_step) {
            Err(VideoSoundError::NotUnderstood(_)) => {
                // It would go on from what the first run left, in another form.
                for path in sound_files(folder) {
                    fs::remove_file(path)?;
                }
                self.fetch_once(link, folder, Engine::QuickJs, wanted, on_step)
            }
            result => result,
        }
    }

    fn fetch_once(
        &self,
        link: &VideoLink,
        folder: &Path,
        engine: Engine,
        wanted: &dyn Fn() -> bool,
        on_step: &mut dyn FnMut(VideoSoundStep),
    ) -> Result<ReceivedVideoSound, VideoSoundError> {
        let _as_it_is = self.keep_while_running();
        let mut program = RunningProgram::start(self.command(link, folder, engine), wanted)?;
        let mut facts = None;
        let mut error = String::new();
        // What it says otherwise tells why, when it ends without an error of its
        // own: it was stopped by the system, or its file is damaged.
        let mut last_words = String::new();
        while let Some(line) = program.next_line(wanted)? {
            if let Some(json) = line.strip_prefix(FACTS_MARK) {
                let told: ToldVideo = serde_json::from_str(json)
                    .map_err(|error| VideoSoundError::NotUnderstood(error.to_string()))?;
                told.check()?;
                let told = told.into_facts();
                on_step(VideoSoundStep::Found(told.clone()));
                facts = Some(told);
            } else if let Some(json) = line.strip_prefix(PROGRESS_MARK) {
                // A line Kadr cannot read only leaves the progress where it is.
                if let Ok(progress) = serde_json::from_str::<ToldProgress>(json) {
                    on_step(VideoSoundStep::Received(progress.into()));
                }
            } else if line.starts_with(ERROR_MARK) {
                error = line;
            } else if !line.trim().is_empty() {
                last_words = line;
            }
        }
        let status = program.wait()?;
        match (status.success(), facts, received_file(folder)) {
            (true, Some(facts), Some(file)) => Ok(ReceivedVideoSound {
                sound: link.sound(&facts),
                file,
            }),
            _ if error.is_empty() => Err(VideoSoundError::NotUnderstood(format!(
                "yt-dlp ended without an error of its own ({status}): {last_words}"
            ))),
            _ => Err(meaning_of(&error)),
        }
    }

    fn command(&self, link: &VideoLink, folder: &Path, engine: Engine) -> Command {
        let mut command = Command::new(self.reader_path());
        command
            // Nothing of the user's own yt-dlp, if there is one.
            .args(["--ignore-config", "--no-plugin-dirs"])
            .args(["--color", "never", "--no-warnings"])
            .args(["--no-playlist", "--no-mtime"])
            // Its repairs need another program; Kadr reads the file as it is.
            .args(["--fixup", "never"])
            .args(["--socket-timeout", "15", "--retries", "3"])
            .arg("--cache-dir")
            .arg(self.cache_path())
            .args(["--format", WANTED_SOUND])
            .arg("--no-simulate")
            .args([
                "--print",
                &format!(
                    "before_dl:{FACTS_MARK}%(.{{title,channel,uploader,duration,license,live_status}})j"
                ),
            ])
            .args(["--progress", "--newline", "--progress-template"])
            .arg(format!(
                "download:{PROGRESS_MARK}%(progress.{{downloaded_bytes,total_bytes,total_bytes_estimate}})j"
            ))
            .args(["--output", &format!("{SOUND_FILE_STEM}.%(ext)s")]);
        command.arg("--no-js-runtimes");
        if engine == Engine::QuickJs {
            let mut runtime = OsStr::new("quickjs:").to_os_string();
            runtime.push(self.engine_path());
            command.arg("--js-runtimes").arg(runtime);
        }
        command.arg("--").arg(link.page_url());
        let temporary = folder.join(TEMPORARY_FOLDER_NAME);
        command
            // The names above are inside it: a "%" in its path means nothing.
            .current_dir(folder)
            // What the program unpacks goes away with the folder, even when it
            // was stopped before cleaning up.
            .env("TMP", &temporary)
            .env("TEMP", &temporary)
            .env("TMPDIR", &temporary)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

/// Whether QuickJS-ng is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Engine {
    None,
    QuickJs,
}

/// What yt-dlp tells of a video. Every field may be missing or `null`.
#[derive(Debug, Deserialize)]
struct ToldVideo {
    title: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    duration: Option<f64>,
    license: Option<String>,
    live_status: Option<String>,
}

impl ToldVideo {
    /// Refuses what Kadr does not fetch.
    fn check(&self) -> Result<(), VideoSoundError> {
        if matches!(
            self.live_status.as_deref(),
            Some("is_live" | "is_upcoming" | "post_live")
        ) {
            return Err(VideoSoundError::Live);
        }
        if self
            .duration
            .is_some_and(|seconds| seconds > LONGEST_VIDEO.as_secs_f64())
        {
            return Err(VideoSoundError::TooLong);
        }
        Ok(())
    }

    fn into_facts(self) -> VideoFacts {
        VideoFacts {
            title: self.title.unwrap_or_default(),
            author: self.channel.or(self.uploader).unwrap_or_default(),
            duration_in_seconds: self.duration,
            licence: self.license.unwrap_or_default(),
        }
    }
}

/// How far yt-dlp is, in bytes; the estimate is a fraction.
#[derive(Debug, Deserialize)]
struct ToldProgress {
    downloaded_bytes: Option<f64>,
    total_bytes: Option<f64>,
    total_bytes_estimate: Option<f64>,
}

impl From<ToldProgress> for SoundProgress {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn from(told: ToldProgress) -> Self {
        let whole = |bytes: f64| bytes.max(0.0) as u64;
        Self {
            received_bytes: whole(told.downloaded_bytes.unwrap_or(0.0)),
            total_bytes: told.total_bytes.or(told.total_bytes_estimate).map(whole),
        }
    }
}

/// The file yt-dlp made in `folder`, whatever its extension.
fn received_file(folder: &Path) -> Option<PathBuf> {
    sound_files(folder).into_iter().find(|path| {
        path.extension()
            .is_some_and(|extension| extension != "part" && extension != "ytdl")
    })
}

/// The sound yt-dlp made in `folder`, or what it has of it.
fn sound_files(folder: &Path) -> Vec<PathBuf> {
    let is_sound = |path: &PathBuf| {
        path.is_file()
            && path
                .file_name()
                .and_then(OsStr::to_str)
                .and_then(|name| name.split('.').next())
                == Some(SOUND_FILE_STEM)
    };
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(is_sound)
        .collect()
}

/// What an error of yt-dlp means for the user.
fn meaning_of(error: &str) -> VideoSoundError {
    let lower = error.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let message = || error.trim_start_matches(ERROR_MARK).trim().to_string();
    if says(&[
        "getaddrinfo failed",
        "failed to resolve",
        "name or service not known",
        "nodename nor servname",
        "temporary failure in name resolution",
        "network is unreachable",
        "no route to host",
        "failed to establish a new connection",
    ]) {
        VideoSoundError::Offline(message())
    } else if says(&[
        "not a bot",
        "http error 429",
        "too many requests",
        "timed out",
    ]) {
        VideoSoundError::Busy(message())
    } else if says(&["live event will begin", "premieres in", "live stream"]) {
        VideoSoundError::Live
    } else if says(&[
        "private video",
        "video unavailable",
        "video is unavailable",
        "video is not available",
        "has been removed",
        "no longer available",
        "account associated with this video has been terminated",
        "members-only",
        "join this channel",
        "confirm your age",
        "inappropriate for some users",
        "in your country",
        "requires payment",
    ]) {
        VideoSoundError::Unavailable(message())
    } else if says(&["no space left", "not enough space on the disk"]) {
        VideoSoundError::File(io::Error::new(io::ErrorKind::StorageFull, message()))
    } else {
        VideoSoundError::NotUnderstood(message())
    }
}

/// A program running, whose lines are read as they come. Dropped before its end,
/// it is killed.
struct RunningProgram {
    child: Child,
    lines: Receiver<String>,
    last_line_at: Instant,
}

impl RunningProgram {
    fn start(mut command: Command, wanted: &dyn Fn() -> bool) -> Result<Self, VideoSoundError> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // A group of its own, to stop what it starts with it.
            command.process_group(0);
        }
        let first_try = Instant::now();
        let mut child = loop {
            if !wanted() {
                return Err(VideoSoundError::Stopped);
            }
            match command.spawn() {
                Ok(child) => break child,
                Err(error) if is_held(&error) && first_try.elapsed() < LONGEST_HOLD => {
                    thread::sleep(STOP_CHECK_INTERVAL);
                }
                Err(error) => return Err(VideoSoundError::ProgramRefused(error.to_string())),
            }
        };
        let (sender, lines) = mpsc::channel();
        if let Some(output) = child.stdout.take() {
            read_lines(output, sender.clone());
        }
        if let Some(errors) = child.stderr.take() {
            read_lines(errors, sender);
        }
        Ok(Self {
            child,
            lines,
            last_line_at: Instant::now(),
        })
    }

    /// The next line it says, `None` once it says nothing more.
    fn next_line(&mut self, wanted: &dyn Fn() -> bool) -> Result<Option<String>, VideoSoundError> {
        loop {
            if !wanted() {
                return Err(VideoSoundError::Stopped);
            }
            match self.lines.recv_timeout(STOP_CHECK_INTERVAL) {
                Ok(line) => {
                    self.last_line_at = Instant::now();
                    return Ok(Some(line));
                }
                Err(RecvTimeoutError::Timeout) if self.last_line_at.elapsed() < LONGEST_SILENCE => {
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(VideoSoundError::Busy(
                        "nothing came for two minutes".to_string(),
                    ));
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
    }

    fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait()
    }
}

impl Drop for RunningProgram {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        kill_with_what_it_started(&self.child);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether a program cannot start yet, though it is there: an antivirus looks at
/// it, or its file was just written.
fn is_held(error: &io::Error) -> bool {
    /// Windows' "used by another process".
    const SHARING_VIOLATION: i32 = 32;
    error.kind() == io::ErrorKind::ExecutableFileBusy
        || (cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION))
}

#[cfg(windows)]
fn kill_with_what_it_started(child: &Child) {
    use std::os::windows::process::CommandExt;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let _ = Command::new(Path::new(&system).join("System32").join("taskkill.exe"))
        .args(["/F", "/T", "/PID", &child.id().to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(windows))]
fn kill_with_what_it_started(child: &Child) {
    // The group has the number of the program it was made for.
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Sends the lines of `output` as they come, until its end or until nobody
/// listens. A line that is not UTF-8 keeps what can be read of it.
fn read_lines(output: impl Read + Send + 'static, sender: Sender<String>) {
    thread::spawn(move || {
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        while output
            .read_until(b'\n', &mut line)
            .is_ok_and(|count| count > 0)
        {
            let text = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            if sender.send(text).is_err() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name_of(error: &VideoSoundError) -> &'static str {
        match error {
            VideoSoundError::Offline(_) => "offline",
            VideoSoundError::Busy(_) => "busy",
            VideoSoundError::Unavailable(_) => "unavailable",
            VideoSoundError::Live => "live",
            VideoSoundError::File(_) => "file",
            VideoSoundError::NotUnderstood(_) => "not understood",
            _ => "another",
        }
    }

    #[test]
    fn an_error_of_yt_dlp_says_what_the_user_can_do() {
        for (error, meaning) in [
            ("This video is unavailable", "unavailable"),
            (
                "Private video. Sign in if you've been granted access",
                "unavailable",
            ),
            (
                "Sign in to confirm your age. This video may be inappropriate for some users.",
                "unavailable",
            ),
            ("Sign in to confirm you're not a bot.", "busy"),
            ("This live event will begin in 3 hours.", "live"),
            (
                "Unable to download API page: [Errno 11001] getaddrinfo failed",
                "offline",
            ),
            (
                "unable to write data: [Errno 28] No space left on device",
                "file",
            ),
            ("Requested format is not available.", "not understood"),
        ] {
            let error = format!("ERROR: [youtube] aaaaaaaaaaa: {error}");
            assert_eq!(name_of(&meaning_of(&error)), meaning, "{error}");
        }
        assert_eq!(
            meaning_of("ERROR: [youtube] a: Oops").to_string(),
            "[youtube] a: Oops"
        );
    }

    #[test]
    fn a_progress_without_a_length_takes_the_estimate() {
        let read = |json: &str| -> SoundProgress {
            serde_json::from_str::<ToldProgress>(json).unwrap().into()
        };
        assert_eq!(
            read(r#"{"downloaded_bytes": 1024, "total_bytes": 2048}"#),
            SoundProgress {
                received_bytes: 1024,
                total_bytes: Some(2048)
            }
        );
        assert_eq!(
            read(r#"{"downloaded_bytes": 10, "total_bytes": null, "total_bytes_estimate": 99.5}"#),
            SoundProgress {
                received_bytes: 10,
                total_bytes: Some(99)
            }
        );
        assert_eq!(read("{}").total_bytes, None);
    }
}

//! Where recognition models are kept, and their download.
//!
//! Models are per computer, outside projects: the desktop app and `kadr-mcp`
//! share them. A download is written to `<file>.part` next to the model, its
//! length and SHA-256 are checked against [`SpeechModel`]'s catalogue, and only
//! then is it renamed: a cut download, or a file that changed on the server, is
//! never loaded.
//!
//! A download stopped (by the user, or because the project it was for was
//! closed) or cut by the network keeps its `.part` file: a model is the same
//! for every project, and weighs up to 574 MB. The next download of that model
//! hashes what was kept and asks the server for the rest (an HTTP `Range`
//! request), or starts again when the server sends the whole file. A `.part`
//! file that turns out not to be the model (longer, or another checksum) is
//! deleted, and so is one that no download will continue
//! ([`SpeechModelStore::remove_leftover_downloads`]): its model is in place
//! (put there by another program, or by hand), or nothing wrote to it for a
//! month (the user chose another model).
//!
//! One download of a model at a time writes its `.part` file: it holds a lock
//! on `<file>.lock`, which the system releases if Kadr is killed. The desktop
//! app may download a model for its dialog and for Claude, and `kadr-mcp` in
//! another process. A download stopped while it waits for the server's answer
//! lets go of it at once, one stopped while it receives the file once its
//! next piece arrives. A download that finds the lock taken waits a few
//! seconds, then answers [`SpeechModelError::BeingDownloaded`]. The lock file
//! stays: deleting it could let two downloads hold two different locks.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

use crate::models::SpeechModel;

/// Environment variable naming the model folder, instead of the system's place.
pub const SPEECH_MODELS_FOLDER_VARIABLE: &str = "KADR_SPEECH_MODELS_FOLDER";

/// The folder's name inside the system's application data folder.
const MODELS_FOLDER_NAME: &str = "speech-models";

/// How long connecting, then waiting for the answer, may take.
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);

/// How much of the file is read between two progress reports.
const DOWNLOAD_CHUNK_IN_BYTES: usize = 256 * 1024;

/// How long a download waits for another download of the same model to let
/// go of its file: a stopped one lets go at once while it waits for the
/// server's answer, and once its next piece arrives while it receives the file.
const DOWNLOAD_LOCK_WAIT: Duration = Duration::from_secs(5);

/// How often a waiting download tries the lock again.
const DOWNLOAD_LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// How often a download waiting for the server's answer asks whether it is
/// still wanted.
const STOP_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// A `.part` file of the kind Kadr wrote before downloads could be continued,
/// one per download (`<file>.<process>-<counter>.part`), that nothing has
/// written to for this long belongs to no running download (one writes every
/// 256 KB): it was left by a Kadr that was closed or killed, and is deleted.
const ABANDONED_PARTIAL_FILE_AGE: Duration = Duration::from_secs(10 * 60);

/// A `.part` file a stopped download kept, that nothing has written to for
/// this long, is deleted: the user stopped that download and chose another
/// model, or never transcribed again. Up to 574 MB are not kept for ever, and
/// a month leaves time to come back to it.
const KEPT_PARTIAL_FILE_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// HTTP's answer to a range past the end of the file.
const RANGE_NOT_SATISFIABLE: u16 = 416;

/// Why a model could not be found or downloaded.
#[derive(Debug, thiserror::Error)]
pub enum SpeechModelError {
    /// The system gives no place for application data.
    #[error(
        "this computer has no folder for application data: set {SPEECH_MODELS_FOLDER_VARIABLE} to the folder for speech models"
    )]
    NoModelFolder,
    /// A file of the model folder could not be written or read.
    #[error("could not write \"{path}\": {source}")]
    File {
        /// The file.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: io::Error,
    },
    /// The server could not be reached, or refused.
    #[error("could not download {url}: {message}")]
    Download {
        /// The address.
        url: String,
        /// What went wrong.
        message: String,
    },
    /// Another download of the same model is writing its file, in this
    /// program or another Kadr program, or one stopped a moment ago has not
    /// let go of it yet (its connection is waiting for the next piece).
    #[error(
        "the speech model \"{file_name}\" is already being downloaded (for Claude, in the app, or by another Kadr program), or a download stopped a moment ago has not let go of it yet: try again in a moment, or once that download has finished"
    )]
    BeingDownloaded {
        /// The model's file.
        file_name: String,
    },
    /// The file received is not as long as the catalogue says.
    #[error(
        "the downloaded model has {received_bytes} bytes instead of {expected_bytes}: the file changed, nothing was kept"
    )]
    WrongSize {
        /// What the catalogue says.
        expected_bytes: u64,
        /// What was received.
        received_bytes: u64,
    },
    /// The file received is not the one the catalogue describes.
    #[error(
        "the downloaded model is not the expected file (SHA-256 {received_sha256} instead of {expected_sha256}), nothing was kept"
    )]
    WrongChecksum {
        /// What the catalogue says.
        expected_sha256: String,
        /// What was received.
        received_sha256: String,
    },
}

/// How far a download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Bytes received so far, by this download and the ones it continues.
    pub received_bytes: u64,
    /// The file's length.
    pub total_bytes: u64,
}

impl DownloadProgress {
    /// The fraction received, from 0 to 1.
    pub fn fraction(self) -> f64 {
        if self.total_bytes == 0 {
            return 1.0;
        }
        self.received_bytes as f64 / self.total_bytes as f64
    }
}

/// The folder holding the downloaded models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechModelStore {
    folder: PathBuf,
}

impl SpeechModelStore {
    /// A store in `folder` (created when a model is downloaded).
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// The store every Kadr program on this computer uses:
    /// [`SPEECH_MODELS_FOLDER_VARIABLE`] if set, otherwise
    /// `%LOCALAPPDATA%\Kadr\speech-models` on Windows,
    /// `~/Library/Application Support/Kadr/speech-models` on macOS, and
    /// `$XDG_DATA_HOME/kadr/speech-models` (or `~/.local/share/kadr/…`) elsewhere.
    ///
    /// # Errors
    ///
    /// When none of those places is known.
    pub fn for_this_computer() -> Result<Self, SpeechModelError> {
        let variable = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        if let Some(folder) = variable(SPEECH_MODELS_FOLDER_VARIABLE) {
            return Ok(Self::new(folder));
        }
        let folder = if cfg!(windows) {
            variable("LOCALAPPDATA").map(|local| local.join("Kadr"))
        } else if cfg!(target_os = "macos") {
            variable("HOME").map(|home| home.join("Library/Application Support/Kadr"))
        } else {
            variable("XDG_DATA_HOME")
                .or_else(|| variable("HOME").map(|home| home.join(".local/share")))
                .map(|data| data.join("kadr"))
        };
        folder
            .map(|folder| Self::new(folder.join(MODELS_FOLDER_NAME)))
            .ok_or(SpeechModelError::NoModelFolder)
    }

    /// The folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Where `model`'s file is, or would be once downloaded.
    pub fn path_of(&self, model: SpeechModel) -> PathBuf {
        self.folder.join(model.file_name())
    }

    /// `model`'s file, if it is downloaded (present, with the expected length;
    /// its checksum was checked when it was downloaded).
    pub fn downloaded_path(&self, model: SpeechModel) -> Option<PathBuf> {
        let path = self.path_of(model);
        has_size(&path, model.size_in_bytes()).then_some(path)
    }

    /// Deletes what downloads of every model left that no download will
    /// continue: a `.part` file kept by a stopped download once its model is in
    /// place (put there by another Kadr program, or copied by hand), or once
    /// nothing has written to it for a month (the user chose another model),
    /// and the `.part` files of earlier Kadr builds. A file a running download
    /// may still write is left alone. Interfaces call it whenever they look
    /// for a model to use, downloaded or not, and [`Self::download`] does too:
    /// otherwise a kept file of a model never asked for again would stay.
    /// Failures are ignored: such a file is never loaded.
    pub fn remove_leftover_downloads(&self) {
        for model in SpeechModel::ALL {
            self.remove_abandoned_partial_files(model.file_name());
            self.remove_kept_partial_file_nobody_continues(
                model.file_name(),
                model.size_in_bytes(),
            );
        }
    }

    /// Downloads `model` unless it is there already, and returns its file. It
    /// continues what an earlier download of `model` received, if any.
    /// `keep_going` receives the progress regularly and returns `false` to stop:
    /// the answer is then `None`, and what was received is kept for the next
    /// download of `model` to continue. Leftovers no download will continue
    /// are deleted first ([`Self::remove_leftover_downloads`]).
    ///
    /// # Errors
    ///
    /// When the server cannot be reached or the connection is cut (what was
    /// received is kept then too), the file cannot be written, what was
    /// received is not the expected file (it is deleted), or another download
    /// of `model` is running ([`SpeechModelError::BeingDownloaded`]).
    pub fn download(
        &self,
        model: SpeechModel,
        keep_going: impl FnMut(DownloadProgress) -> bool,
    ) -> Result<Option<PathBuf>, SpeechModelError> {
        self.remove_leftover_downloads();
        if let Some(path) = self.downloaded_path(model) {
            return Ok(Some(path));
        }
        self.download_file(
            &model.download_url(),
            ExpectedFile {
                file_name: model.file_name(),
                size_in_bytes: model.size_in_bytes(),
                sha256: model.sha256(),
            },
            keep_going,
        )
    }

    /// Downloads `url` as `expected`, continuing a `.part` file kept.
    fn download_file(
        &self,
        url: &str,
        expected: ExpectedFile<'_>,
        keep_going: impl FnMut(DownloadProgress) -> bool,
    ) -> Result<Option<PathBuf>, SpeechModelError> {
        self.save_checked(
            expected,
            DOWNLOAD_LOCK_WAIT,
            |from_byte, still_wanted| request_file_while_wanted(url, from_byte, still_wanted),
            keep_going,
        )
    }

    /// Takes the lock on `expected`'s download (waiting up to `lock_wait` for
    /// another download to let go of it), continues its `.part` file with what
    /// `request_from` gives from the first byte missing on, checking it
    /// against `expected`, then renames it to its final name (or keeps the file
    /// another download put there first). While it waits for the server,
    /// `request_from` asks its second argument whether the download is still
    /// wanted (`keep_going`), and answers `None` once it is not.
    fn save_checked<Body: Read>(
        &self,
        expected: ExpectedFile<'_>,
        lock_wait: Duration,
        request_from: impl FnOnce(
            u64,
            &mut dyn FnMut() -> bool,
        ) -> Result<Option<ReceivedFile<Body>>, SpeechModelError>,
        mut keep_going: impl FnMut(DownloadProgress) -> bool,
    ) -> Result<Option<PathBuf>, SpeechModelError> {
        fs::create_dir_all(&self.folder).map_err(file_error(&self.folder))?;
        let _lock = self.lock_download_of(expected.file_name, lock_wait)?;
        let final_path = self.folder.join(expected.file_name);
        // The download that held the lock may have finished it. Nothing will
        // continue a `.part` file kept beside it (a stopped download's, when
        // a Kadr from before downloads could be continued put the file there).
        if has_size(&final_path, expected.size_in_bytes) {
            let _ = fs::remove_file(self.partial_path_of(expected.file_name));
            return Ok(Some(final_path));
        }
        self.remove_abandoned_partial_files(expected.file_name);
        let partial_path = self.partial_path_of(expected.file_name);
        let mut partial = PartialDownload::open(&partial_path, expected.size_in_bytes)
            .map_err(file_error(&partial_path))?;
        if partial.received_bytes < expected.size_in_bytes {
            let progress = partial.progress(expected.size_in_bytes);
            if !keep_going(progress) {
                return Ok(None);
            }
            // Stopped while the server is slow to answer, the download lets go
            // of the model at once: the user may start it again.
            let Some(received) =
                request_from(partial.received_bytes, &mut || keep_going(progress))?
            else {
                return Ok(None);
            };
            match partial.receive(expected, received, &mut keep_going) {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(ReceiveError::NotTheModel(error)) => {
                    partial.discard();
                    return Err(error);
                }
                Err(error) => return Err(error.about(&partial_path)),
            }
        }
        partial.check_and_rename(expected, &final_path)
    }

    /// Where `file_name`'s download is written until it is checked.
    fn partial_path_of(&self, file_name: &str) -> PathBuf {
        self.folder.join(format!("{file_name}.part"))
    }

    /// Locks `file_name`'s download for this one, waiting up to `lock_wait`
    /// for another one to let go of it. The lock lasts as long as the file
    /// returned is open.
    fn lock_download_of(
        &self,
        file_name: &str,
        lock_wait: Duration,
    ) -> Result<File, SpeechModelError> {
        let lock_path = self.folder.join(format!("{file_name}.lock"));
        let lock_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(file_error(&lock_path))?;
        let give_up_at = Instant::now() + lock_wait;
        loop {
            match lock_file.try_lock() {
                Ok(()) => return Ok(lock_file),
                Err(TryLockError::WouldBlock) if Instant::now() < give_up_at => {
                    thread::sleep(DOWNLOAD_LOCK_RETRY_INTERVAL);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(SpeechModelError::BeingDownloaded {
                        file_name: file_name.to_string(),
                    });
                }
                Err(TryLockError::Error(source)) => {
                    return Err(SpeechModelError::File {
                        path: lock_path,
                        source,
                    });
                }
            }
        }
    }

    /// Deletes the `.part` files of `file_name` that Kadr wrote before
    /// downloads could be continued, one per download, once nothing has
    /// written to them for [`ABANDONED_PARTIAL_FILE_AGE`] (an older `kadr-mcp`
    /// may still be writing one). The `.part` file downloads continue now is
    /// kept. Failures are ignored: such a file is never loaded.
    fn remove_abandoned_partial_files(&self, file_name: &str) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        let prefix = format!("{file_name}.");
        let continued_partial_file = format!("{file_name}.part");
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !(name.starts_with(&prefix) && name.ends_with(".part"))
                || name == continued_partial_file
            {
                continue;
            }
            let untouched_for = entry
                .metadata()
                .ok()
                .and_then(|metadata| untouched_for(&metadata));
            if untouched_for.is_some_and(|age| age >= ABANDONED_PARTIAL_FILE_AGE) {
                // On Windows a running download keeps its file open without
                // sharing deletion, so even a stalled one is never deleted.
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Deletes the `.part` file stopped downloads of `file_name` kept (the
    /// model being `size_in_bytes` long) when no download will continue it:
    /// the model is in place, or nothing has written to the file for
    /// [`KEPT_PARTIAL_FILE_AGE`]. Only when no download of `file_name` is
    /// running (its lock is free): a running one writes it. Failures are
    /// ignored.
    fn remove_kept_partial_file_nobody_continues(&self, file_name: &str, size_in_bytes: u64) {
        let partial_path = self.partial_path_of(file_name);
        let Ok(metadata) = fs::metadata(&partial_path) else {
            return;
        };
        let model_in_place = has_size(&self.folder.join(file_name), size_in_bytes);
        let untouched_for_long =
            untouched_for(&metadata).is_some_and(|age| age >= KEPT_PARTIAL_FILE_AGE);
        if !(model_in_place || untouched_for_long) {
            return;
        }
        if let Ok(_lock) = self.lock_download_of(file_name, Duration::ZERO) {
            let _ = fs::remove_file(&partial_path);
        }
    }
}

/// How long ago a file was last written, if the system says.
fn untouched_for(metadata: &fs::Metadata) -> Option<Duration> {
    let modified = metadata.modified().ok()?;
    SystemTime::now().duration_since(modified).ok()
}

/// [`request_file_from`] on a thread of its own, asking `still_wanted` every
/// [`STOP_CHECK_INTERVAL`] while the server is slow to answer (connecting may
/// take up to [`CONNECTION_TIMEOUT`], then the answer up to
/// [`RESPONSE_TIMEOUT`]): a download stopped meanwhile answers `None` at once,
/// and so lets go of its model for the next download, rather than holding it
/// until the server answers. The request then ends on its own, its answer
/// dropped.
fn request_file_while_wanted(
    url: &str,
    from_byte: u64,
    still_wanted: &mut dyn FnMut() -> bool,
) -> Result<Option<ReceivedFile<ureq::BodyReader<'static>>>, SpeechModelError> {
    let download_error = |message: String| SpeechModelError::Download {
        url: url.to_string(),
        message,
    };
    let (sender, receiver) = mpsc::channel();
    let requested_url = url.to_string();
    thread::Builder::new()
        .name("speech model request".to_string())
        .spawn(move || {
            // Once the download has stopped, nobody receives the answer.
            let _ = sender.send(request_file_from(&requested_url, from_byte));
        })
        .map_err(|error| download_error(format!("the request could not start: {error}")))?;
    loop {
        match receiver.recv_timeout(STOP_CHECK_INTERVAL) {
            Ok(answer) => return answer.map(Some),
            Err(RecvTimeoutError::Timeout) if still_wanted() => {}
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(download_error(
                    "the request stopped without an answer".into(),
                ));
            }
        }
    }
}

/// Asks `url` for its file from `from_byte` on: a `Range` request, unless
/// `from_byte` is 0. A server may ignore the range and send the whole file.
fn request_file_from(
    url: &str,
    from_byte: u64,
) -> Result<ReceivedFile<ureq::BodyReader<'static>>, SpeechModelError> {
    let download_error = |message: String| SpeechModelError::Download {
        url: url.to_string(),
        message,
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECTION_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .build()
        .into();
    let mut request = agent.get(url);
    if from_byte > 0 {
        request = request.header("Range", format!("bytes={from_byte}-"));
    }
    let response = match request.call() {
        Ok(response) => response,
        // What was kept is as long as the file on the server, or longer: the
        // file changed there. Its checks would fail; start again.
        Err(ureq::Error::StatusCode(RANGE_NOT_SATISFIABLE)) if from_byte > 0 => {
            return request_file_from(url, 0);
        }
        Err(error) => return Err(download_error(error.to_string())),
    };
    let starts_at_byte = if response.status() == ureq::http::StatusCode::PARTIAL_CONTENT {
        response
            .headers()
            .get(ureq::http::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .and_then(first_byte_of_content_range)
            .ok_or_else(|| {
                download_error("the server sent a part of the file without saying which".into())
            })?
    } else {
        0
    };
    Ok(ReceivedFile {
        starts_at_byte,
        body: response.into_body().into_reader(),
    })
}

/// The first byte a `Content-Range` value names: 1000 for
/// `bytes 1000-1999/2000`.
fn first_byte_of_content_range(value: &str) -> Option<u64> {
    let (first_byte, _) = value.trim().strip_prefix("bytes ")?.split_once('-')?;
    first_byte.trim().parse().ok()
}

/// Whether `path` is a file of `size_in_bytes`.
fn has_size(path: &Path, size_in_bytes: u64) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.len() == size_in_bytes)
}

/// Turns a file's error into a [`SpeechModelError::File`] about `path`.
fn file_error(path: &Path) -> impl FnOnce(io::Error) -> SpeechModelError + use<> {
    let path = path.to_path_buf();
    move |source| SpeechModelError::File { path, source }
}

/// What a downloaded file must be.
#[derive(Debug, Clone, Copy)]
struct ExpectedFile<'a> {
    file_name: &'a str,
    size_in_bytes: u64,
    sha256: &'a str,
}

/// What the server sends for a download asked from a given byte on.
struct ReceivedFile<Body> {
    /// Where the body starts in the file: the byte asked for, or 0 when the
    /// server ignored the range and sends the whole file.
    starts_at_byte: u64,
    body: Body,
}

/// Why receiving the rest of a file failed.
enum ReceiveError {
    /// What a file operation of the `.part` file said. The file is kept.
    PartialFile(io::Error),
    /// The download's own failure. What was received is kept.
    Download(SpeechModelError),
    /// What was received is not the model: the file is to be deleted.
    NotTheModel(SpeechModelError),
}

impl ReceiveError {
    /// The error, a file one naming `partial_path`.
    fn about(self, partial_path: &Path) -> SpeechModelError {
        match self {
            Self::PartialFile(source) => SpeechModelError::File {
                path: partial_path.to_path_buf(),
                source,
            },
            Self::Download(error) | Self::NotTheModel(error) => error,
        }
    }
}

impl From<io::Error> for ReceiveError {
    fn from(error: io::Error) -> Self {
        Self::PartialFile(error)
    }
}

/// The `.part` file of a download, open, with the checksum of what it holds.
/// It is kept when the download stops or fails, for the next one to continue,
/// unless it is not the model.
struct PartialDownload {
    file: File,
    path: PathBuf,
    hasher: Sha256,
    received_bytes: u64,
}

impl PartialDownload {
    /// Opens `path`, made if missing, and hashes what an earlier download
    /// left in it. A file longer than `size_in_bytes` is not the model: it is
    /// emptied. On Windows, other programs may read it but neither write nor
    /// delete it while it is open.
    fn open(path: &Path, size_in_bytes: u64) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // `FILE_SHARE_READ`: read, but neither written nor deleted, by others.
            const SHARE_READ_ONLY: u32 = 0x0000_0001;
            options.share_mode(SHARE_READ_ONLY);
        }
        let mut partial = Self {
            file: options.open(path)?,
            path: path.to_path_buf(),
            hasher: Sha256::new(),
            received_bytes: 0,
        };
        let mut buffer = vec![0_u8; DOWNLOAD_CHUNK_IN_BYTES];
        loop {
            let read_bytes = match partial.file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read_bytes) => read_bytes,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            partial.received_bytes += read_bytes as u64;
            if partial.received_bytes > size_in_bytes {
                partial.start_again()?;
                break;
            }
            partial.hasher.update(&buffer[..read_bytes]);
        }
        Ok(partial)
    }

    fn progress(&self, total_bytes: u64) -> DownloadProgress {
        DownloadProgress {
            received_bytes: self.received_bytes,
            total_bytes,
        }
    }

    /// Empties the file, to receive it from its first byte.
    fn start_again(&mut self) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.hasher = Sha256::new();
        self.received_bytes = 0;
        Ok(())
    }

    /// Writes what `received` gives after what the file holds, until it ends
    /// (`true`) or `keep_going` says to stop (`false`).
    fn receive<Body: Read>(
        &mut self,
        expected: ExpectedFile<'_>,
        mut received: ReceivedFile<Body>,
        keep_going: &mut impl FnMut(DownloadProgress) -> bool,
    ) -> Result<bool, ReceiveError> {
        if received.starts_at_byte != self.received_bytes {
            if received.starts_at_byte != 0 {
                return Err(ReceiveError::Download(SpeechModelError::Download {
                    url: expected.file_name.to_string(),
                    message: format!(
                        "the server sent the file from byte {} instead of byte {}",
                        received.starts_at_byte, self.received_bytes
                    ),
                }));
            }
            // The server ignored the range: it sends the whole file again.
            self.start_again()?;
        }
        let mut buffer = vec![0_u8; DOWNLOAD_CHUNK_IN_BYTES];
        loop {
            let read_bytes = match received.body.read(&mut buffer) {
                Ok(0) => return Ok(true),
                Ok(read_bytes) => read_bytes,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(ReceiveError::Download(SpeechModelError::Download {
                        url: expected.file_name.to_string(),
                        message: format!(
                            "{error} (what was received is kept: the next download of this \
                             model continues from there)"
                        ),
                    }));
                }
            };
            let chunk = &buffer[..read_bytes];
            let received_bytes = self.received_bytes + read_bytes as u64;
            if received_bytes > expected.size_in_bytes {
                return Err(ReceiveError::NotTheModel(SpeechModelError::WrongSize {
                    expected_bytes: expected.size_in_bytes,
                    received_bytes,
                }));
            }
            self.file.write_all(chunk)?;
            self.hasher.update(chunk);
            self.received_bytes = received_bytes;
            if !keep_going(self.progress(expected.size_in_bytes)) {
                return Ok(false);
            }
        }
    }

    /// Checks the whole file against `expected`, deleting it if it is not the
    /// model, then renames it to `final_path`.
    fn check_and_rename(
        self,
        expected: ExpectedFile<'_>,
        final_path: &Path,
    ) -> Result<Option<PathBuf>, SpeechModelError> {
        self.file.sync_all().map_err(file_error(&self.path))?;
        if self.received_bytes != expected.size_in_bytes {
            let received_bytes = self.received_bytes;
            self.discard();
            return Err(SpeechModelError::WrongSize {
                expected_bytes: expected.size_in_bytes,
                received_bytes,
            });
        }
        let received_sha256 = lowercase_hexadecimal(&self.hasher.clone().finalize());
        if received_sha256 != expected.sha256 {
            self.discard();
            return Err(SpeechModelError::WrongChecksum {
                expected_sha256: expected.sha256.to_string(),
                received_sha256,
            });
        }
        // Closed first: Windows renames no open file.
        let Self { file, path, .. } = self;
        drop(file);
        // A Kadr from before downloads could be continued takes no lock, and
        // may have put a checked file there; it may already be loaded
        // (Windows cannot replace it).
        if has_size(final_path, expected.size_in_bytes) {
            let _ = fs::remove_file(&path);
            return Ok(Some(final_path.to_path_buf()));
        }
        match fs::rename(&path, final_path) {
            Ok(()) => Ok(Some(final_path.to_path_buf())),
            Err(_) if has_size(final_path, expected.size_in_bytes) => {
                let _ = fs::remove_file(&path);
                Ok(Some(final_path.to_path_buf()))
            }
            Err(error) => Err(file_error(final_path)(error)),
        }
    }

    /// Deletes the file: it is not the model. Nothing more can be done if it
    /// cannot be deleted; it is never loaded, and its checks fail again.
    fn discard(self) {
        let Self { file, path, .. } = self;
        // Closed first: Windows deletes no file open without sharing deletion.
        drop(file);
        let _ = fs::remove_file(path);
    }
}

fn lowercase_hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const CONTENT: &[u8] = b"a tiny model";
    // printf 'a tiny model' | sha256sum
    const CONTENT_SHA256: &str = "48b6616504734f77529eec0bb11abf816a432b133df7efdb9f0d4ebd7736ce2f";
    /// How long tests wait for the lock: no test takes it for long.
    const TEST_LOCK_WAIT: Duration = Duration::from_millis(100);

    fn expected(sha256: &str, size_in_bytes: u64) -> ExpectedFile<'_> {
        ExpectedFile {
            file_name: "model.bin",
            size_in_bytes,
            sha256,
        }
    }

    fn files_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// What a request gives a download that receives `Body`.
    type Answer<Body> = Result<Option<ReceivedFile<Body>>, SpeechModelError>;

    /// A server answering at once, sending `body` from `starts_at_byte` on.
    fn answer<Body>(starts_at_byte: u64, body: Body) -> Answer<Body> {
        Ok(Some(ReceivedFile {
            starts_at_byte,
            body,
        }))
    }

    /// A server that ignores ranges: it sends all of `content`.
    fn whole_file<'a>(
        content: &'a [u8],
    ) -> impl FnOnce(u64, &mut dyn FnMut() -> bool) -> Answer<&'a [u8]> {
        move |_, _| answer(0, content)
    }

    /// A server that honours ranges, recording the first byte asked for.
    fn rest_of_file<'a>(
        content: &'a [u8],
        asked_from: &'a mut Option<u64>,
    ) -> impl FnOnce(u64, &mut dyn FnMut() -> bool) -> Answer<&'a [u8]> {
        move |from_byte, _| {
            *asked_from = Some(from_byte);
            answer(from_byte, &content[from_byte as usize..])
        }
    }

    /// A request that must not be made.
    fn no_request(_: u64, _: &mut dyn FnMut() -> bool) -> Answer<&'static [u8]> {
        panic!("nothing should have been asked of the server");
    }

    /// Gives `content` a few bytes at a time.
    struct SlowReader<'a> {
        content: &'a [u8],
        bytes_per_read: usize,
    }

    impl Read for SlowReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let length = self
                .bytes_per_read
                .min(self.content.len())
                .min(buffer.len());
            buffer[..length].copy_from_slice(&self.content[..length]);
            self.content = &self.content[length..];
            Ok(length)
        }
    }

    #[test]
    fn a_checked_download_is_renamed_into_place() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path().join("models"));
        let real_sha256 = lowercase_hexadecimal(&Sha256::digest(CONTENT));
        let mut reports = Vec::new();
        let saved = store
            .save_checked(
                expected(&real_sha256, CONTENT.len() as u64),
                TEST_LOCK_WAIT,
                whole_file(CONTENT),
                |progress| {
                    reports.push(progress);
                    true
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(&saved).unwrap(), CONTENT);
        assert_eq!(
            files_in(store.folder()),
            vec!["model.bin", "model.bin.lock"]
        );
        let last = reports.last().unwrap();
        assert_eq!(last.received_bytes, CONTENT.len() as u64);
        assert!((last.fraction() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_known_checksum_matches_its_content() {
        assert_eq!(
            lowercase_hexadecimal(&Sha256::digest(CONTENT)),
            CONTENT_SHA256
        );
    }

    #[test]
    fn a_wrong_file_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let wrong_checksum = "0".repeat(64);
        let error = store
            .save_checked(
                expected(&wrong_checksum, CONTENT.len() as u64),
                TEST_LOCK_WAIT,
                whole_file(CONTENT),
                |_| true,
            )
            .unwrap_err();
        assert!(matches!(error, SpeechModelError::WrongChecksum { .. }));
        assert_eq!(files_in(folder.path()), vec!["model.bin.lock"]);

        let too_short = store
            .save_checked(
                expected(CONTENT_SHA256, 1_000),
                TEST_LOCK_WAIT,
                whole_file(CONTENT),
                |_| true,
            )
            .unwrap_err();
        assert!(matches!(
            too_short,
            SpeechModelError::WrongSize {
                expected_bytes: 1_000,
                received_bytes: 12
            }
        ));
        assert_eq!(files_in(folder.path()), vec!["model.bin.lock"]);
        let too_long = store
            .save_checked(
                expected(CONTENT_SHA256, 4),
                TEST_LOCK_WAIT,
                whole_file(CONTENT),
                |_| true,
            )
            .unwrap_err();
        assert!(matches!(too_long, SpeechModelError::WrongSize { .. }));
        assert_eq!(files_in(folder.path()), vec!["model.bin.lock"]);
    }

    #[test]
    fn a_stopped_download_is_continued_by_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let size = CONTENT.len() as u64;
        // The project the transcription was for is closed half way.
        let stopped = store
            .save_checked(
                expected(CONTENT_SHA256, size),
                TEST_LOCK_WAIT,
                |_, _| {
                    answer(
                        0,
                        SlowReader {
                            content: CONTENT,
                            bytes_per_read: 5,
                        },
                    )
                },
                |progress| progress.received_bytes < 5,
            )
            .unwrap();
        assert_eq!(stopped, None);
        assert_eq!(
            fs::read(folder.path().join("model.bin.part")).unwrap(),
            b"a tin"
        );

        let mut asked_from = None;
        let mut reports = Vec::new();
        let saved = store
            .save_checked(
                expected(CONTENT_SHA256, size),
                TEST_LOCK_WAIT,
                rest_of_file(CONTENT, &mut asked_from),
                |progress| {
                    reports.push(progress.received_bytes);
                    true
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(asked_from, Some(5), "the next download starts from 0");
        assert_eq!(reports, vec![5, 12]);
        assert_eq!(fs::read(saved).unwrap(), CONTENT);
        assert_eq!(files_in(folder.path()), vec!["model.bin", "model.bin.lock"]);
    }

    #[test]
    fn a_cut_download_keeps_what_it_received() {
        struct CutReader(bool);
        impl Read for CutReader {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(io::Error::from(io::ErrorKind::ConnectionReset));
                }
                buffer[..6].copy_from_slice(&CONTENT[..6]);
                Ok(6)
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let error = store
            .save_checked(
                expected(CONTENT_SHA256, CONTENT.len() as u64),
                TEST_LOCK_WAIT,
                |_, _| answer(0, CutReader(false)),
                |_| true,
            )
            .unwrap_err();
        assert!(error.to_string().contains("is kept"), "{error}");
        assert_eq!(
            fs::read(folder.path().join("model.bin.part")).unwrap(),
            b"a tiny"
        );
    }

    #[test]
    fn a_server_that_ignores_the_range_sends_the_whole_file_again() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        fs::write(folder.path().join("model.bin.part"), b"a tiny").unwrap();
        let saved = store
            .save_checked(
                expected(CONTENT_SHA256, CONTENT.len() as u64),
                TEST_LOCK_WAIT,
                whole_file(CONTENT),
                |_| true,
            )
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(saved).unwrap(), CONTENT);
    }

    #[test]
    fn a_kept_part_that_is_not_the_model_is_deleted_or_received_again() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let size = CONTENT.len() as u64;
        // Whole, but another file: checked without asking the server.
        fs::write(folder.path().join("model.bin.part"), b"a tiny MODEL").unwrap();
        let error = store
            .save_checked(
                expected(CONTENT_SHA256, size),
                TEST_LOCK_WAIT,
                no_request,
                |_| true,
            )
            .unwrap_err();
        assert!(matches!(error, SpeechModelError::WrongChecksum { .. }));
        assert_eq!(files_in(folder.path()), vec!["model.bin.lock"]);

        // Longer than the model: received again from its start.
        fs::write(
            folder.path().join("model.bin.part"),
            b"a tiny model, and more",
        )
        .unwrap();
        let mut asked_from = None;
        let saved = store
            .save_checked(
                expected(CONTENT_SHA256, size),
                TEST_LOCK_WAIT,
                rest_of_file(CONTENT, &mut asked_from),
                |_| true,
            )
            .unwrap()
            .unwrap();
        assert_eq!(asked_from, Some(0));
        assert_eq!(fs::read(saved).unwrap(), CONTENT);
    }

    /// Gives its content in two reads, and runs `meanwhile` between them.
    struct PausingReader<'a, Meanwhile: FnMut()> {
        content: &'a [u8],
        position: usize,
        meanwhile: Option<Meanwhile>,
    }

    impl<Meanwhile: FnMut()> Read for PausingReader<'_, Meanwhile> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.position > 0
                && let Some(mut meanwhile) = self.meanwhile.take()
            {
                meanwhile();
            }
            let end = if self.position == 0 {
                self.content.len() / 2
            } else {
                self.content.len()
            };
            let length = (end - self.position).min(buffer.len());
            buffer[..length].copy_from_slice(&self.content[self.position..self.position + length]);
            self.position += length;
            Ok(length)
        }
    }

    #[test]
    fn two_downloads_of_one_model_never_write_its_file_together() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let size = CONTENT.len() as u64;
        let mut second_outcome = None;
        // The dialog's download is half way when Claude's starts.
        let first_source = PausingReader {
            content: CONTENT,
            position: 0,
            meanwhile: Some(|| {
                second_outcome = Some(store.save_checked(
                    expected(CONTENT_SHA256, size),
                    TEST_LOCK_WAIT,
                    no_request,
                    |_| true,
                ));
            }),
        };
        let first = store
            .save_checked(
                expected(CONTENT_SHA256, size),
                TEST_LOCK_WAIT,
                |_, _| answer(0, first_source),
                |_| true,
            )
            .unwrap()
            .unwrap();

        let second_error = second_outcome.unwrap().unwrap_err();
        assert!(
            matches!(&second_error, SpeechModelError::BeingDownloaded { file_name } if file_name == "model.bin"),
            "{second_error}"
        );
        assert_eq!(fs::read(&first).unwrap(), CONTENT);
        assert_eq!(
            files_in(store.folder()),
            vec!["model.bin", "model.bin.lock"]
        );
    }

    #[test]
    fn a_download_waits_for_the_one_running_and_takes_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        // Another Kadr program is about to finish the download.
        let other_lock = store.lock_download_of("model.bin", Duration::ZERO).unwrap();
        let final_path = folder.path().join("model.bin");
        let other_download = {
            let final_path = final_path.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(300));
                fs::write(final_path, CONTENT).unwrap();
                drop(other_lock);
            })
        };
        let saved = store
            .save_checked(
                expected(CONTENT_SHA256, CONTENT.len() as u64),
                Duration::from_secs(30),
                no_request,
                |_| true,
            )
            .unwrap()
            .unwrap();
        other_download.join().unwrap();
        assert_eq!(saved, final_path);
    }

    /// A web server on this computer, answering one request per entry of
    /// `honours_ranges` with `content`, whole or from the byte a `Range`
    /// header asks for. Returns the file's address, and the server, which
    /// returns the `Range` header of each request.
    fn serve(
        content: Vec<u8>,
        honours_ranges: Vec<bool>,
    ) -> (String, thread::JoinHandle<Vec<Option<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model.bin", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            honours_ranges
                .into_iter()
                .map(|honours_range| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut request = BufReader::new(stream.try_clone().unwrap());
                    let mut range = None;
                    loop {
                        let mut line = String::new();
                        request.read_line(&mut line).unwrap();
                        if line.trim().is_empty() {
                            break;
                        }
                        if let Some((name, value)) = line.split_once(':')
                            && name.eq_ignore_ascii_case("range")
                        {
                            range = Some(value.trim().to_string());
                        }
                    }
                    let first_byte = range
                        .as_deref()
                        .filter(|_| honours_range)
                        .and_then(|range| range.strip_prefix("bytes="))
                        .and_then(|range| range.strip_suffix('-'))
                        .map(|first_byte| first_byte.parse::<usize>().unwrap());
                    let body = &content[first_byte.unwrap_or(0)..];
                    let mut head = match first_byte {
                        Some(first_byte) => format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {first_byte}-{}/{}\r\n",
                            content.len() - 1,
                            content.len()
                        ),
                        None => "HTTP/1.1 200 OK\r\n".to_string(),
                    };
                    head.push_str(&format!(
                        "Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    ));
                    // A download that stops closes the connection: the rest is
                    // not sent.
                    let _ = stream
                        .write_all(head.as_bytes())
                        .and_then(|()| stream.write_all(body));
                    range
                })
                .collect()
        });
        (url, server)
    }

    /// A file of a few pieces, all bytes different from their neighbours.
    fn large_content() -> Vec<u8> {
        (0..DOWNLOAD_CHUNK_IN_BYTES * 3 + 1_000)
            .map(|index| (index % 251) as u8)
            .collect()
    }

    /// Downloads `url` as `content` into `store` until `keep_going` says to
    /// stop.
    fn download_from_server(
        store: &SpeechModelStore,
        url: &str,
        content: &[u8],
        keep_going: impl FnMut(DownloadProgress) -> bool,
    ) -> Result<Option<PathBuf>, SpeechModelError> {
        let sha256 = lowercase_hexadecimal(&Sha256::digest(content));
        store.download_file(url, expected(&sha256, content.len() as u64), keep_going)
    }

    #[test]
    fn a_download_from_the_server_is_continued_with_a_range_request() {
        let content = large_content();
        let (url, server) = serve(content.clone(), vec![true, true]);
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());

        let stopped = download_from_server(&store, &url, &content, |progress| {
            progress.received_bytes < DOWNLOAD_CHUNK_IN_BYTES as u64
        })
        .unwrap();
        assert_eq!(stopped, None);
        let kept = fs::metadata(folder.path().join("model.bin.part"))
            .unwrap()
            .len();
        assert!(kept > 0 && kept < content.len() as u64, "{kept} bytes kept");

        let saved = download_from_server(&store, &url, &content, |_| true)
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(saved).unwrap(), content);
        assert_eq!(
            server.join().unwrap(),
            vec![None, Some(format!("bytes={kept}-"))]
        );
    }

    #[test]
    fn a_download_from_a_server_that_ignores_ranges_starts_again() {
        let content = large_content();
        let (url, server) = serve(content.clone(), vec![false, false]);
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());

        let stopped = download_from_server(&store, &url, &content, |progress| {
            progress.received_bytes < DOWNLOAD_CHUNK_IN_BYTES as u64
        })
        .unwrap();
        assert_eq!(stopped, None);
        let saved = download_from_server(&store, &url, &content, |_| true)
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(saved).unwrap(), content);
        let ranges = server.join().unwrap();
        assert!(
            ranges[1].is_some(),
            "the second download asked for the rest"
        );
    }

    #[test]
    fn a_download_stopped_while_the_server_is_slow_lets_go_of_the_model_at_once() {
        // A server that takes the connection and never answers (a slow
        // hotspot: the bar stays at 0 %).
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model.bin", listener.local_addr().unwrap());
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());

        // The user clicks Stop after a moment.
        let started_at = Instant::now();
        let stopped = download_from_server(&store, &url, CONTENT, |_| {
            started_at.elapsed() < Duration::from_millis(300)
        })
        .unwrap();
        assert_eq!(stopped, None);
        assert!(
            started_at.elapsed() < CONNECTION_TIMEOUT / 3,
            "the stopped download waited {:?} for the server",
            started_at.elapsed()
        );
        // Then Start again: the model is free.
        assert!(store.lock_download_of("model.bin", Duration::ZERO).is_ok());
        drop(listener);
    }

    #[test]
    fn a_content_range_names_its_first_byte() {
        assert_eq!(
            first_byte_of_content_range("bytes 1000-1999/2000"),
            Some(1000)
        );
        assert_eq!(first_byte_of_content_range("bytes */2000"), None);
        assert_eq!(first_byte_of_content_range("items 0-1/2"), None);
    }

    #[test]
    fn partial_files_left_by_earlier_kadr_builds_are_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let write_partial_file = |name: &str, content: &[u8], age: Duration| {
            write_file_written_ago(folder.path(), name, content, age);
        };
        write_partial_file("model.bin.4242.part", b"", Duration::from_secs(3_600));
        write_partial_file("model.bin.4243-0.part", b"", ABANDONED_PARTIAL_FILE_AGE * 2);
        // Still being written by an older Kadr, or another model's.
        write_partial_file("model.bin.4244-0.part", b"", Duration::from_secs(5));
        write_partial_file("other.bin.4242.part", b"", Duration::from_secs(3_600));
        // What a download stopped yesterday received: continued.
        write_partial_file("model.bin.part", b"a tiny", Duration::from_secs(86_400));

        let mut asked_from = None;
        store
            .save_checked(
                expected(CONTENT_SHA256, CONTENT.len() as u64),
                TEST_LOCK_WAIT,
                rest_of_file(CONTENT, &mut asked_from),
                |_| true,
            )
            .unwrap()
            .unwrap();
        assert_eq!(asked_from, Some(6));
        assert_eq!(
            files_in(folder.path()),
            vec![
                "model.bin",
                "model.bin.4244-0.part",
                "model.bin.lock",
                "other.bin.4242.part"
            ]
        );
    }

    /// Writes `content` to `name` in `folder`, last written `age` ago.
    fn write_file_written_ago(folder: &Path, name: &str, content: &[u8], age: Duration) {
        fs::write(folder.join(name), content).unwrap();
        let file = File::options().write(true).open(folder.join(name)).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    #[test]
    fn a_kept_part_nobody_will_continue_is_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let size = CONTENT.len() as u64;
        // A stopped download kept 5 bytes, then another program (or the user)
        // put the whole model in place.
        write_file_written_ago(folder.path(), "model.bin", CONTENT, Duration::ZERO);
        write_file_written_ago(folder.path(), "model.bin.part", b"a tin", Duration::ZERO);
        // Stopped downloads of other models: a month ago, an hour ago, and a
        // month ago but continued right now by another Kadr program.
        let month_and_a_day = KEPT_PARTIAL_FILE_AGE + Duration::from_secs(86_400);
        write_file_written_ago(folder.path(), "old.bin.part", b"a t", month_and_a_day);
        write_file_written_ago(
            folder.path(),
            "recent.bin.part",
            b"a t",
            Duration::from_secs(3_600),
        );
        write_file_written_ago(folder.path(), "running.bin.part", b"a t", month_and_a_day);
        let running_download = store
            .lock_download_of("running.bin", Duration::ZERO)
            .unwrap();

        for file_name in ["model.bin", "old.bin", "recent.bin", "running.bin"] {
            store.remove_kept_partial_file_nobody_continues(file_name, size);
        }
        drop(running_download);
        assert_eq!(
            files_in(folder.path()),
            vec![
                "model.bin",
                "model.bin.lock",
                "old.bin.lock",
                "recent.bin.part",
                "running.bin.lock",
                "running.bin.part"
            ]
        );

        // A download that finds the model in place deletes what was kept too.
        fs::write(folder.path().join("model.bin.part"), b"a tin").unwrap();
        let saved = store
            .save_checked(
                expected(CONTENT_SHA256, size),
                TEST_LOCK_WAIT,
                no_request,
                |_| true,
            )
            .unwrap()
            .unwrap();
        assert_eq!(saved, folder.path().join("model.bin"));
        assert!(!folder.path().join("model.bin.part").exists());
    }

    #[test]
    fn looking_for_a_model_in_place_deletes_what_its_stopped_download_kept() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let model = SpeechModel::Fast;
        // The model was put in place by another program while a download of
        // it, stopped, had kept 5 bytes.
        File::create(store.path_of(model))
            .unwrap()
            .set_len(model.size_in_bytes())
            .unwrap();
        let kept = folder.path().join(format!("{}.part", model.file_name()));
        fs::write(&kept, b"a tin").unwrap();

        store.remove_leftover_downloads();
        assert!(!kept.exists());

        fs::write(&kept, b"a tin").unwrap();
        let found = store
            .download(model, |_| unreachable!("nothing is downloaded"))
            .unwrap();
        assert_eq!(found, Some(store.path_of(model)));
        assert!(!kept.exists());
    }

    #[test]
    fn only_a_file_of_the_right_length_counts_as_downloaded() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let model = SpeechModel::Fast;
        assert_eq!(store.downloaded_path(model), None);
        fs::write(store.path_of(model), b"cut short").unwrap();
        assert_eq!(store.downloaded_path(model), None);
    }

    #[test]
    fn the_variable_names_the_folder() {
        // Read only: other tests may run at the same time, so the variable is
        // not set here; the platform folder must end with the folder name.
        if std::env::var_os(SPEECH_MODELS_FOLDER_VARIABLE).is_none()
            && let Ok(store) = SpeechModelStore::for_this_computer()
        {
            assert!(store.folder().ends_with(MODELS_FOLDER_NAME));
        }
    }
}

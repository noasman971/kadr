//! Where recognition models are kept, and their download.
//!
//! Models are per computer, outside projects: the desktop app and `kadr-mcp`
//! share them. A download is written to a `.part` file next to the model, its
//! length and SHA-256 are checked against [`SpeechModel`]'s catalogue while it is
//! read, and only then is it renamed: a cut download, or a file that changed on
//! the server, is never loaded.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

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
    /// The file received is not as long as the catalogue says.
    #[error(
        "the downloaded model has {received_bytes} bytes instead of {expected_bytes}: the download was cut or the file changed, nothing was kept"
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
    /// Bytes received so far.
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
        let length = fs::metadata(&path).ok()?.len();
        (length == model.size_in_bytes()).then_some(path)
    }

    /// Downloads `model` unless it is there already, and returns its file.
    /// `keep_going` receives the progress regularly and returns `false` to stop:
    /// the answer is then `None` and nothing is kept.
    ///
    /// # Errors
    ///
    /// When the server cannot be reached, the file cannot be written, or what was
    /// received is not the expected file.
    pub fn download(
        &self,
        model: SpeechModel,
        keep_going: impl FnMut(DownloadProgress) -> bool,
    ) -> Result<Option<PathBuf>, SpeechModelError> {
        if let Some(path) = self.downloaded_path(model) {
            return Ok(Some(path));
        }
        let url = model.download_url();
        let download_error = |message: String| SpeechModelError::Download {
            url: url.clone(),
            message,
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECTION_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .build()
            .into();
        let response = agent
            .get(&url)
            .call()
            .map_err(|error| download_error(error.to_string()))?;
        let body = response.into_body().into_reader();
        self.save_checked(
            ExpectedFile {
                file_name: model.file_name(),
                size_in_bytes: model.size_in_bytes(),
                sha256: model.sha256(),
            },
            body,
            keep_going,
        )
    }

    /// Writes what `source` gives to a `.part` file while checking it against
    /// `expected`, then renames it to its final name.
    fn save_checked(
        &self,
        expected: ExpectedFile<'_>,
        mut source: impl Read,
        mut keep_going: impl FnMut(DownloadProgress) -> bool,
    ) -> Result<Option<PathBuf>, SpeechModelError> {
        fs::create_dir_all(&self.folder).map_err(|source| SpeechModelError::File {
            path: self.folder.clone(),
            source,
        })?;
        let final_path = self.folder.join(expected.file_name);
        // One partial file per process: the app and `kadr-mcp` may download at once.
        let partial_path = self.folder.join(format!(
            "{}.{}.part",
            expected.file_name,
            std::process::id()
        ));
        let file_error = |path: &Path| {
            let path = path.to_path_buf();
            move |source| SpeechModelError::File { path, source }
        };
        let mut partial_file = PartialFile {
            file: Some(File::create(&partial_path).map_err(file_error(&partial_path))?),
            path: partial_path.clone(),
        };
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; DOWNLOAD_CHUNK_IN_BYTES];
        let mut received_bytes = 0_u64;
        loop {
            let read_bytes = match source.read(&mut buffer) {
                Ok(0) => break,
                Ok(read_bytes) => read_bytes,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(SpeechModelError::Download {
                        url: expected.file_name.to_string(),
                        message: error.to_string(),
                    });
                }
            };
            received_bytes += read_bytes as u64;
            if received_bytes > expected.size_in_bytes {
                return Err(SpeechModelError::WrongSize {
                    expected_bytes: expected.size_in_bytes,
                    received_bytes,
                });
            }
            let chunk = &buffer[..read_bytes];
            hasher.update(chunk);
            partial_file
                .write_all(chunk)
                .map_err(file_error(&partial_path))?;
            let progress = DownloadProgress {
                received_bytes,
                total_bytes: expected.size_in_bytes,
            };
            if !keep_going(progress) {
                return Ok(None);
            }
        }
        partial_file.finish().map_err(file_error(&partial_path))?;
        if received_bytes != expected.size_in_bytes {
            return Err(SpeechModelError::WrongSize {
                expected_bytes: expected.size_in_bytes,
                received_bytes,
            });
        }
        let received_sha256 = lowercase_hexadecimal(&hasher.finalize());
        if received_sha256 != expected.sha256 {
            return Err(SpeechModelError::WrongChecksum {
                expected_sha256: expected.sha256.to_string(),
                received_sha256,
            });
        }
        fs::rename(&partial_path, &final_path).map_err(file_error(&final_path))?;
        partial_file.keep();
        Ok(Some(final_path))
    }
}

/// What a downloaded file must be.
struct ExpectedFile<'a> {
    file_name: &'a str,
    size_in_bytes: u64,
    sha256: &'a str,
}

/// A `.part` file, deleted unless it was renamed into place.
struct PartialFile {
    file: Option<File>,
    path: PathBuf,
}

impl PartialFile {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.file {
            Some(file) => file.write_all(bytes),
            None => Err(io::Error::other("the file is already closed")),
        }
    }

    /// Flushes and closes the file.
    fn finish(&mut self) -> io::Result<()> {
        match self.file.take() {
            Some(file) => file.sync_all(),
            None => Ok(()),
        }
    }

    /// The file was renamed: nothing to delete.
    fn keep(mut self) {
        self.path = PathBuf::new();
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        // Closed first: Windows cannot delete an open file.
        self.file = None;
        if !self.path.as_os_str().is_empty() {
            // Nothing more can be done if it cannot be deleted; it is never loaded.
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn lowercase_hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTENT: &[u8] = b"a tiny model";
    // printf 'a tiny model' | sha256sum
    const CONTENT_SHA256: &str = "48b6616504734f77529eec0bb11abf816a432b133df7efdb9f0d4ebd7736ce2f";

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

    #[test]
    fn a_checked_download_is_renamed_into_place() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path().join("models"));
        let real_sha256 = lowercase_hexadecimal(&Sha256::digest(CONTENT));
        let mut reports = Vec::new();
        let saved = store
            .save_checked(
                expected(&real_sha256, CONTENT.len() as u64),
                CONTENT,
                |progress| {
                    reports.push(progress);
                    true
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(&saved).unwrap(), CONTENT);
        assert_eq!(files_in(store.folder()), vec!["model.bin"]);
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
                CONTENT,
                |_| true,
            )
            .unwrap_err();
        assert!(matches!(error, SpeechModelError::WrongChecksum { .. }));
        assert!(files_in(folder.path()).is_empty());

        let too_short = store
            .save_checked(expected(CONTENT_SHA256, 1_000), CONTENT, |_| true)
            .unwrap_err();
        assert!(matches!(
            too_short,
            SpeechModelError::WrongSize {
                expected_bytes: 1_000,
                received_bytes: 12
            }
        ));
        let too_long = store
            .save_checked(expected(CONTENT_SHA256, 4), CONTENT, |_| true)
            .unwrap_err();
        assert!(matches!(too_long, SpeechModelError::WrongSize { .. }));
        assert!(files_in(folder.path()).is_empty());
    }

    #[test]
    fn a_stopped_download_keeps_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let stopped = store
            .save_checked(
                expected(CONTENT_SHA256, CONTENT.len() as u64),
                CONTENT,
                |_| false,
            )
            .unwrap();
        assert_eq!(stopped, None);
        assert!(files_in(folder.path()).is_empty());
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

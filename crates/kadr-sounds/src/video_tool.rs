//! The two programs that read a video's link, and their download.
//!
//! [yt-dlp](https://github.com/yt-dlp/yt-dlp) (public domain) finds a video's
//! sound and fetches it. YouTube changes how its pages work several times a
//! year, and yt-dlp follows within days: Kadr always takes its latest version,
//! and offers to take it again when a video can no longer be read. What is
//! received is compared with the checksums published beside it.
//!
//! [QuickJS-ng](https://github.com/quickjs-ng/quickjs) (MIT) runs the small
//! programs YouTube puts in its pages. yt-dlp does without most of the time;
//! this version is always the same, and Kadr knows its checksum.
//!
//! Nothing is downloaded before the user agreed: an interface asks once,
//! saying what, from where and how large ([`VideoTool::download_size_in_bytes`]).

use std::env::consts::{ARCH, EXE_SUFFIX, OS};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, TryLockError};
use std::thread;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::download::{SoundFetchError, SoundProgress};
use crate::web::{AllowedHosts, ByteRange, Patience, WebClient};

/// Where the latest yt-dlp is, under GitHub's address.
const READER_FOLDER: &str = "yt-dlp/yt-dlp/releases/latest/download";
/// The checksums of every file of a yt-dlp release.
const READER_CHECKSUMS: &str = "SHA2-256SUMS";
/// Where the QuickJS-ng that Kadr knows is.
const ENGINE_FOLDER: &str = "quickjs-ng/quickjs/releases/download/v0.19.0";
/// Neither program comes near it.
const LARGEST_PROGRAM_IN_BYTES: u64 = 120 * 1024 * 1024;
/// How often a wait looks whether it is over, or no longer wanted.
const WAIT_STEP: Duration = Duration::from_millis(100);
/// How long an antivirus may hold a file just written before giving up on it.
const LONGEST_HOLD: Duration = Duration::from_secs(5);
/// Two links that failed together update the program once.
const JUST_UPDATED: Duration = Duration::from_secs(120);

/// The files of a computer.
#[derive(Debug, Clone, Copy)]
struct Programs {
    /// yt-dlp's file, and about how large it is.
    reader: &'static str,
    reader_size_in_bytes: u64,
    /// QuickJS-ng's file, its size and its checksum.
    engine: &'static str,
    engine_size_in_bytes: u64,
    engine_sha256: &'static str,
}

/// The files for this computer, `None` when yt-dlp has none for it.
fn programs_for_this_computer() -> Option<Programs> {
    Some(match (OS, ARCH) {
        ("windows", "x86_64") => Programs {
            reader: "yt-dlp.exe",
            reader_size_in_bytes: 23_676_803,
            ..WINDOWS_ENGINE
        },
        ("windows", "aarch64") => Programs {
            reader: "yt-dlp_arm64.exe",
            reader_size_in_bytes: 22_899_179,
            ..WINDOWS_ENGINE
        },
        ("macos", "aarch64") => Programs {
            reader: "yt-dlp_macos",
            reader_size_in_bytes: 37_929_376,
            engine: "qjs-darwin-arm64",
            engine_size_in_bytes: 1_414_128,
            engine_sha256: "7d5cb645b74e3c3f69b5b3b1c0467851d8d6e597c6edff12f60492a5af09e662",
        },
        ("macos", "x86_64") => Programs {
            reader: "yt-dlp_macos",
            reader_size_in_bytes: 37_929_376,
            engine: "qjs-darwin-x86_64",
            engine_size_in_bytes: 1_236_048,
            engine_sha256: "e1238931b00aa6957cd47d87708d01004c316be42e35bc973e54b519f75ea0a1",
        },
        ("linux", "x86_64") => Programs {
            reader: "yt-dlp_linux",
            reader_size_in_bytes: 41_443_808,
            engine: "qjs-linux-x86_64",
            engine_size_in_bytes: 2_813_896,
            engine_sha256: "a3ccc5e977de30b9441a9100fa07479f2e307330d9df6cd62dec0ea7e14393cb",
        },
        ("linux", "aarch64") => Programs {
            reader: "yt-dlp_linux_aarch64",
            reader_size_in_bytes: 40_853_744,
            engine: "qjs-linux-aarch64",
            engine_size_in_bytes: 2_795_320,
            engine_sha256: "c2169b136a273bd2663285eced4f6a192ed2d1786bc29e3e24b723dbd4ddbf12",
        },
        _ => return None,
    })
}

/// Windows on ARM runs it too.
const WINDOWS_ENGINE: Programs = Programs {
    reader: "",
    reader_size_in_bytes: 0,
    engine: "qjs-windows-x86_64.exe",
    engine_size_in_bytes: 1_979_896,
    engine_sha256: "b1315b129faab4fd7fa466946289f33446917476e86cbb5ad523124318e6628c",
};

/// The programs that read a video's link, in a folder of Kadr's.
pub struct VideoTool {
    folder: PathBuf,
    /// yt-dlp and QuickJS-ng, in the folder.
    reader: PathBuf,
    engine: PathBuf,
    web: WebClient,
    /// GitHub's address.
    site: String,
    /// Held while the programs are downloaded.
    installing: Mutex<()>,
    /// Shared by the runs of yt-dlp, and held alone to replace it: Windows
    /// refuses to replace a program that runs, which would also read half of
    /// itself from the new one elsewhere.
    running: RwLock<()>,
}

impl VideoTool {
    /// The programs kept in `folder`, made when they are downloaded. Deleting it
    /// loses nothing: Kadr asks for them again.
    pub fn new(folder: PathBuf) -> Self {
        Self::build(
            folder,
            WebClient::new(AllowedHosts::VideoToolSites, Patience::USUAL),
            "https://github.com".to_string(),
        )
    }

    /// The same, with GitHub played by a server of this computer, for tests: the
    /// folder `github.com` of `http://127.0.0.1:<port>`.
    pub fn on_local_server(folder: PathBuf, port: u16) -> Self {
        let patience = Patience {
            // Windows takes two seconds to say that nobody listens at a port.
            connection: Duration::from_secs(5),
            answer: Duration::from_secs(10),
            silence: Duration::from_secs(2),
        };
        Self::build(
            folder,
            WebClient::new(AllowedHosts::ThisComputer { port }, patience),
            format!("http://127.0.0.1:{port}/github.com"),
        )
    }

    /// A program of the tests in place of yt-dlp, already there: `reader`, that
    /// stands in `folder`. Nothing can be downloaded.
    pub fn stand_in(folder: PathBuf, reader: PathBuf) -> Self {
        Self {
            engine: reader.clone(),
            reader,
            ..Self::on_local_server(folder, 0)
        }
    }

    fn build(folder: PathBuf, web: WebClient, site: String) -> Self {
        Self {
            reader: folder.join(format!("yt-dlp{EXE_SUFFIX}")),
            engine: folder.join(format!("qjs{EXE_SUFFIX}")),
            folder,
            web,
            site,
            installing: Mutex::default(),
            running: RwLock::default(),
        }
    }

    /// Whether the programs are there.
    pub fn is_installed(&self) -> bool {
        self.reader.is_file() && self.engine.is_file()
    }

    /// About how much [`Self::install`] receives, to say before asking. `None`
    /// when no program exists for this computer.
    pub fn download_size_in_bytes(&self) -> Option<u64> {
        programs_for_this_computer()
            .map(|programs| programs.reader_size_in_bytes + programs.engine_size_in_bytes)
    }

    /// How long ago yt-dlp was downloaded, `None` when it is not there.
    pub fn age(&self) -> Option<Duration> {
        let written = fs::metadata(&self.reader).ok()?.modified().ok()?;
        // A clock set back gives a date to come: just downloaded, then.
        Some(
            SystemTime::now()
                .duration_since(written)
                .unwrap_or_default(),
        )
    }

    /// Downloads the programs that are missing, telling `on_progress` how far it
    /// is. Call it only once the user agreed. Another call waits for this one.
    ///
    /// # Errors
    ///
    /// When GitHub fails, a file is not the one announced
    /// ([`SoundFetchError::Refused`]), nobody wants it any more, or the folder
    /// cannot be written. What was there stays then.
    pub fn install(
        &self,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<(), SoundFetchError> {
        let _turn = self.wait_for_a_turn(wanted)?;
        if self.is_installed() {
            return Ok(());
        }
        let programs = programs_for_this_computer().ok_or_else(|| {
            SoundFetchError::Refused(format!("yt-dlp has no program for {OS} on {ARCH}"))
        })?;
        fs::create_dir_all(&self.folder)?;
        let mut received_before = 0;
        if !self.engine.is_file() {
            let file = Announced {
                address: format!("{}/{ENGINE_FOLDER}/{}", self.site, programs.engine),
                sha256: programs.engine_sha256.to_string(),
            };
            let total = programs.engine_size_in_bytes + programs.reader_size_in_bytes;
            received_before = self.receive(&file, &self.engine, wanted, &mut |received, _| {
                on_progress(SoundProgress {
                    received_bytes: received,
                    total_bytes: Some(total),
                });
            })?;
        }
        self.receive_reader(programs, received_before, wanted, on_progress)
    }

    /// Takes yt-dlp's latest version in place of the one that is there.
    ///
    /// # Errors
    ///
    /// Those of [`Self::install`]: the version that was there stays then.
    pub fn update(
        &self,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<(), SoundFetchError> {
        if !self.is_installed() {
            return self.install(wanted, on_progress);
        }
        let _turn = self.wait_for_a_turn(wanted)?;
        if self.age().is_some_and(|age| age < JUST_UPDATED) {
            return Ok(());
        }
        let programs = programs_for_this_computer().ok_or_else(|| {
            SoundFetchError::Refused(format!("yt-dlp has no program for {OS} on {ARCH}"))
        })?;
        self.receive_reader(programs, 0, wanted, on_progress)
    }

    pub(crate) fn reader_path(&self) -> &Path {
        &self.reader
    }

    pub(crate) fn engine_path(&self) -> &Path {
        &self.engine
    }

    /// Keeps yt-dlp as it is while it runs.
    pub(crate) fn keep_while_running(&self) -> RwLockReadGuard<'_, ()> {
        self.running.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where yt-dlp keeps what it learnt of YouTube's pages.
    pub(crate) fn cache_path(&self) -> PathBuf {
        self.folder.join("cache")
    }

    fn wait_for_a_turn(
        &self,
        wanted: &dyn Fn() -> bool,
    ) -> Result<MutexGuard<'_, ()>, SoundFetchError> {
        loop {
            if !wanted() {
                return Err(SoundFetchError::Stopped);
            }
            match self.installing.try_lock() {
                Ok(turn) => return Ok(turn),
                // It protects nothing that a panic could leave half done.
                Err(TryLockError::Poisoned(turn)) => return Ok(turn.into_inner()),
                Err(TryLockError::WouldBlock) => thread::sleep(WAIT_STEP),
            }
        }
    }

    /// Runs `replace` once yt-dlp no longer runs.
    fn once_nothing_runs<T>(
        &self,
        wanted: &dyn Fn() -> bool,
        replace: impl FnOnce() -> io::Result<T>,
    ) -> Result<T, SoundFetchError> {
        let _alone = loop {
            if !wanted() {
                return Err(SoundFetchError::Stopped);
            }
            match self.running.try_write() {
                Ok(alone) => break alone,
                Err(TryLockError::Poisoned(alone)) => break alone.into_inner(),
                Err(TryLockError::WouldBlock) => thread::sleep(WAIT_STEP),
            }
        };
        Ok(replace()?)
    }

    fn receive_reader(
        &self,
        programs: Programs,
        received_before: u64,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<(), SoundFetchError> {
        let checksums = self.web.text(
            &format!("{}/{READER_FOLDER}/{READER_CHECKSUMS}", self.site),
            wanted,
        )?;
        let file = Announced {
            address: format!("{}/{READER_FOLDER}/{}", self.site, programs.reader),
            sha256: checksum_of(&checksums, programs.reader).ok_or_else(|| {
                SoundFetchError::Refused(format!(
                    "yt-dlp's release has no checksum for {}",
                    programs.reader
                ))
            })?,
        };
        self.receive(&file, &self.reader, wanted, &mut |received, total| {
            on_progress(SoundProgress {
                received_bytes: received_before + received,
                total_bytes: total.map(|total| received_before + total),
            });
        })
        .map(|_| ())
    }

    /// Receives `file` beside `path`, checks it, then gives it its place.
    /// Returns its length.
    fn receive(
        &self,
        file: &Announced,
        path: &Path,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<u64, SoundFetchError> {
        let mut part = path.as_os_str().to_os_string();
        part.push(".part");
        let part = PathBuf::from(part);
        let received = self
            .receive_checked(file, &part, wanted, on_progress)
            .and_then(|length| {
                make_executable(&part)?;
                self.once_nothing_runs(wanted, || put_in_place(&part, path))?;
                Ok(length)
            });
        if received.is_err() {
            let _ = fs::remove_file(&part);
        }
        received
    }

    fn receive_checked(
        &self,
        file: &Announced,
        part: &Path,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<u64, SoundFetchError> {
        let mut written = File::create(part)?;
        let mut answer = self.web.ask(&file.address, ByteRange::Whole, wanted)?;
        let total = answer.head.file_size_in_bytes;
        let mut hasher = Sha256::new();
        let mut length = 0;
        on_progress(length, total);
        while let Some(piece) = answer.next_piece(wanted)? {
            length += piece.len() as u64;
            if length > LARGEST_PROGRAM_IN_BYTES {
                return Err(SoundFetchError::Refused(
                    "the program is far too large".to_string(),
                ));
            }
            hasher.update(&piece);
            written.write_all(&piece)?;
            on_progress(length, total);
        }
        written.sync_all()?;
        let received = hexadecimal(&hasher.finalize());
        if received != file.sha256 {
            return Err(SoundFetchError::Refused(format!(
                "{} is not the file announced (SHA-256 {received} instead of {})",
                file.address, file.sha256
            )));
        }
        Ok(length)
    }
}

/// A file to receive, and the checksum it must have.
struct Announced {
    address: String,
    sha256: String,
}

/// The checksum of the file `name` in a list of `<checksum>  <name>` lines.
fn checksum_of(checksums: &str, name: &str) -> Option<String> {
    checksums.lines().find_map(|line| {
        let (checksum, file) = line.split_once(char::is_whitespace)?;
        let is_checksum =
            checksum.len() == 64 && checksum.bytes().all(|sign| sign.is_ascii_hexdigit());
        (is_checksum && file.trim().trim_start_matches('*') == name)
            .then(|| checksum.to_ascii_lowercase())
    })
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Gives `part` the name `path`, in place of what is there. An antivirus may
/// be looking at either: it is asked again for a few seconds.
fn put_in_place(part: &Path, path: &Path) -> io::Result<()> {
    let mut waited = Duration::ZERO;
    loop {
        match fs::rename(part, path) {
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied && waited < LONGEST_HOLD =>
            {
                thread::sleep(WAIT_STEP);
                waited += WAIT_STEP;
            }
            result => return result,
        }
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

/// Windows runs a file for its name.
#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn make_executable(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use super::*;

    #[test]
    fn a_checksum_is_found_by_the_file_s_whole_name() {
        let windows = "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6";
        let checksums = format!(
            "{}  yt-dlp\n{}  yt-dlp.exe\nnot a checksum  yt-dlp_macos\n",
            "0".repeat(64),
            windows.to_uppercase()
        );
        assert_eq!(
            checksum_of(&checksums, "yt-dlp.exe").as_deref(),
            Some(windows)
        );
        assert_eq!(checksum_of(&checksums, "yt-dlp_macos"), None);
        assert_eq!(checksum_of(&checksums, "yt-dlp_linux"), None);
    }

    #[test]
    fn yt_dlp_is_replaced_once_nothing_runs_it() {
        let tool = VideoTool::on_local_server(PathBuf::new(), 0);
        let looks = AtomicU32::new(0);
        let is_replaced = AtomicBool::new(false);
        let still_wanted = || {
            looks.fetch_add(1, Ordering::SeqCst);
            true
        };
        thread::scope(|scope| {
            let running = tool.keep_while_running();
            let update = scope.spawn(|| {
                tool.once_nothing_runs(&still_wanted, || {
                    is_replaced.store(true, Ordering::SeqCst);
                    Ok(())
                })
            });
            while looks.load(Ordering::SeqCst) < 3 {
                thread::sleep(Duration::from_millis(5));
            }
            assert!(!is_replaced.load(Ordering::SeqCst));
            drop(running);
            update.join().unwrap().unwrap();
        });
        assert!(is_replaced.load(Ordering::SeqCst));

        let _running = tool.keep_while_running();
        let stopped = tool.once_nothing_runs(&|| false, || Ok(()));
        assert!(matches!(stopped, Err(SoundFetchError::Stopped)));
    }

    #[test]
    fn the_computers_kadr_is_built_for_have_their_programs() {
        let programs = programs_for_this_computer().unwrap();
        assert!(programs.reader.starts_with("yt-dlp"));
        assert!(programs.engine.starts_with("qjs-"));
        assert_eq!(programs.engine_sha256.len(), 64);
    }
}

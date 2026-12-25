//! Receiving a chosen sound: its first seconds to listen to, or its whole file.
//!
//! Only MP3 is accepted, and only when the site says it is a sound and the
//! first bytes agree: a page that explains an error is never kept as a sound.
//!
//! A whole file is written as `<name>.part` in the cache folder. A download
//! that is stopped or cut keeps that file, and the next one of the same sound
//! goes on from there; so does one started from the bytes already listened to.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::cache::short_name_of;
use crate::found_sound::{FoundSound, SoundKind, SoundSite};
use crate::web::{AnswerHead, ByteRange, WebAnswer, WebClient, WebError};

/// The largest files accepted.
const LARGEST_MUSIC_IN_BYTES: u64 = 40 * 1024 * 1024;
const LARGEST_EFFECT_IN_BYTES: u64 = 15 * 1024 * 1024;
/// How much of a piece of music is fetched to listen to it: 45 seconds to a
/// minute and a half.
const LISTENED_MUSIC_IN_BYTES: u64 = 1_500_000;
/// Folder of the files being received inside the cache folder.
const DOWNLOADS_FOLDER_NAME: &str = "downloads";
/// A file nobody went on with for this long is removed.
const ABANDONED_AFTER: Duration = Duration::from_secs(24 * 3600);

/// Why a sound could not be fetched.
#[derive(Debug, thiserror::Error)]
pub enum SoundFetchError {
    /// The computer has no connection.
    #[error("no connection: {0}")]
    Offline(String),
    /// The site is busy, or does not answer.
    #[error("{0}")]
    Busy(String),
    /// The connection was cut in the middle: asking again goes on from there.
    #[error("{0}")]
    Interrupted(String),
    /// The file is not an MP3 sound Kadr accepts.
    #[error("{0}")]
    Refused(String),
    /// Nobody wants it any more.
    #[error("stopped")]
    Stopped,
    /// The file could not be written.
    #[error("{0}")]
    File(#[from] io::Error),
}

impl From<WebError> for SoundFetchError {
    fn from(error: WebError) -> Self {
        match error {
            WebError::Offline(message) => Self::Offline(message),
            WebError::Busy(message) => Self::Busy(message),
            WebError::Interrupted(message) => Self::Interrupted(message),
            WebError::Refused(message) => Self::Refused(message),
            WebError::Stopped => Self::Stopped,
        }
    }
}

/// How far a download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundProgress {
    /// Bytes received, those of an earlier try included.
    pub received_bytes: u64,
    /// The file's length, when the site says.
    pub total_bytes: Option<u64>,
}

/// The start of a sound, or all of it, fetched to be listened to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardSound {
    /// MP3 bytes, from the file's first.
    pub bytes: Vec<u8>,
    /// Whether they are the whole file.
    pub is_whole: bool,
}

/// Fetches the start of `sound` when it is music, all of it when it is an
/// effect.
pub(crate) fn fetch_to_listen(
    web: &WebClient,
    sound: &FoundSound,
    wanted: &dyn Fn() -> bool,
) -> Result<HeardSound, SoundFetchError> {
    let (range, most) = match sound.kind {
        SoundKind::Music => (
            ByteRange::First(LISTENED_MUSIC_IN_BYTES),
            LISTENED_MUSIC_IN_BYTES,
        ),
        SoundKind::Effects => (ByteRange::Whole, LARGEST_EFFECT_IN_BYTES),
    };
    let mut answer = web.ask(&sound.audio_url, range, wanted)?;
    check_head(&answer.head, sound)?;
    let mut bytes: Vec<u8> = Vec::new();
    // A site may ignore the range and send everything: enough is enough.
    let mut is_at_the_end = false;
    while (bytes.len() as u64) < most {
        match answer.next_piece(wanted)? {
            Some(piece) => bytes.extend(piece),
            None => {
                is_at_the_end = true;
                break;
            }
        }
    }
    if !starts_like_an_mp3(&bytes) {
        return Err(not_a_sound());
    }
    let received = bytes.len() as u64;
    let is_whole = match answer.head.file_size_in_bytes {
        Some(size) => size == received,
        None => is_at_the_end,
    };
    if sound.kind == SoundKind::Effects && !is_whole {
        return Err(if is_at_the_end {
            SoundFetchError::Interrupted("the file was cut".to_string())
        } else {
            too_large()
        });
    }
    Ok(HeardSound { bytes, is_whole })
}

/// Files being received, in the cache folder.
#[derive(Debug)]
pub(crate) struct Downloads {
    folder: PathBuf,
}

impl Downloads {
    pub(crate) fn new(cache_folder: &Path) -> Self {
        Self {
            folder: cache_folder.join(DOWNLOADS_FOLDER_NAME),
        }
    }

    /// Fetches the whole file of `sound`, going on from what an earlier try or
    /// `heard` gives, and returns where it is. The caller moves it, or calls
    /// [`Self::forget`].
    pub(crate) fn fetch(
        &self,
        web: &WebClient,
        sound: &FoundSound,
        heard: Option<&HeardSound>,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<PathBuf, SoundFetchError> {
        fs::create_dir_all(&self.folder)?;
        self.remove_abandoned();
        let path = self.path_of(sound);
        let mut part = PartFile::open(&path)?;
        if let Some(heard) = heard {
            if heard.is_whole || heard.bytes.len() as u64 > part.length {
                part.restart_with(&heard.bytes)?;
            }
            if heard.is_whole {
                part.file.sync_all()?;
                return Ok(path);
            }
        }
        let range = match part.length {
            0 => ByteRange::Whole,
            length => ByteRange::From(length),
        };
        let mut answer = web.ask(&sound.audio_url, range, wanted)?;
        check_head(&answer.head, sound)?;
        if answer.head.starts_at_byte != part.length {
            if answer.head.starts_at_byte != 0 {
                // Neither what was asked nor the whole file: ask for all of it.
                answer = web.ask(&sound.audio_url, ByteRange::Whole, wanted)?;
                check_head(&answer.head, sound)?;
            }
            part.restart_with(&[])?;
        }
        let received = part.receive(&mut answer, sound, wanted, on_progress);
        if let Err(SoundFetchError::Refused(_)) = received {
            // Not a sound: nothing to go on with.
            drop(part);
            self.forget(sound);
        }
        received.map(|()| path)
    }

    /// Removes what was received of `sound`.
    pub(crate) fn forget(&self, sound: &FoundSound) {
        let _ = fs::remove_file(self.path_of(sound));
    }

    fn path_of(&self, sound: &FoundSound) -> PathBuf {
        self.folder
            .join(format!("{}.part", short_name_of(&sound.id)))
    }

    /// Removes the files nobody went on with.
    fn remove_abandoned(&self) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        for entry in entries.flatten() {
            let is_abandoned = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|written| SystemTime::now().duration_since(written).ok())
                .is_some_and(|age| age > ABANDONED_AFTER);
            if is_abandoned {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// A `.part` file, open at its end.
struct PartFile {
    file: File,
    length: u64,
    /// Whether its first bytes are an MP3's.
    is_checked: bool,
}

impl PartFile {
    /// Opens what an earlier try left, if it starts as an MP3 does.
    fn open(path: &Path) -> io::Result<Self> {
        // Not `append`: Windows then refuses to empty the file.
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let mut start = Vec::new();
        Read::by_ref(&mut file)
            .take(MP3_START_IN_BYTES as u64)
            .read_to_end(&mut start)?;
        let mut part = Self {
            length: file.seek(SeekFrom::End(0))?,
            file,
            is_checked: starts_like_an_mp3(&start),
        };
        if !part.is_checked {
            part.restart_with(&[])?;
        }
        Ok(part)
    }

    /// Empties the file, then writes `bytes`.
    fn restart_with(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.file.write_all(bytes)?;
        self.length = bytes.len() as u64;
        self.is_checked = starts_like_an_mp3(bytes);
        Ok(())
    }

    /// Adds the answer's bytes, checking the type of the first and the length
    /// of all.
    fn receive(
        &mut self,
        answer: &mut WebAnswer,
        sound: &FoundSound,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<(), SoundFetchError> {
        let total_bytes = answer.head.file_size_in_bytes;
        on_progress(SoundProgress {
            received_bytes: self.length,
            total_bytes,
        });
        while let Some(mut piece) = answer.next_piece(wanted)? {
            // A first piece shorter than the start of an MP3 waits for the next.
            while !self.is_checked && piece.len() < MP3_START_IN_BYTES {
                match answer.next_piece(wanted)? {
                    Some(more) => piece.extend(more),
                    None => break,
                }
            }
            if !self.is_checked && !starts_like_an_mp3(&piece) {
                return Err(not_a_sound());
            }
            self.is_checked = true;
            self.length += piece.len() as u64;
            if self.length > largest_size_of(sound.kind)
                || total_bytes.is_some_and(|total| self.length > total)
            {
                return Err(too_large());
            }
            self.file.write_all(&piece)?;
            on_progress(SoundProgress {
                received_bytes: self.length,
                total_bytes,
            });
        }
        if !self.is_checked {
            return Err(not_a_sound());
        }
        if total_bytes.is_some_and(|total| self.length < total) {
            return Err(SoundFetchError::Interrupted("the file was cut".to_string()));
        }
        self.file.sync_all()?;
        Ok(())
    }
}

fn largest_size_of(kind: SoundKind) -> u64 {
    match kind {
        SoundKind::Music => LARGEST_MUSIC_IN_BYTES,
        SoundKind::Effects => LARGEST_EFFECT_IN_BYTES,
    }
}

/// Checks what the site says of the file before receiving it.
fn check_head(head: &AnswerHead, sound: &FoundSound) -> Result<(), SoundFetchError> {
    let is_sound = head.content_type.starts_with("audio/")
        // Incompetech gives every file as unknown bytes.
        || (sound.source == SoundSite::Incompetech
            && head.content_type == "application/octet-stream");
    if !is_sound {
        return Err(SoundFetchError::Refused(format!(
            "the site gives \"{}\" instead of a sound",
            head.content_type
        )));
    }
    if head
        .file_size_in_bytes
        .is_some_and(|size| size > largest_size_of(sound.kind))
    {
        return Err(too_large());
    }
    Ok(())
}

/// How many bytes [`starts_like_an_mp3`] needs.
const MP3_START_IN_BYTES: usize = 4;

/// Whether `bytes` start as an MP3 file does: with an ID3 tag, or a frame's
/// header (11 bits set, then a layer, a bit rate and a sample rate that exist).
fn starts_like_an_mp3(bytes: &[u8]) -> bool {
    match bytes {
        [b'I', b'D', b'3', _, ..] => true,
        [0xFF, second, third, _, ..] => {
            let is_synchronised = second & 0b1110_0000 == 0b1110_0000;
            let version_exists = second & 0b0001_1000 != 0b0000_1000;
            let is_layer_three = second & 0b0000_0110 == 0b0000_0010;
            let bit_rate_exists = third >> 4 != 0b1111;
            let sample_rate_exists = third & 0b0000_1100 != 0b0000_1100;
            is_synchronised
                && version_exists
                && is_layer_three
                && bit_rate_exists
                && sample_rate_exists
        }
        _ => false,
    }
}

fn not_a_sound() -> SoundFetchError {
    SoundFetchError::Refused("the file received is not an MP3 sound".to_string())
}

fn too_large() -> SoundFetchError {
    SoundFetchError::Refused("the file is too large".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_mp3_is_told_from_a_page() {
        for start in [
            &b"ID3\x04rest"[..],
            b"\xFF\xFB\x90\x64",
            b"\xFF\xF3\x40\xC0",
        ] {
            assert!(starts_like_an_mp3(start), "{start:?}");
        }
        for start in [
            &b"<html>"[..],
            b"<!DOCTYPE",
            b"",
            b"ID",
            b"\xFF\xD8\xFF\xE0", // A JPEG picture.
            b"\xFF\xF1\x50\x80", // AAC.
            b"RIFF....WAVE",
            b"OggS",
        ] {
            assert!(!starts_like_an_mp3(start), "{start:?}");
        }
    }
}

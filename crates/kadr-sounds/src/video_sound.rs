//! What fetching a video's sound tells and gives, whoever reads the video's
//! page: yt-dlp on a computer (`video_reading.rs`), the app itself on a phone
//! (`video_pages.rs`).

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crate::download::{SoundFetchError, SoundProgress};
use crate::found_sound::FoundSound;
use crate::video_link::VideoFacts;

/// A longer video is refused: its sound would take minutes to turn into MP3.
pub const LONGEST_VIDEO: Duration = Duration::from_secs(2 * 3600);

/// Why a video's sound could not be fetched. The texts are those of what read
/// its page, in English.
#[derive(Debug, thiserror::Error)]
pub enum VideoSoundError {
    /// The device has no connection.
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
    /// The page was not understood: YouTube's pages probably changed.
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

impl From<SoundFetchError> for VideoSoundError {
    fn from(error: SoundFetchError) -> Self {
        match error {
            // Cut each time it was asked again: the connection is to blame.
            SoundFetchError::Offline(message) | SoundFetchError::Interrupted(message) => {
                Self::Offline(message)
            }
            SoundFetchError::Busy(message) => Self::Busy(message),
            SoundFetchError::Refused(message) => Self::NotUnderstood(message),
            SoundFetchError::Stopped => Self::Stopped,
            SoundFetchError::File(error) => Self::File(error),
        }
    }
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

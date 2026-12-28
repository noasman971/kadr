//! Music and sound effects anyone may put in a video, found by typing a genre,
//! a mood or a noise.
//!
//! [`SoundLibrary`] asks three sites that need no account and no key:
//!
//! - [incompetech.com](https://incompetech.com), whose catalogue of 1,400 pieces
//!   is searched on the device;
//! - the [Internet Archive](https://archive.org), for the albums of Jamendo and
//!   the Free Music Archive, and for 3,800 sound effects whose names ship with
//!   this crate;
//! - [Wikimedia Commons](https://commons.wikimedia.org), for more effects.
//!
//! Only sounds under a Creative Commons licence that allows changes, or in the
//! public domain, are shown. [`SoundUse`] says what each allows, [`SoundCredit`]
//! writes the credit its author asks for.
//!
//! A [`VideoLink`] is the other way in: the link of a YouTube video, whose sound
//! is fetched by yt-dlp (decision record 0161), a free program that `VideoTool`
//! downloads once the user agreed. Not on Android, which cannot run it.
//!
//! Nothing here knows a project, a codec or an interface. The file `web.rs` is
//! the only one that opens a connection, and only to the sites above and to
//! GitHub for yt-dlp; the words typed are the only thing sent. yt-dlp itself
//! asks YouTube for the video of the link, and nothing else.

mod cache;
mod credits;
mod download;
mod found_sound;
mod library;
mod licence;
mod query;
mod ranking;
mod sources;
mod text;
mod video_link;
#[cfg(not(target_os = "android"))]
mod video_reading;
#[cfg(not(target_os = "android"))]
mod video_tool;
mod vocabulary;
mod web;

pub use credits::SoundCredit;
pub use download::{HeardSound, SoundFetchError, SoundProgress};
pub use found_sound::{FoundSound, SoundKind, SoundSite};
pub use library::{SoundLibrary, SoundSearchEvent, SoundSearchPage};
pub use licence::{SoundLicence, SoundUse};
pub use query::SoundQuery;
pub use sources::SourceTrouble;
pub use video_link::{VideoFacts, VideoLink};
#[cfg(not(target_os = "android"))]
pub use video_reading::{LONGEST_VIDEO, ReceivedVideoSound, VideoSoundError, VideoSoundStep};
#[cfg(not(target_os = "android"))]
pub use video_tool::VideoTool;

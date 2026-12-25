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
//! Nothing here knows a project, a codec or an interface. The file `web.rs` is
//! the only one that opens a connection, and only to the sites above; the words
//! typed are the only thing sent.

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
mod vocabulary;
mod web;

pub use credits::SoundCredit;
pub use download::{HeardSound, SoundFetchError, SoundProgress};
pub use found_sound::{FoundSound, SoundKind, SoundSite};
pub use library::{SoundLibrary, SoundSearchEvent, SoundSearchPage};
pub use licence::{SoundLicence, SoundUse};
pub use query::SoundQuery;
pub use sources::SourceTrouble;

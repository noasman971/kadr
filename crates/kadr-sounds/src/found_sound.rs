//! A sound found on one of the sites.

use serde::{Deserialize, Serialize};

use crate::licence::{SoundLicence, SoundUse};
use crate::text::{readable_line, words_of};

/// What is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SoundKind {
    /// Pieces of music.
    Music,
    /// Noises: applause, thunder, a door.
    Effects,
}

/// The sites Kadr asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SoundSite {
    /// incompetech.com: Kevin MacLeod's music.
    Incompetech,
    /// archive.org: albums published on Jamendo and the Free Music Archive,
    /// and the USC sound effects.
    InternetArchive,
    /// commons.wikimedia.org: sound effects.
    WikimediaCommons,
    /// youtube.com: the sound of a video whose link was given. Never searched.
    YouTube,
}

/// A sound found, with everything an interface shows of it. The address of its
/// file never leaves the back end: an interface names a sound by its `id`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundSound {
    /// Its name among all the sites: `incompetech:USUAN1100406`.
    pub id: String,
    /// Its title.
    pub title: String,
    /// Who made it.
    pub author: String,
    /// How long it lasts, when the site says.
    #[serde(rename = "durationSeconds")]
    pub duration_in_seconds: Option<f64>,
    /// How large its file is, when the site says.
    #[serde(rename = "sizeBytes")]
    pub size_in_bytes: Option<u64>,
    /// Music or an effect.
    pub kind: SoundKind,
    /// Its genres and moods.
    pub tags: Vec<String>,
    /// What its licence allows.
    #[serde(rename = "use")]
    pub allowed_use: SoundUse,
    /// The licence's short name: "CC BY 3.0".
    pub licence_name: String,
    /// The address of the licence's text.
    pub licence_url: String,
    /// The page that presents it.
    pub page_url: String,
    /// The site it comes from.
    pub source: SoundSite,
    /// Where its MP3 file is.
    #[serde(skip)]
    pub(crate) audio_url: String,
}

/// What a source knows of a sound; [`FoundSoundParts::into_sound`] cleans what
/// was written by others.
pub(crate) struct FoundSoundParts<'a> {
    pub(crate) id: String,
    pub(crate) title: &'a str,
    pub(crate) author: &'a str,
    pub(crate) duration_in_seconds: Option<f64>,
    pub(crate) size_in_bytes: Option<u64>,
    pub(crate) kind: SoundKind,
    pub(crate) tags: Vec<String>,
    pub(crate) licence: SoundLicence,
    pub(crate) page_url: String,
    pub(crate) source: SoundSite,
    pub(crate) audio_url: String,
}

impl FoundSoundParts<'_> {
    /// The sound, its title and author on one readable line, or `None` without
    /// a title or an author: its credit could not be written.
    pub(crate) fn into_sound(self) -> Option<FoundSound> {
        let author = readable_line(self.author);
        let title = without_author(&readable_line(self.title), &author);
        if words_of(&title).is_empty() || author.is_empty() {
            return None;
        }
        Some(FoundSound {
            id: self.id,
            title,
            author,
            duration_in_seconds: self.duration_in_seconds,
            size_in_bytes: self.size_in_bytes,
            kind: self.kind,
            tags: self.tags,
            allowed_use: self.licence.allowed_use,
            licence_name: self.licence.name,
            licence_url: self.licence.url,
            page_url: self.page_url,
            source: self.source,
            audio_url: self.audio_url,
        })
    }
}

/// `title` without its author's name in front: "Moonwalk - Night Shift" by
/// Moonwalk is "Night Shift".
fn without_author(title: &str, author: &str) -> String {
    let rest = title
        .get(..author.len())
        .filter(|start| !author.is_empty() && start.eq_ignore_ascii_case(author))
        .map(|_| title[author.len()..].trim_start())
        .and_then(|rest| rest.strip_prefix(['-', '–', '—', ':']))
        .map(str::trim);
    match rest {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => title.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_author_is_not_said_twice() {
        assert_eq!(
            without_author("Moonwalk - Night Shift", "Moonwalk"),
            "Night Shift"
        );
        assert_eq!(without_author("Z Asmut- Sad", "Z Asmut"), "Sad");
        assert_eq!(without_author("Moonwalker", "Moonwalk"), "Moonwalker");
        assert_eq!(without_author("Moonwalk", "Moonwalk"), "Moonwalk");
        assert_eq!(without_author("Été - Nuit", "É"), "Été - Nuit");
        assert_eq!(without_author("Nuit", ""), "Nuit");
    }
}

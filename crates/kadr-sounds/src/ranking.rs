//! Which sounds answer a search, in what order, and which are left out.

use std::collections::HashSet;

use crate::found_sound::{FoundSound, SoundKind};
use crate::query::{SoundQuery, WantedWord};
use crate::text::compared_words_of;

/// What a word found in each place is worth.
const TITLE_POINTS: u32 = 3;
const TAG_POINTS: u32 = 2;
const DESCRIPTION_POINTS: u32 = 1;

/// Titles holding one of these are left out of music: songs that nobody had the
/// right to give away hide behind them.
const REFUSED_IN_MUSIC_TITLES: &[&[&str]] = &[
    &["type", "beat"],
    &["playlist"],
    &["podcast"],
    &["remix"],
    &["cover"],
    &["feat"],
    &["ft"],
    &["mixtape"],
    &["full", "album"],
];

/// What a sound says of itself, ready to be compared with a search.
#[derive(Debug, Clone, Default)]
pub(crate) struct ComparedText {
    title: Vec<String>,
    tags: Vec<String>,
    description: Vec<String>,
}

impl ComparedText {
    pub(crate) fn new(title: &str, tags: &str, description: &str) -> Self {
        Self {
            title: compared_words_of(title),
            tags: compared_words_of(tags),
            description: compared_words_of(description),
        }
    }

    /// How well it answers `query`: the best place each word was found in,
    /// added up. `None` when a word is nowhere.
    pub(crate) fn score_for(&self, query: &SoundQuery) -> Option<u32> {
        query
            .wanted_words
            .iter()
            .map(|wanted| {
                if says(&self.title, wanted) {
                    Some(TITLE_POINTS)
                } else if says(&self.tags, wanted) {
                    Some(TAG_POINTS)
                } else if says(&self.description, wanted) {
                    Some(DESCRIPTION_POINTS)
                } else {
                    None
                }
            })
            .sum()
    }
}

/// Whether `title` holds every word looked for.
pub(crate) fn title_says_all(title: &str, query: &SoundQuery) -> bool {
    let words = compared_words_of(title);
    query.wanted_words.iter().all(|wanted| says(&words, wanted))
}

/// Whether `words` hold `wanted` in one of its spellings, as whole words.
fn says(words: &[String], wanted: &WantedWord) -> bool {
    wanted
        .spellings
        .iter()
        .any(|spelling| holds(words, &compared_words_of(spelling)))
}

/// Whether `part` is somewhere in `words`, in a row.
fn holds<Word: AsRef<str>>(words: &[String], part: &[Word]) -> bool {
    !part.is_empty()
        && words.windows(part.len()).any(|window| {
            window
                .iter()
                .zip(part)
                .all(|(word, wanted)| word == wanted.as_ref())
        })
}

/// Whether music called `title` is left out (see [`REFUSED_IN_MUSIC_TITLES`]).
pub(crate) fn is_refused_music(title: &str) -> bool {
    let words = compared_words_of(title);
    REFUSED_IN_MUSIC_TITLES
        .iter()
        .any(|refused| holds(&words, refused))
}

/// The rows of one search, in the order they are shown. A row shown never
/// moves: sounds that come later go under it.
///
/// Incompetech answers at once, the Internet Archive seconds later. The first
/// few pieces of Incompetech show immediately, the others wait to be mixed
/// with the Archive's, one of each in turn, or one author would fill the
/// first screen.
#[derive(Debug, Default)]
pub(crate) struct ResultRows {
    shown: HashSet<String>,
    waiting: std::collections::VecDeque<FoundSound>,
}

/// How many sounds of the fast source show before the others are known.
const ROWS_SHOWN_AT_ONCE: usize = 6;

impl ResultRows {
    /// The sounds of the source that answers at once: gives the rows to show
    /// now and keeps the others.
    pub(crate) fn take_fast_results(&mut self, sounds: Vec<FoundSound>) -> Vec<FoundSound> {
        self.waiting.extend(sounds);
        let mut rows = Vec::new();
        while rows.len() < ROWS_SHOWN_AT_ONCE {
            match self.next_waiting() {
                Some(sound) => rows.push(sound),
                None => break,
            }
        }
        rows
    }

    /// Sounds of a source that takes its time, each followed by one that waited.
    pub(crate) fn take_slow_results(&mut self, sounds: Vec<FoundSound>) -> Vec<FoundSound> {
        let mut rows = Vec::new();
        for sound in sounds {
            if self.is_new(&sound) {
                rows.push(sound);
                rows.extend(self.next_waiting());
            }
        }
        rows
    }

    /// Nothing else is coming: every sound that waited.
    pub(crate) fn remaining(&mut self) -> Vec<FoundSound> {
        std::iter::from_fn(|| self.next_waiting()).collect()
    }

    fn next_waiting(&mut self) -> Option<FoundSound> {
        while let Some(sound) = self.waiting.pop_front() {
            if self.is_new(&sound) {
                return Some(sound);
            }
        }
        None
    }

    /// Whether `sound` may be shown: no other row has its title and author, and
    /// its title does not hide a song.
    fn is_new(&mut self, sound: &FoundSound) -> bool {
        if sound.kind == SoundKind::Music && is_refused_music(&sound.title) {
            return false;
        }
        // The USC effects share one author and many names ("Explosion"): each
        // is another recording.
        let key = match sound.kind {
            SoundKind::Music => format!(
                "{}\n{}",
                compared_words_of(&sound.title).join(" "),
                compared_words_of(&sound.author).join(" ")
            ),
            SoundKind::Effects => sound.id.clone(),
        };
        self.shown.insert(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::found_sound::{FoundSoundParts, SoundSite};
    use crate::licence::SoundLicence;

    pub(crate) fn sound(title: &str, author: &str, kind: SoundKind) -> FoundSound {
        FoundSoundParts {
            id: format!("test:{title}/{author}"),
            title,
            author,
            duration_in_seconds: Some(60.0),
            size_in_bytes: None,
            kind,
            tags: Vec::new(),
            licence: SoundLicence::from_address("https://creativecommons.org/licenses/by/4.0/")
                .unwrap(),
            page_url: String::new(),
            source: SoundSite::Incompetech,
            audio_url: String::new(),
        }
        .into_sound()
        .unwrap()
    }

    fn titles(sounds: &[FoundSound]) -> Vec<&str> {
        sounds.iter().map(|sound| sound.title.as_str()).collect()
    }

    #[test]
    fn every_word_counts_where_it_is_best_found() {
        let query = SoundQuery::read("piano triste").unwrap();
        let score = |title, tags, description| {
            ComparedText::new(title, tags, description).score_for(&query)
        };
        assert_eq!(score("Sad Piano", "", ""), Some(6));
        assert_eq!(score("Rain", "Somber, Piano", ""), Some(4));
        assert_eq!(score("Rain", "Piano", "A sad piece"), Some(3));
        assert_eq!(score("Sad Song", "", ""), None);
        assert_eq!(score("Sadness of pianos", "", ""), None, "whole words only");
        let effect = SoundQuery::read("explosion").unwrap();
        assert_eq!(
            ComparedText::new("Big explosions", "", "").score_for(&effect),
            Some(3)
        );
    }

    #[test]
    fn titles_where_unlicensed_songs_hide_are_refused() {
        for title in [
            "Road | FREE TYPE BEAT | 2019",
            "Best Playlist 2020",
            "Blue (Remix)",
            "Hello - Cover",
            "Night feat. Someone",
            "Night (ft. Someone)",
            "Summer Mixtape",
            "Dreams [Full Album]",
        ] {
            assert!(is_refused_music(title), "{title}");
        }
        for title in [
            "Undercover Vampire Policeman",
            "Discover",
            "Typewriter beat",
        ] {
            assert!(!is_refused_music(title), "{title}");
        }
    }

    #[test]
    fn sources_are_mixed_and_a_row_shown_never_moves() {
        let music = |title: &str, author: &str| sound(title, author, SoundKind::Music);
        let mut rows = ResultRows::default();
        let fast = (1..=9).map(|n| music(&format!("K{n}"), "Kevin")).collect();
        let first = rows.take_fast_results(fast);
        assert_eq!(titles(&first), ["K1", "K2", "K3", "K4", "K5", "K6"]);
        let next = rows.take_slow_results(vec![
            music("A1", "Ann"),
            music("k1", "KEVIN"),
            music("A2 (Remix)", "Ann"),
            music("A3", "Ann"),
        ]);
        assert_eq!(titles(&next), ["A1", "K7", "A3", "K8"]);
        assert_eq!(titles(&rows.remaining()), ["K9"]);
        assert!(rows.remaining().is_empty());
    }

    #[test]
    fn two_effects_of_the_same_name_are_two_recordings() {
        let mut rows = ResultRows::default();
        let mut second = sound("Explosion", "USC", SoundKind::Effects);
        second.id = "other".to_string();
        let effects = vec![sound("Explosion", "USC", SoundKind::Effects), second];
        assert_eq!(rows.take_fast_results(effects).len(), 2);
    }
}

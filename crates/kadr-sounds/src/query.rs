//! What the user typed, made into words the sources can look for.

use crate::text::{compared_words_of, singular, words_of};
use crate::vocabulary::{LONGEST_ENTRY_IN_WORDS, is_filler, meaning_of};

/// The longest text looked at: more is a paste, not a search.
const LONGEST_QUERY_IN_WORDS: usize = 12;

/// One thing looked for, with every word that says it: `triste`, `sad`,
/// `somber`. Each is one word or a few ("drum and bass").
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WantedWord {
    /// The words, as they are written in a request: lower case, no accent, no
    /// punctuation, the one typed first.
    pub(crate) spellings: Vec<String>,
    /// The spellings as [`crate::ranking`] compares them, made once: a search
    /// compares them with thousands of titles.
    pub(crate) compared_spellings: Vec<Vec<String>>,
    /// The one to use where only one can be asked: the best known in English.
    pub(crate) english: String,
}

impl WantedWord {
    fn new(spellings: Vec<String>, english: String) -> Self {
        Self {
            compared_spellings: spellings
                .iter()
                .map(|spelling| compared_words_of(spelling))
                .collect(),
            spellings,
            english,
        }
    }

    /// A word the vocabulary does not know, looked for as it is.
    fn typed(word: &str) -> Self {
        Self::new(vec![word.to_string()], word.to_string())
    }
}

/// A search, ready for the sources. A sound answers it when it says every one
/// of its words, in any of their spellings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundQuery {
    pub(crate) wanted_words: Vec<WantedWord>,
    /// One of the words is a genre, a mood, an occasion or an instrument.
    pub(crate) names_a_style: bool,
}

impl SoundQuery {
    /// Reads what the user typed, in French or in English. `None` when it holds
    /// no word.
    pub fn read(typed: &str) -> Option<Self> {
        let mut words = words_of(typed);
        words.truncate(LONGEST_QUERY_IN_WORDS);
        let mut query = Self {
            wanted_words: Vec::new(),
            names_a_style: false,
        };
        let mut start = 0;
        while start < words.len() {
            start += query.take_words(&words[start..]);
        }
        if query.wanted_words.is_empty() {
            // Only words like "musique": better than nothing.
            query.wanted_words = words.iter().map(|word| WantedWord::typed(word)).collect();
        }
        (!query.wanted_words.is_empty()).then_some(query)
    }

    /// Whether what was typed looks like the name of a song: two words or more,
    /// none of them a genre or a mood.
    pub(crate) fn may_name_a_song(&self) -> bool {
        self.wanted_words.len() >= 2 && !self.names_a_style
    }

    /// Adds what the first words of `words` ask for, the longest entry of the
    /// vocabulary first ("feu d'artifice" before "feu"), and says how many
    /// words it took.
    fn take_words(&mut self, words: &[String]) -> usize {
        for count in (1..=LONGEST_ENTRY_IN_WORDS.min(words.len())).rev() {
            let taken = &words[..count];
            let compared: Vec<String> = taken
                .iter()
                .map(|word| singular(word).to_string())
                .collect();
            if let Some(meaning) = meaning_of(&compared) {
                let typed = taken.join(" ");
                let mut spellings = vec![typed.clone()];
                spellings.extend(
                    meaning
                        .english
                        .iter()
                        .filter(|word| **word != typed)
                        .map(|word| (*word).to_string()),
                );
                let english = meaning
                    .english
                    .first()
                    .map_or(typed, |word| (*word).to_string());
                self.wanted_words.push(WantedWord::new(spellings, english));
                self.names_a_style |= meaning.is_style;
                return count;
            }
        }
        if let Some(word) = words.first()
            && !is_filler(singular(word))
            && !is_filler(word)
        {
            self.wanted_words.push(WantedWord::typed(word));
        }
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocabulary::{all_entries, is_written_as_compared};

    fn spellings(typed: &str) -> Vec<Vec<String>> {
        SoundQuery::read(typed)
            .unwrap()
            .wanted_words
            .into_iter()
            .map(|word| word.spellings)
            .collect()
    }

    #[test]
    fn french_words_are_looked_for_in_english_too() {
        assert_eq!(
            spellings("Piano triste"),
            [
                vec!["piano"],
                vec!["triste", "sad", "somber", "melancholic"]
            ]
        );
        assert_eq!(
            spellings("Applaudissements")[0],
            [
                "applaudissements",
                "applause",
                "applaud",
                "applauding",
                "clapping",
                "clap"
            ]
        );
        assert_eq!(
            spellings("un bruit de tonnerre"),
            [vec!["tonnerre", "thunder", "thunderstorm"]]
        );
        let word = &SoundQuery::read("tonnerre").unwrap().wanted_words[0];
        assert_eq!(word.english, "thunder");
    }

    #[test]
    fn the_first_english_word_stands_for_its_row_the_others_for_themselves() {
        assert_eq!(spellings("sad")[0], ["sad", "somber", "melancholic"]);
        assert_eq!(spellings("melancholic"), [vec!["melancholic"]]);
        assert_eq!(spellings("Lo-Fi")[0], ["lofi", "chillhop"]);
        assert_eq!(
            spellings("Whoosh")[0],
            ["whoosh", "whooshing", "swish", "swoosh"]
        );
    }

    #[test]
    fn several_words_that_go_together_are_one_thing() {
        assert_eq!(
            spellings("feux d'artifice"),
            [vec!["feux d artifice", "fireworks", "firework"]]
        );
        assert_eq!(spellings("musique de jeu vidéo").len(), 1);
        assert_eq!(spellings("coup de feu")[0][1], "gunshot");
    }

    #[test]
    fn unknown_words_are_kept_as_typed_and_nothing_special_survives() {
        assert_eq!(spellings("zorglub"), [vec!["zorglub"]]);
        assert_eq!(
            spellings("title:(*) OR \\\"rm\""),
            [vec!["title"], vec!["or"], vec!["rm"]]
        );
        assert_eq!(spellings("musique"), [vec!["musique"]]);
        assert_eq!(SoundQuery::read("  ?! "), None);
        assert!(spellings(&"mot ".repeat(500)).len() <= LONGEST_QUERY_IN_WORDS);
    }

    #[test]
    fn a_songs_name_is_told_from_a_genre() {
        for song in ["djadja aya nakamura", "bad guy", "la vie en rose"] {
            assert!(SoundQuery::read(song).unwrap().may_name_a_song(), "{song}");
        }
        for style in ["piano triste", "epic", "rock années 80", "djadja"] {
            assert!(
                !SoundQuery::read(style).unwrap().may_name_a_song(),
                "{style}"
            );
        }
    }

    #[test]
    fn the_vocabulary_is_written_as_words_are_compared() {
        for entry in all_entries() {
            assert!(is_written_as_compared(entry), "{entry}");
            assert!(
                entry.split(' ').count() <= LONGEST_ENTRY_IN_WORDS,
                "{entry}"
            );
        }
    }
}

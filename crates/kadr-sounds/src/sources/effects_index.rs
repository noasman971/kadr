//! The USC sound effects library: about 3,800 effects of Hollywood studios,
//! from the 1930s to the 1980s, all CC0, on the Internet Archive.
//!
//! Their names ship with Kadr (`data/usc-effects.tsv`, written by
//! `scripts/build-sound-effects-index.py`): looking for one asks nobody, and
//! works without a connection. A file is only fetched to be listened to or
//! added.

use std::sync::OnceLock;

use super::{SoundSource, SoundSourceError, SourceSearch, page_of};
use crate::found_sound::{FoundSound, FoundSoundParts, SoundKind, SoundSite};
use crate::licence::{SoundLicence, SoundUse};
use crate::query::SoundQuery;
use crate::ranking::ComparedText;
use crate::text::percent_encoded_path;

const INDEX: &str = include_str!("../../data/usc-effects.tsv");
/// Who the effects come from.
const AUTHOR: &str = "USC Sound Effects Library";
/// Effects given for one page.
const EFFECTS_PER_PAGE: usize = 30;

/// One line of the index.
struct Effect {
    item: &'static str,
    file_name: &'static str,
    name: &'static str,
    category: &'static str,
    duration_in_seconds: Option<f64>,
    size_in_bytes: Option<u64>,
    text: ComparedText,
    /// Words in its name: "Rooster Crow" before "Farm with a Rooster and Hens".
    word_count: usize,
}

/// The effects whose names ship with Kadr.
pub(crate) struct EffectsIndex {
    /// `https://archive.org`.
    address: String,
}

impl EffectsIndex {
    pub(crate) fn new(address: String) -> Self {
        Self { address }
    }

    fn sound(&self, effect: &Effect) -> Option<FoundSound> {
        FoundSoundParts {
            id: format!("archive:{}/{}", effect.item, effect.file_name),
            title: effect.name,
            author: AUTHOR,
            duration_in_seconds: effect.duration_in_seconds,
            size_in_bytes: effect.size_in_bytes,
            kind: SoundKind::Effects,
            tags: vec![effect.category.to_string()],
            licence: SoundLicence {
                allowed_use: SoundUse::Free,
                name: "CC0 1.0".to_string(),
                url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            },
            page_url: format!("https://archive.org/details/{}", effect.item),
            source: SoundSite::InternetArchive,
            audio_url: format!(
                "{}/download/{}/{}",
                self.address,
                effect.item,
                percent_encoded_path(effect.file_name)
            ),
        }
        .into_sound()
    }
}

/// The index, read once.
fn effects() -> &'static [Effect] {
    static EFFECTS: OnceLock<Vec<Effect>> = OnceLock::new();
    EFFECTS.get_or_init(read_index)
}

fn read_index() -> Vec<Effect> {
    let mut effects = Vec::new();
    let (mut item, mut category) = ("", "");
    for line in INDEX.lines().filter(|line| !line.starts_with('#')) {
        if let Some(heading) = line.strip_prefix('@') {
            (item, category) = heading.split_once('\t').unwrap_or((heading, ""));
            continue;
        }
        let mut columns = line.split('\t');
        let (Some(file_name), Some(name)) = (columns.next(), columns.next()) else {
            continue;
        };
        // The folder of a file also says what it is: "LAUGHTER/CRWDLaff_…".
        let folder = file_name.rsplit_once('/').map_or("", |(folder, _)| folder);
        effects.push(Effect {
            item,
            file_name,
            name,
            category,
            duration_in_seconds: columns.next().and_then(|seconds| seconds.parse().ok()),
            size_in_bytes: columns.next().and_then(|size| size.parse().ok()),
            text: ComparedText::new(name, &format!("{category}, {folder}"), ""),
            word_count: name.split(' ').count(),
        });
    }
    effects
}

/// The effects that say every word of `query`, best first.
fn effects_for(query: &SoundQuery) -> Vec<&'static Effect> {
    let mut found: Vec<(u32, &Effect)> = effects()
        .iter()
        .filter_map(|effect| Some((effect.text.score_for(query)?, effect)))
        .collect();
    found.sort_by_key(|(score, effect)| (std::cmp::Reverse(*score), effect.word_count));
    found.into_iter().map(|(_, effect)| effect).collect()
}

impl SoundSource for EffectsIndex {
    fn site(&self) -> SoundSite {
        SoundSite::InternetArchive
    }

    fn search(
        &self,
        search: &SourceSearch<'_>,
        on_found: &mut dyn FnMut(Vec<FoundSound>),
    ) -> Result<bool, SoundSourceError> {
        let mut found = effects_for(search.query);
        // The other site takes seconds to say that it has nothing better.
        if found.is_empty()
            && let Some(simpler) = search.query.with_known_words_only()
        {
            found = effects_for(&simpler);
        }
        let (page, has_more) = page_of(found, search.page, EFFECTS_PER_PAGE);
        on_found(
            page.into_iter()
                .filter_map(|effect| self.sound(effect))
                .collect(),
        );
        Ok(has_more)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(typed: &str, page: u32) -> (Vec<String>, bool) {
        let query = SoundQuery::read(typed).unwrap();
        let mut titles = Vec::new();
        let has_more = EffectsIndex::new("https://archive.org".to_string())
            .search(
                &SourceSearch {
                    query: &query,
                    page,
                    shows_restricted: false,
                    wanted: &|| true,
                },
                &mut |sounds| titles.extend(sounds.into_iter().map(|sound| sound.title)),
            )
            .unwrap();
        (titles, has_more)
    }

    #[test]
    fn every_line_of_the_index_is_an_effect() {
        assert!(effects().len() > 3_500, "{}", effects().len());
        let index = EffectsIndex::new("https://archive.org".to_string());
        for effect in effects() {
            let sound = index
                .sound(effect)
                .unwrap_or_else(|| panic!("{}", effect.file_name));
            assert!(sound.audio_url.ends_with(".mp3"), "{}", sound.audio_url);
            assert!(!sound.audio_url.contains(' '), "{}", sound.audio_url);
            assert!(sound.duration_in_seconds.is_some_and(|length| length > 0.0));
            assert!(sound.size_in_bytes.is_some_and(|size| size > 1_000));
        }
    }

    #[test]
    fn the_effects_offered_as_examples_are_found_in_both_languages() {
        for words in [
            "Applaudissements",
            "Whoosh",
            "Rires",
            "Tonnerre",
            "Pluie",
            "Explosion",
            "Applause",
            "Laughter",
            "Thunder",
            "Rain",
            "chien",
            "porte",
            "klaxon",
            "téléphone",
            "bruit de pas",
            "coup de feu",
        ] {
            let (titles, _) = titles(words, 1);
            assert!(titles.len() >= 8, "{words}: {titles:?}");
        }
    }

    #[test]
    fn noises_described_in_french_are_found() {
        for (words, expected) in [
            ("notification", "Chime"),
            ("transition", "Whoosh"),
            ("riser", "rise"),
            ("glitch", "Static"),
            ("chien qui aboie", "Dogs Barking"),
            ("chat qui miaule", "Cat Meows"),
            ("porte qui claque", "Wooden Door Slam"),
            ("porte qui grince", "Squeaky Door"),
            ("porte qui s'ouvre", "Door Open"),
            ("respiration", "Breathing"),
            ("bisou", "Kisses"),
            ("mouche", "Mosquito"),
            ("mouton", "Sheep"),
            ("bruit de ferme", "Barnyard"),
        ] {
            let (titles, _) = titles(words, 1);
            assert!(
                titles.iter().any(|title| title.contains(expected)),
                "{words}: {titles:?}"
            );
        }
    }

    #[test]
    fn a_word_nobody_knows_does_not_hide_the_others() {
        let (dogs, has_more) = titles("chien", 1);
        assert_eq!(titles("chien qui grommelle", 1), (dogs, has_more));
        assert_eq!(titles("chien qui grommelle", 2), titles("chien", 2));
        assert!(titles("zorglub", 1).0.is_empty());
        // Words Kadr knows are all asked for.
        assert!(titles("chat klaxon", 1).0.is_empty());
    }

    #[test]
    fn the_shortest_names_come_first_and_pages_follow() {
        let (first, has_more) = titles("rooster", 1);
        assert_eq!(first[0], "Rooster Crow", "{first:?}");
        assert!(!has_more);
        let (first_page, has_more) = titles("porte", 1);
        assert!(has_more && first_page.len() == EFFECTS_PER_PAGE);
        let (second_page, _) = titles("porte", 2);
        assert_ne!(first_page, second_page);
    }
}

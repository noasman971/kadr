//! Music of the Internet Archive: the albums Jamendo and the Free Music
//! Archive published under Creative Commons licences.
//!
//! One request finds the albums, then one per album gives its tracks, four at
//! most at a time. Everything kept for a day is not asked again.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{SoundSource, SoundSourceError, SourceSearch};
use crate::cache::AnswerCache;
use crate::found_sound::{FoundSound, FoundSoundParts, SoundKind, SoundSite};
use crate::licence::SoundLicence;
use crate::query::{SoundQuery, WantedWord};
use crate::ranking::{ComparedText, is_refused_music};
use crate::text::{percent_encoded, percent_encoded_path, seconds_of};
use crate::web::{WebClient, WebError};

/// Albums asked for one page.
const ALBUMS_PER_PAGE: u32 = 12;
/// Albums whose tracks are asked at the same time.
const ALBUMS_AT_ONCE: usize = 4;
/// The most tracks taken from one album: those that answer the search, else
/// its first ones.
const LARGEST_CHOICE: usize = 3;
const FIRST_TRACKS: usize = 2;
/// How long the answers are kept.
const SEARCH_AGE: Duration = Duration::from_secs(24 * 3600);
const ALBUM_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// Tracks outside these lengths are not music to put under a video.
const SHORTEST_TRACK_IN_SECONDS: f64 = 10.0;
const LONGEST_TRACK_IN_SECONDS: f64 = 20.0 * 60.0;
const LARGEST_TRACK_IN_BYTES: u64 = 40 * 1024 * 1024;
/// Subjects the uploads carry that say nothing of the music.
const EMPTY_SUBJECTS: &[&str] = &["single", "album", "neutral"];
/// The most genres shown for one sound.
const MOST_TAGS: usize = 6;
/// Words the Archive knows under another spelling too: the way Kadr writes
/// them, and the other.
const OTHER_SPELLINGS: &[(&str, &str)] = &[
    ("lofi", "lo-fi"),
    ("hiphop", "hip-hop"),
    ("triphop", "trip-hop"),
    ("chillout", "chill-out"),
    ("chillhop", "chill-hop"),
    ("synthwave", "synth-wave"),
    ("8bit", "8-bit"),
];

/// The site.
pub(crate) struct InternetArchive {
    /// `https://archive.org`.
    address: String,
    web: Arc<WebClient>,
    cache: Arc<AnswerCache>,
}

#[derive(Debug, Deserialize)]
struct SearchAnswer {
    response: SearchResponse,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(rename = "numFound")]
    found_count: u64,
    docs: Vec<FoundAlbum>,
}

/// An album of a search's answer.
#[derive(Debug, Clone, Deserialize)]
struct FoundAlbum {
    identifier: String,
    #[serde(default)]
    title: OneOrMany,
    #[serde(default, rename = "licenseurl")]
    licence_address: OneOrMany,
}

/// The Archive writes a field as a text, or as a list when it was given twice.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
    #[default]
    None,
}

impl OneOrMany {
    fn first(&self) -> &str {
        match self {
            Self::One(text) => text,
            Self::Many(texts) => texts.first().map_or("", String::as_str),
            Self::None => "",
        }
    }

    fn all(&self) -> Vec<&str> {
        match self {
            Self::One(text) => text.split([',', ';']).map(str::trim).collect(),
            Self::Many(texts) => texts.iter().map(String::as_str).collect(),
            Self::None => Vec::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct AlbumAnswer {
    #[serde(default)]
    metadata: AlbumDetails,
    #[serde(default)]
    files: Vec<AlbumFile>,
}

#[derive(Debug, Default, Deserialize)]
struct AlbumDetails {
    #[serde(default)]
    creator: OneOrMany,
    #[serde(default, rename = "licenseurl")]
    licence_address: OneOrMany,
    #[serde(default)]
    source: OneOrMany,
    #[serde(default)]
    subject: OneOrMany,
}

#[derive(Debug, Deserialize)]
struct AlbumFile {
    name: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    title: OneOrMany,
    #[serde(default)]
    artist: OneOrMany,
    #[serde(default)]
    genre: OneOrMany,
    length: Option<String>,
    size: Option<String>,
}

impl AlbumFile {
    fn size_in_bytes(&self) -> Option<u64> {
        self.size.as_deref()?.parse().ok()
    }

    fn duration_in_seconds(&self) -> Option<f64> {
        seconds_of(self.length.as_deref()?)
    }

    /// Whether it is an MP3 that fits under a video.
    fn is_usable_music(&self) -> bool {
        self.name.to_ascii_lowercase().ends_with(".mp3")
            && !self.title.first().is_empty()
            && !is_refused_music(self.title.first())
            && self
                .size_in_bytes()
                .is_none_or(|size| size <= LARGEST_TRACK_IN_BYTES)
            && self.duration_in_seconds().is_some_and(|length| {
                (SHORTEST_TRACK_IN_SECONDS..=LONGEST_TRACK_IN_SECONDS).contains(&length)
            })
    }
}

impl InternetArchive {
    pub(crate) fn new(address: String, web: Arc<WebClient>, cache: Arc<AnswerCache>) -> Self {
        Self {
            address,
            web,
            cache,
        }
    }

    /// An answer, kept or asked. Only an answer that can be read is kept.
    fn answer<Answer: DeserializeOwned>(
        &self,
        address: &str,
        longest_age: Duration,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Answer, SoundSourceError> {
        if let Some(kept) = self.cache.answer(address, longest_age)
            && let Ok(answer) = serde_json::from_str(&kept)
        {
            return Ok(answer);
        }
        let text = self.web.text(address, wanted)?;
        let answer = serde_json::from_str(&text)?;
        self.cache.keep(address, &text);
        Ok(answer)
    }

    fn search_address(&self, search: &SourceSearch<'_>) -> String {
        format!(
            "{}/advancedsearch.php?q={}&fl%5B%5D=identifier%2Ctitle%2Clicenseurl\
             &rows={ALBUMS_PER_PAGE}&page={}&output=json",
            self.address,
            percent_encoded(&archive_query(search.query, search.shows_restricted)),
            search.page.max(1),
        )
    }

    /// The sounds of an album that answer the search.
    fn sounds_of(
        &self,
        album: &FoundAlbum,
        search: &SourceSearch<'_>,
    ) -> Result<Vec<FoundSound>, SoundSourceError> {
        let address = format!(
            "{}/metadata/{}",
            self.address,
            percent_encoded(&album.identifier)
        );
        let answer: AlbumAnswer = self.answer(&address, ALBUM_AGE, search.wanted)?;
        Ok(self.read_album(&album.identifier, answer, search))
    }

    fn read_album(
        &self,
        identifier: &str,
        album: AlbumAnswer,
        search: &SourceSearch<'_>,
    ) -> Vec<FoundSound> {
        // The search's index may be older than the album's page: ask it.
        let Some(licence) = shown_licence(&album.metadata.licence_address, search) else {
            return Vec::new();
        };
        let page_url = page_of_album(identifier, album.metadata.source.first());
        let tags: Vec<String> = album
            .metadata
            .subject
            .all()
            .into_iter()
            .filter(|subject| {
                !subject.is_empty()
                    && !EMPTY_SUBJECTS.contains(&subject.to_ascii_lowercase().as_str())
            })
            .take(MOST_TAGS)
            .map(str::to_string)
            .collect();
        chosen_tracks(&album.files, search.query)
            .into_iter()
            .filter_map(|track| {
                let author = match track.artist.first() {
                    "" => album.metadata.creator.first(),
                    artist => artist,
                };
                FoundSoundParts {
                    id: format!("archive:{identifier}/{}", track.name),
                    title: track.title.first(),
                    author,
                    duration_in_seconds: track.duration_in_seconds(),
                    size_in_bytes: track.size_in_bytes(),
                    kind: SoundKind::Music,
                    tags: tags.clone(),
                    licence: licence.clone(),
                    page_url: page_url.clone(),
                    source: SoundSite::InternetArchive,
                    audio_url: format!(
                        "{}/download/{}/{}",
                        self.address,
                        percent_encoded(identifier),
                        percent_encoded_path(&track.name)
                    ),
                }
                .into_sound()
            })
            .collect()
    }

    /// Asks the tracks of `albums`, a few at a time, handing each album's over
    /// as soon as it is known. An album that fails is left out; when none could
    /// be read, says why. A search left for another one asks no other album:
    /// each letter typed may leave one, and the site would soon ask Kadr to
    /// stop.
    fn hand_over_tracks(
        &self,
        albums: Vec<FoundAlbum>,
        search: &SourceSearch<'_>,
        on_found: &mut dyn FnMut(Vec<FoundSound>),
    ) -> Result<(), SoundSourceError> {
        let waiting = Mutex::new(VecDeque::from(albums));
        let next = || {
            let mut waiting = waiting.lock().unwrap_or_else(PoisonError::into_inner);
            (search.wanted)().then(|| waiting.pop_front()).flatten()
        };
        let (sender, answers) = mpsc::channel();
        let mut first_error = None;
        let mut has_read_one = false;
        thread::scope(|scope| {
            for _ in 0..ALBUMS_AT_ONCE {
                let sender = sender.clone();
                scope.spawn(|| {
                    let sender = sender;
                    while let Some(album) = next() {
                        if sender.send(self.sounds_of(&album, search)).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(sender);
            for answer in answers {
                match answer {
                    Ok(sounds) => {
                        has_read_one = true;
                        on_found(sounds);
                    }
                    Err(error) => {
                        first_error.get_or_insert(error);
                    }
                }
            }
        });
        match first_error {
            Some(error) if !has_read_one || !(search.wanted)() => Err(error),
            _ => Ok(()),
        }
    }
}

impl SoundSource for InternetArchive {
    fn site(&self) -> SoundSite {
        SoundSite::InternetArchive
    }

    fn search(
        &self,
        search: &SourceSearch<'_>,
        on_found: &mut dyn FnMut(Vec<FoundSound>),
    ) -> Result<bool, SoundSourceError> {
        let answer: SearchAnswer =
            self.answer(&self.search_address(search), SEARCH_AGE, search.wanted)?;
        let mut seen = HashSet::new();
        let albums = answer
            .response
            .docs
            .into_iter()
            .filter(|album| {
                !is_refused_music(album.title.first())
                    && shown_licence(&album.licence_address, search).is_some()
                    && seen.insert(album.identifier.clone())
            })
            .collect();
        self.hand_over_tracks(albums, search, on_found)?;
        if !(search.wanted)() {
            return Err(WebError::Stopped.into());
        }
        let last_row = u64::from(search.page.max(1)) * u64::from(ALBUMS_PER_PAGE);
        Ok(answer.response.found_count > last_row)
    }
}

/// The licence at `address`, when its sounds may be shown.
fn shown_licence(address: &OneOrMany, search: &SourceSearch<'_>) -> Option<SoundLicence> {
    SoundLicence::from_address(address.first())
        .filter(|licence| search.shows_restricted || !licence.allowed_use.is_restricted())
}

/// The search in the Archive's language. Every word must be somewhere, and
/// counts more in the title, then among the subjects. The words hold only
/// letters and figures: nothing in them is a sign of that language.
fn archive_query(query: &SoundQuery, shows_restricted: bool) -> String {
    let words = query
        .wanted_words
        .iter()
        .map(|word| {
            let spellings = archive_spellings(word);
            format!(
                "(title:({spellings})^3 OR subject:({spellings})^2 OR description:({spellings}))"
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ");
    let licences = if shows_restricted {
        r"*licenses\/by\/* OR *publicdomain\/zero* OR *licenses\/by-nc\/* OR *licenses\/by-sa\/* OR *licenses\/by-nc-sa\/*"
    } else {
        r"*licenses\/by\/* OR *publicdomain\/zero*"
    };
    format!(
        "(collection:jamendo-albums OR collection:freemusicarchive) AND {words} \
         AND licenseurl:({licences}) AND item_size:[600000 TO 120000000]"
    )
}

/// `lofi OR "lo-fi" OR chillhop`.
fn archive_spellings(word: &WantedWord) -> String {
    let mut spellings: Vec<String> = Vec::new();
    let mut add = |spelling: &str| {
        let spelling = if spelling.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            spelling.to_string()
        } else {
            format!("\"{spelling}\"")
        };
        if !spellings.contains(&spelling) {
            spellings.push(spelling);
        }
    };
    for spelling in &word.spellings {
        add(spelling);
        for (_, other) in OTHER_SPELLINGS.iter().filter(|(kadr, _)| kadr == spelling) {
            add(other);
        }
    }
    spellings.join(" OR ")
}

/// The tracks of an album worth showing: those whose own title or genre
/// answers the search, else its first ones.
fn chosen_tracks<'a>(files: &'a [AlbumFile], query: &SoundQuery) -> Vec<&'a AlbumFile> {
    let usable = || files.iter().filter(|file| file.is_usable_music());
    // An album may hold each track twice: as it was given, and made smaller.
    let has_originals = usable().any(|file| file.source == "original");
    let mut titles = HashSet::new();
    let tracks: Vec<&AlbumFile> = usable()
        .filter(|file| !has_originals || file.source == "original")
        .filter(|file| titles.insert(file.title.first()))
        .collect();
    let answering: Vec<&AlbumFile> = tracks
        .iter()
        .copied()
        .filter(|file| {
            ComparedText::new(file.title.first(), &file.genre.all().join(" "), "")
                .score_for(query)
                .is_some()
        })
        .take(LARGEST_CHOICE)
        .collect();
    if answering.is_empty() {
        tracks.into_iter().take(FIRST_TRACKS).collect()
    } else {
        answering
    }
}

/// The page that presents an album: Jamendo's or the Free Music Archive's when
/// the Archive names it, else the Archive's.
fn page_of_album(identifier: &str, source: &str) -> String {
    let is_known = [
        "https://www.jamendo.com/",
        "https://jamendo.com/",
        "https://freemusicarchive.org/",
        "https://www.freemusicarchive.org/",
    ]
    .iter()
    .any(|site| source.starts_with(site));
    let is_an_address = !source
        .chars()
        .any(|character| character.is_whitespace() || character.is_control());
    if is_known && is_an_address {
        source.to_string()
    } else {
        format!(
            "https://archive.org/details/{}",
            percent_encoded(identifier)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_asks_every_word_in_every_spelling() {
        let query = SoundQuery::read("lofi triste").unwrap();
        let asked = archive_query(&query, false);
        assert!(
            asked.contains(
                "(title:(lofi OR \"lo-fi\" OR chillhop OR \"chill-hop\")^3 \
                 OR subject:(lofi OR \"lo-fi\" OR chillhop OR \"chill-hop\")^2 \
                 OR description:(lofi OR \"lo-fi\" OR chillhop OR \"chill-hop\")) \
                 AND (title:(triste OR sad OR somber OR melancholic)^3"
            ),
            "{asked}"
        );
        assert!(!asked.contains("by-nc"), "{asked}");
        let with_restricted = archive_query(&query, true);
        assert!(with_restricted.contains(r"*licenses\/by-nc-sa\/*"));
        assert!(!with_restricted.contains("-nd"), "{with_restricted}");
    }

    #[test]
    fn what_is_typed_cannot_change_the_request() {
        let query = SoundQuery::read("rock\") OR collection:(x* \\ [a TO b] été").unwrap();
        let asked = archive_query(&query, false);
        assert!(!asked.contains("collection:(x"), "{asked}");
        assert!(!asked.contains("x*"), "{asked}");
        assert!(asked.contains("title:(or)^3"), "{asked}");
    }

    #[test]
    fn an_album_is_presented_by_the_site_it_comes_from() {
        assert_eq!(
            page_of_album("jamendo-1", "https://www.jamendo.com/album/1"),
            "https://www.jamendo.com/album/1"
        );
        for source in [
            "",
            "http://www.jamendo.com/album/1",
            "https://example.com/",
            "CD",
        ] {
            assert_eq!(
                page_of_album("a b", source),
                "https://archive.org/details/a%20b"
            );
        }
    }
}

//! Sound effects of Wikimedia Commons, beside those whose names ship with Kadr.
//!
//! Its search is often too busy to answer programs. Kadr tries twice more, a
//! few seconds apart, then does without: the other effects are already shown.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::{SoundSource, SoundSourceError, SourceSearch};
use crate::cache::AnswerCache;
use crate::found_sound::{FoundSound, FoundSoundParts, SoundKind, SoundSite};
use crate::licence::SoundLicence;
use crate::ranking::ComparedText;
use crate::text::{percent_encoded, text_of_html};
use crate::web::{WebClient, WebError};

/// Files asked for one page.
const FILES_PER_PAGE: u32 = 20;
/// How long an answer is kept.
const SEARCH_AGE: Duration = Duration::from_secs(24 * 3600);
/// Recordings outside these lengths are not effects.
const SHORTEST_EFFECT_IN_SECONDS: f64 = 0.3;
const LONGEST_EFFECT_IN_SECONDS: f64 = 5.0 * 60.0;
/// Thousands of files are single words read aloud, for dictionaries: a voice
/// saying "camera" in Dutch is not the noise of a camera. Some have this start,
/// all are in a category named after what they are ("Dutch pronunciation").
const SPOKEN_WORD_TITLE_START: &str = "LL-Q";
const SPOKEN_WORD_CATEGORY: &str = "pronunciation";
/// How often a rest looks whether the search is still wanted.
const STOP_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// How long to wait before asking a busy search again, each time.
pub(crate) type Retries = [Duration; 2];

/// The rests the site gets.
pub(crate) const USUAL_RETRIES: Retries = [Duration::from_secs(3), Duration::from_secs(6)];

/// The site.
pub(crate) struct WikimediaCommons {
    /// `https://commons.wikimedia.org`.
    address: String,
    web: Arc<WebClient>,
    cache: Arc<AnswerCache>,
    retries: Retries,
}

/// An answer of the site: files, or why there are none.
#[derive(Debug, Default, Deserialize)]
struct SearchAnswer {
    error: Option<AnswerError>,
    query: Option<SearchPages>,
    /// There, whatever it holds, when other files follow.
    #[serde(rename = "continue")]
    next: Option<serde::de::IgnoredAny>,
}

#[derive(Debug, Deserialize)]
struct AnswerError {
    code: String,
}

#[derive(Debug, Deserialize)]
struct SearchPages {
    #[serde(default)]
    pages: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct FilePage {
    title: String,
    /// Its rank in the search.
    #[serde(default)]
    index: u32,
    #[serde(rename = "videoinfo", default)]
    versions: Vec<FileVersion>,
}

#[derive(Debug, Deserialize)]
struct FileVersion {
    #[serde(default)]
    user: String,
    duration: Option<f64>,
    #[serde(default, rename = "descriptionurl")]
    page_url: String,
    #[serde(default, rename = "extmetadata")]
    details: FileDetails,
    #[serde(default)]
    derivatives: Vec<Derivative>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct FileDetails {
    object_name: Option<Detail>,
    artist: Option<Detail>,
    image_description: Option<Detail>,
    /// Their names, `|` between them.
    categories: Option<Detail>,
    license: Option<Detail>,
    license_url: Option<Detail>,
}

/// A detail's value: a text, but the site writes a few as numbers.
#[derive(Debug, Deserialize)]
struct Detail {
    value: serde_json::Value,
}

/// A file made from the one published, in another format.
#[derive(Debug, Deserialize)]
struct Derivative {
    src: String,
    #[serde(rename = "type")]
    content_type: String,
}

fn text_of(detail: Option<&Detail>) -> &str {
    detail
        .and_then(|detail| detail.value.as_str())
        .unwrap_or_default()
}

impl WikimediaCommons {
    pub(crate) fn new(
        address: String,
        web: Arc<WebClient>,
        cache: Arc<AnswerCache>,
        retries: Retries,
    ) -> Self {
        Self {
            address,
            web,
            cache,
            retries,
        }
    }

    /// Asks for files, again after a rest when the search is too busy.
    fn answer(&self, search: &SourceSearch<'_>) -> Result<SearchAnswer, SoundSourceError> {
        let address = self.search_address(search);
        if let Some(kept) = self.cache.answer(&address, SEARCH_AGE)
            && let Ok(answer) = serde_json::from_str(&kept)
        {
            return Ok(answer);
        }
        let mut retries = self.retries.iter();
        loop {
            let text = self.web.text(&address, search.wanted)?;
            let answer: SearchAnswer = serde_json::from_str(&text)?;
            let Some(error) = &answer.error else {
                self.cache.keep(&address, &text);
                return Ok(answer);
            };
            match retries.next() {
                Some(rest) if error.code.contains("busy") => {
                    rest_while_wanted(*rest, search.wanted)?;
                }
                _ => return Err(WebError::Busy(error.code.clone()).into()),
            }
        }
    }

    fn search_address(&self, search: &SourceSearch<'_>) -> String {
        // The site's search has no brackets to group several spellings: one
        // word for each, in English as most files are.
        let words = search
            .query
            .wanted_words
            .iter()
            .map(|word| word.english.as_str())
            .chain(["filetype:audio"])
            .collect::<Vec<_>>()
            .join(" ");
        let first = (search.page.max(1) - 1).saturating_mul(FILES_PER_PAGE);
        format!(
            "{}/w/api.php?action=query&format=json&formatversion=2&generator=search\
             &gsrsearch={}&gsrnamespace=6&gsrlimit={FILES_PER_PAGE}&gsroffset={first}\
             &prop=videoinfo&viprop={}",
            self.address,
            percent_encoded(&words),
            percent_encoded("url|size|mime|extmetadata|derivatives|user"),
        )
    }
}

impl SoundSource for WikimediaCommons {
    fn site(&self) -> SoundSite {
        SoundSite::WikimediaCommons
    }

    fn search(
        &self,
        search: &SourceSearch<'_>,
        on_found: &mut dyn FnMut(Vec<FoundSound>),
    ) -> Result<bool, SoundSourceError> {
        let answer = self.answer(search)?;
        let has_more = answer.next.is_some();
        let mut files: Vec<FilePage> = answer
            .query
            .map(|query| query.pages)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|page| serde_json::from_value(page).ok())
            .collect();
        // The site lists the files by number, and says their rank apart.
        files.sort_by_key(|file| file.index);
        on_found(
            files
                .into_iter()
                .filter_map(|file| sound_of(&file, search))
                .collect(),
        );
        Ok(has_more)
    }
}

/// The sound of `file`, when it is an effect Kadr can show.
fn sound_of(file: &FilePage, search: &SourceSearch<'_>) -> Option<FoundSound> {
    let version = file.versions.first()?;
    let name = file.title.strip_prefix("File:").unwrap_or(&file.title);
    if is_spoken_word(name, &version.details)
        || !version.duration.is_some_and(|length| {
            (SHORTEST_EFFECT_IN_SECONDS..=LONGEST_EFFECT_IN_SECONDS).contains(&length)
        })
    {
        return None;
    }
    let details = &version.details;
    let licence = licence_of(details)
        .filter(|licence| search.shows_restricted || !licence.allowed_use.is_restricted())?;
    let title = match text_of(details.object_name.as_ref()) {
        "" => name.rsplit_once('.').map_or(name, |(name, _)| name),
        title => title,
    };
    let description = text_of_html(text_of(details.image_description.as_ref()));
    // The site also finds words inside pages that have nothing to do with the
    // sound itself.
    ComparedText::new(title, "", &description).score_for(search.query)?;
    let author = match text_of_html(text_of(details.artist.as_ref())) {
        author if author.is_empty() => version.user.clone(),
        author => author,
    };
    let audio = version
        .derivatives
        .iter()
        .find(|derivative| derivative.content_type.starts_with("audio/mpeg"))?;
    // What follows the "?" only counts visits.
    let audio_url = audio.src.split('?').next().unwrap_or_default().to_string();
    FoundSoundParts {
        id: format!("commons:{name}"),
        title,
        author: &author,
        duration_in_seconds: version.duration,
        size_in_bytes: None,
        kind: SoundKind::Effects,
        tags: Vec::new(),
        licence,
        page_url: page_of_file(version, name),
        source: SoundSite::WikimediaCommons,
        audio_url,
    }
    .into_sound()
}

/// Whether the file is a word read aloud.
fn is_spoken_word(name: &str, details: &FileDetails) -> bool {
    name.starts_with(SPOKEN_WORD_TITLE_START)
        || text_of(details.categories.as_ref())
            .to_ascii_lowercase()
            .contains(SPOKEN_WORD_CATEGORY)
}

/// The licence of a file: by its address, or the public domain, which often
/// has none.
fn licence_of(details: &FileDetails) -> Option<SoundLicence> {
    let address = text_of(details.license_url.as_ref());
    let code = text_of(details.license.as_ref());
    SoundLicence::from_address(address).or_else(|| {
        (address.is_empty() && (code == "pd" || code.starts_with("pd-")))
            .then(SoundLicence::public_domain)
    })
}

fn page_of_file(version: &FileVersion, name: &str) -> String {
    const SITE: &str = "https://commons.wikimedia.org/wiki/";
    if version.page_url.starts_with(SITE) {
        version.page_url.clone()
    } else {
        format!("{SITE}File:{}", percent_encoded(name))
    }
}

/// Waits for `rest`, or until the search is not wanted any more.
fn rest_while_wanted(rest: Duration, wanted: &dyn Fn() -> bool) -> Result<(), WebError> {
    let end = Instant::now() + rest;
    while Instant::now() < end {
        if !wanted() {
            return Err(WebError::Stopped);
        }
        thread::sleep(STOP_CHECK_INTERVAL.min(rest));
    }
    Ok(())
}

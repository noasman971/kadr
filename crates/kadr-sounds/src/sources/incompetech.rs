//! Incompetech: about 1,400 pieces by Kevin MacLeod, all under CC BY 4.0.
//!
//! The site publishes its whole catalogue as one file. Kadr asks for it once a
//! week at most and searches it on the device: the answer is immediate, and
//! works without a connection once the catalogue is there.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, TryLockError};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

use super::{SoundSource, SoundSourceError, SourceSearch, page_of};
use crate::cache::AnswerCache;
use crate::found_sound::{FoundSound, FoundSoundParts, SoundKind, SoundSite};
use crate::licence::{SoundLicence, SoundUse};
use crate::ranking::ComparedText;
use crate::text::{percent_encoded, seconds_of};
use crate::web::{WebClient, WebError};

/// Pieces naming none of these among their instruments have no words sung, which
/// the catalogue does not write: "sans paroles" finds them.
const SINGING: &[&str] = &["voice", "vocal", "choir", "singer"];
/// The credit the author asks for.
const AUTHOR: &str = "Kevin MacLeod (incompetech.com)";
/// How long the catalogue is kept before it is asked again.
const CATALOGUE_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// Pieces given for one page.
const PIECES_PER_PAGE: usize = 20;
/// How often a search waiting for the catalogue looks whether it is there.
const CATALOGUE_WAIT: Duration = Duration::from_millis(50);

/// One piece of the catalogue (the fields Kadr reads).
#[derive(Debug, Deserialize)]
struct CataloguePiece {
    title: String,
    filename: String,
    length: Option<String>,
    genre: Option<String>,
    description: Option<String>,
    feel: Option<String>,
    instruments: Option<String>,
    isrc: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CatalogueGenre {
    id: u32,
    genre: String,
}

/// A piece ready to be searched.
struct Piece {
    sound: FoundSound,
    text: ComparedText,
}

/// The site, its catalogue read once per run.
pub(crate) struct Incompetech {
    /// `https://incompetech.com`.
    address: String,
    web: Arc<WebClient>,
    cache: Arc<AnswerCache>,
    catalogue: Mutex<Option<Arc<Vec<Piece>>>>,
}

impl Incompetech {
    pub(crate) fn new(address: String, web: Arc<WebClient>, cache: Arc<AnswerCache>) -> Self {
        Self {
            address,
            web,
            cache,
            catalogue: Mutex::new(None),
        }
    }

    /// The catalogue, from this run, the cache or the site.
    ///
    /// Several searches may need it at once (a letter typed after another): the
    /// first asks for it and is not stopped, for the next ones need it too;
    /// they wait, and leave when they are not wanted.
    fn catalogue(&self, wanted: &dyn Fn() -> bool) -> Result<Arc<Vec<Piece>>, SoundSourceError> {
        let mut slot = loop {
            match self.catalogue.try_lock() {
                Ok(slot) => break slot,
                Err(TryLockError::Poisoned(slot)) => break slot.into_inner(),
                Err(TryLockError::WouldBlock) if wanted() => thread::sleep(CATALOGUE_WAIT),
                Err(TryLockError::WouldBlock) => return Err(WebError::Stopped.into()),
            }
        };
        if let Some(catalogue) = slot.as_ref() {
            return Ok(Arc::clone(catalogue));
        }
        let pieces = self.kept_or_asked("pieces.json")?;
        let genres = self.kept_or_asked("genre.json")?;
        let catalogue = Arc::new(self.read_catalogue(&pieces, &genres)?);
        *slot = Some(Arc::clone(&catalogue));
        Ok(catalogue)
    }

    /// A file of the catalogue: kept less than a week ago, else asked, else the
    /// old one.
    fn kept_or_asked(&self, file_name: &str) -> Result<String, SoundSourceError> {
        let address = format!("{}/music/royalty-free/{file_name}", self.address);
        if let Some(kept) = self.cache.answer(&address, CATALOGUE_AGE) {
            return Ok(kept);
        }
        let asked = self
            .web
            .text(&address, &|| true)
            .map_err(SoundSourceError::from)
            .and_then(|text| {
                // Not kept unless it is a list: an error page would stay a week.
                serde_json::from_str::<Vec<serde::de::IgnoredAny>>(&text)?;
                Ok(text)
            });
        match asked {
            Ok(text) => {
                self.cache.keep(&address, &text);
                Ok(text)
            }
            Err(error) => self.cache.answer_of_any_age(&address).ok_or(error),
        }
    }

    fn read_catalogue(&self, pieces: &str, genres: &str) -> Result<Vec<Piece>, SoundSourceError> {
        let genres: HashMap<String, String> = serde_json::from_str::<Vec<CatalogueGenre>>(genres)?
            .into_iter()
            .map(|genre| (genre.id.to_string(), genre.genre))
            .collect();
        // One piece written another way must not lose the others.
        let pieces: Vec<serde_json::Value> = serde_json::from_str(pieces)?;
        Ok(pieces
            .into_iter()
            .filter_map(|piece| serde_json::from_value(piece).ok())
            .filter_map(|piece| self.read_piece(piece, &genres))
            .collect())
    }

    fn read_piece(&self, piece: CataloguePiece, genres: &HashMap<String, String>) -> Option<Piece> {
        let genre = piece
            .genre
            .as_ref()
            .and_then(|number| genres.get(number))
            .map_or("", String::as_str);
        let feel = piece.feel.as_deref().unwrap_or_default();
        let tags = [genre]
            .into_iter()
            .chain(feel.split(','))
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_string)
            .collect();
        let instruments = piece.instruments.as_deref().unwrap_or_default();
        let sung = instruments.to_ascii_lowercase();
        let instrumental = if SINGING.iter().any(|voice| sung.contains(voice)) {
            ""
        } else {
            "instrumental"
        };
        let text = ComparedText::new(
            &piece.title,
            &format!("{genre}, {feel}, {instruments}"),
            &format!(
                "{} {instrumental}",
                piece.description.as_deref().unwrap_or_default()
            ),
        );
        let identity = piece
            .isrc
            .filter(|isrc| !isrc.is_empty())
            .unwrap_or_else(|| piece.filename.clone());
        let sound = FoundSoundParts {
            id: format!("incompetech:{identity}"),
            title: &piece.title,
            author: AUTHOR,
            duration_in_seconds: piece.length.as_deref().and_then(seconds_of),
            size_in_bytes: None,
            kind: SoundKind::Music,
            tags,
            licence: SoundLicence {
                allowed_use: SoundUse::Credit,
                name: "CC BY 4.0".to_string(),
                url: "https://creativecommons.org/licenses/by/4.0/".to_string(),
            },
            page_url: "https://incompetech.com/music/royalty-free/music.html".to_string(),
            source: SoundSite::Incompetech,
            audio_url: format!(
                "{}/music/royalty-free/mp3-royaltyfree/{}",
                self.address,
                percent_encoded(&piece.filename)
            ),
        }
        .into_sound()?;
        Some(Piece { sound, text })
    }
}

impl SoundSource for Incompetech {
    fn site(&self) -> SoundSite {
        SoundSite::Incompetech
    }

    fn search(
        &self,
        search: &SourceSearch<'_>,
        on_found: &mut dyn FnMut(Vec<FoundSound>),
    ) -> Result<bool, SoundSourceError> {
        let catalogue = self.catalogue(search.wanted)?;
        let mut found: Vec<(u32, &Piece)> = catalogue
            .iter()
            .filter_map(|piece| Some((piece.text.score_for(search.query)?, piece)))
            .collect();
        // A stable sort: at the same score, the newest first, as in the catalogue.
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let (page, has_more) = page_of(found, search.page, PIECES_PER_PAGE);
        on_found(
            page.into_iter()
                .map(|(_, piece)| piece.sound.clone())
                .collect(),
        );
        Ok(has_more)
    }
}

//! Everything an interface asks: look for sounds, listen to one, fetch it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::cache::AnswerCache;
use crate::download::{Downloads, HeardSound, SoundFetchError, SoundProgress, fetch_to_listen};
use crate::found_sound::{FoundSound, SoundKind, SoundSite};
use crate::query::SoundQuery;
use crate::ranking::{ResultRows, title_says_all};
use crate::sources::effects_index::EffectsIndex;
use crate::sources::incompetech::Incompetech;
use crate::sources::internet_archive::InternetArchive;
use crate::sources::wikimedia_commons::{Retries, USUAL_RETRIES, WikimediaCommons};
use crate::sources::{SoundSource, SoundSourceError, SourceSearch, SourceTrouble};
use crate::web::{AllowedHosts, Patience, WebClient};

/// One page of a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundSearchPage {
    /// Music or effects.
    pub kind: SoundKind,
    /// From 1.
    pub page: u32,
    /// Whether to show sounds with limited use too (no money, same licence).
    pub shows_restricted: bool,
}

/// What a search tells as it goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SoundSearchEvent {
    /// More rows, to show under those already there.
    Results {
        /// The sounds, best first.
        sounds: Vec<FoundSound>,
    },
    /// A site gave nothing: some results may be missing.
    SourceFailed {
        /// The site.
        source: SoundSite,
        /// Why.
        reason: SourceTrouble,
        /// What happened, in English, for whoever looks for the cause.
        details: String,
    },
    /// Nothing else is waited for. A site that is not waited for may still
    /// give rows afterwards, followed by a second `Done`.
    Done {
        /// Whether there is another page.
        has_more: bool,
        /// Whether what was typed looks like the name of a song, and nothing
        /// found is called so: known songs are protected, and never found.
        may_be_known_song: bool,
    },
}

/// The sites, and what is kept of them on this device.
pub struct SoundLibrary {
    web: Arc<WebClient>,
    downloads: Downloads,
    /// Music that is searched on the device, then the site that takes seconds.
    music: Incompetech,
    more_music: InternetArchive,
    /// Effects whose names ship with Kadr, then the site that may not answer.
    effects: EffectsIndex,
    more_effects: WikimediaCommons,
}

/// Where the sites are.
struct SiteAddresses {
    incompetech: String,
    internet_archive: String,
    wikimedia_commons: String,
}

impl SoundLibrary {
    /// The real sites. Answers and files being received are kept in
    /// `cache_folder`, made when first needed.
    pub fn new(cache_folder: &Path) -> Self {
        Self::build(
            cache_folder,
            WebClient::new(AllowedHosts::SoundSites, Patience::USUAL),
            &SiteAddresses {
                incompetech: "https://incompetech.com".to_string(),
                internet_archive: "https://archive.org".to_string(),
                wikimedia_commons: "https://commons.wikimedia.org".to_string(),
            },
            USUAL_RETRIES,
        )
    }

    /// The same sites played by a server of this computer, for tests: each is a
    /// folder of `http://127.0.0.1:<port>` named after it, nothing else can be
    /// asked, and Kadr waits less long.
    pub fn on_local_server(cache_folder: &Path, port: u16) -> Self {
        let site = |name: &str| format!("http://127.0.0.1:{port}/{name}");
        let patience = Patience {
            // Windows takes two seconds to say that nobody listens at a port.
            connection: Duration::from_secs(5),
            answer: Duration::from_secs(10),
            silence: Duration::from_secs(2),
        };
        Self::build(
            cache_folder,
            WebClient::new(AllowedHosts::ThisComputer { port }, patience),
            &SiteAddresses {
                incompetech: site("incompetech.com"),
                internet_archive: site("archive.org"),
                wikimedia_commons: site("commons.wikimedia.org"),
            },
            [Duration::from_millis(100), Duration::from_millis(200)],
        )
    }

    fn build(cache_folder: &Path, web: WebClient, sites: &SiteAddresses, retries: Retries) -> Self {
        let web = Arc::new(web);
        let cache = Arc::new(AnswerCache::new(cache_folder));
        Self {
            downloads: Downloads::new(cache_folder),
            music: Incompetech::new(
                sites.incompetech.clone(),
                Arc::clone(&web),
                Arc::clone(&cache),
            ),
            more_music: InternetArchive::new(
                sites.internet_archive.clone(),
                Arc::clone(&web),
                Arc::clone(&cache),
            ),
            effects: EffectsIndex::new(sites.internet_archive.clone()),
            more_effects: WikimediaCommons::new(
                sites.wikimedia_commons.clone(),
                Arc::clone(&web),
                cache,
                retries,
            ),
            web,
        }
    }

    /// Looks for a page of sounds, telling `on_event` as they come. When none
    /// says every word, looks for those that say the words Kadr knows. Returns
    /// when every site has answered or failed, or soon after `wanted` says no:
    /// without a last `Done` then.
    pub fn search(
        &self,
        query: &SoundQuery,
        page: SoundSearchPage,
        wanted: &(dyn Fn() -> bool + Sync),
        on_event: &mut dyn FnMut(SoundSearchEvent),
    ) {
        let mut gathering = Gathering::new(query, page);
        self.ask_sites(query, page, wanted, &mut gathering, on_event);
        if gathering.row_count == 0
            && page.page <= 1
            && wanted()
            && let Some(simpler) = query.with_known_words_only()
        {
            self.ask_sites(&simpler, page, wanted, &mut gathering, on_event);
            // The next page would ask for every word again.
            gathering.has_more = false;
        }
        if wanted() {
            gathering.say_done(on_event);
        }
    }

    /// Asks both sites of a kind of sound for `query`, and gives `gathering`
    /// what they answer.
    fn ask_sites(
        &self,
        query: &SoundQuery,
        page: SoundSearchPage,
        wanted: &(dyn Fn() -> bool + Sync),
        gathering: &mut Gathering<'_>,
        on_event: &mut dyn FnMut(SoundSearchEvent),
    ) {
        let (fast, slow): (&dyn SoundSource, &dyn SoundSource) = match page.kind {
            SoundKind::Music => (&self.music, &self.more_music),
            SoundKind::Effects => (&self.effects, &self.more_effects),
        };
        let search = SourceSearch {
            query,
            page: page.page,
            shows_restricted: page.shows_restricted,
            wanted,
        };
        let (sender, news) = mpsc::channel();
        thread::scope(|scope| {
            for (speed, source) in [(SourceSpeed::Fast, fast), (SourceSpeed::Slow, slow)] {
                let sender = sender.clone();
                let search = &search;
                scope.spawn(move || {
                    let found = |sounds| {
                        // Nobody listens any more: the search is over.
                        let _ = sender.send((speed, SourceNews::Found(sounds)));
                    };
                    let end = source.search(search, &mut { found });
                    let _ = sender.send((speed, SourceNews::Ended(end)));
                });
            }
            drop(sender);
            for (speed, news) in news {
                if wanted() {
                    gathering.take(speed, news, [fast.site(), slow.site()], on_event);
                }
            }
            if wanted() {
                gathering.show_remaining(on_event);
            }
        });
    }

    /// The start of a piece of music, or a whole effect, to listen to it.
    ///
    /// # Errors
    ///
    /// Without a connection, when the site fails, or when the file is not a
    /// sound.
    pub fn listen(
        &self,
        sound: &FoundSound,
        wanted: &dyn Fn() -> bool,
    ) -> Result<HeardSound, SoundFetchError> {
        fetch_to_listen(&self.web, sound, wanted)
    }

    /// Fetches the whole file of `sound` into the cache folder and returns where
    /// it is: the caller moves it, or calls [`Self::forget_download`]. Bytes
    /// already `heard` are not asked again, nor those of an earlier try.
    ///
    /// # Errors
    ///
    /// As [`Self::listen`]. After [`SoundFetchError::Interrupted`], asking again
    /// goes on from where it stopped.
    pub fn download(
        &self,
        sound: &FoundSound,
        heard: Option<&HeardSound>,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(SoundProgress),
    ) -> Result<PathBuf, SoundFetchError> {
        self.downloads
            .fetch(&self.web, sound, heard, wanted, on_progress)
    }

    /// Removes what was received of `sound`, whole or not.
    pub fn forget_download(&self, sound: &FoundSound) {
        self.downloads.forget(sound);
    }
}

/// Whether a source is searched on the device, or over the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceSpeed {
    Fast,
    Slow,
}

/// What a source's thread says.
enum SourceNews {
    Found(Vec<FoundSound>),
    Ended(Result<bool, SoundSourceError>),
}

/// The answers of both sources, put together.
struct Gathering<'a> {
    /// What was typed.
    query: &'a SoundQuery,
    page: SoundSearchPage,
    rows: ResultRows,
    row_count: usize,
    has_more: bool,
    is_named_in_a_title: bool,
    /// The sites whose trouble was told: once each.
    troubled: Vec<SoundSite>,
}

impl<'a> Gathering<'a> {
    fn new(query: &'a SoundQuery, page: SoundSearchPage) -> Self {
        Self {
            query,
            page,
            rows: ResultRows::default(),
            row_count: 0,
            has_more: false,
            is_named_in_a_title: false,
            troubled: Vec::new(),
        }
    }

    fn take(
        &mut self,
        speed: SourceSpeed,
        news: SourceNews,
        [fast, slow]: [SoundSite; 2],
        on_event: &mut dyn FnMut(SoundSearchEvent),
    ) {
        match news {
            SourceNews::Found(sounds) => {
                let rows = match (self.page.kind, speed) {
                    (SoundKind::Music, SourceSpeed::Fast) => self.rows.take_fast_results(sounds),
                    // Effects are not mixed: the second site often says nothing.
                    _ => self.rows.take_slow_results(sounds),
                };
                self.show(rows, on_event);
            }
            SourceNews::Ended(end) => {
                let site = match speed {
                    SourceSpeed::Fast => fast,
                    SourceSpeed::Slow => slow,
                };
                match end {
                    Ok(has_more) => self.has_more |= has_more,
                    Err(error) => self.tell_trouble(site, &error, on_event),
                }
                // The effects Kadr holds are enough: the other site often takes
                // its time to say nothing.
                let is_enough = self.page.kind == SoundKind::Effects
                    && speed == SourceSpeed::Fast
                    && self.row_count > 0;
                if is_enough {
                    self.say_done(on_event);
                }
            }
        }
    }

    fn show(&mut self, rows: Vec<FoundSound>, on_event: &mut dyn FnMut(SoundSearchEvent)) {
        if rows.is_empty() {
            return;
        }
        self.row_count += rows.len();
        self.is_named_in_a_title |= rows
            .iter()
            .any(|sound| title_says_all(&sound.title, self.query));
        on_event(SoundSearchEvent::Results { sounds: rows });
    }

    /// The rows that waited to be mixed with others: nothing else is coming.
    fn show_remaining(&mut self, on_event: &mut dyn FnMut(SoundSearchEvent)) {
        let rows = self.rows.remaining();
        self.show(rows, on_event);
    }

    fn tell_trouble(
        &mut self,
        source: SoundSite,
        error: &SoundSourceError,
        on_event: &mut dyn FnMut(SoundSearchEvent),
    ) {
        // Commons is busy more often than not, and only adds to the others.
        let is_expected = source == SoundSite::WikimediaCommons;
        match error.trouble() {
            None => {}
            Some(SourceTrouble::Busy) if is_expected => {}
            Some(_) if self.troubled.contains(&source) => {}
            Some(reason) => {
                self.troubled.push(source);
                on_event(SoundSearchEvent::SourceFailed {
                    source,
                    reason,
                    details: error.to_string(),
                });
            }
        }
    }

    /// Says that nothing else is waited for.
    fn say_done(&self, on_event: &mut dyn FnMut(SoundSearchEvent)) {
        on_event(SoundSearchEvent::Done {
            has_more: self.has_more,
            may_be_known_song: self.page.kind == SoundKind::Music
                && self.page.page <= 1
                && self.query.may_name_a_song()
                && !self.is_named_in_a_title,
        });
    }
}

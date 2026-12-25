//! Searches, listening and downloads, against a server of this computer that
//! gives the answers the real sites gave (`tests/answers`, cut short).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kadr_sounds::{
    FoundSound, HeardSound, SoundFetchError, SoundKind, SoundLibrary, SoundProgress, SoundQuery,
    SoundSearchEvent, SoundSearchPage, SoundSite, SoundUse, SourceTrouble,
};
use support::{Answer, LocalServer, fake_mp3};
use tempfile::TempDir;

const PIECES: &str = "/incompetech.com/music/royalty-free/pieces.json";
const GENRES: &str = "/incompetech.com/music/royalty-free/genre.json";
const ARCHIVE_SEARCH: &str = "/archive.org/advancedsearch.php";
const COMMONS_SEARCH: &str = "/commons.wikimedia.org/w/api.php";
const EPIC_UNEASE: &str = "/incompetech.com/music/royalty-free/mp3-royaltyfree/Epic%20Unease.mp3";

/// The sites, played on this computer, and a library that asks them.
struct Sites {
    server: LocalServer,
    cache_folder: TempDir,
    library: SoundLibrary,
}

impl Sites {
    /// A server that has nothing yet: every address answers 404.
    fn empty() -> Self {
        let server = LocalServer::start();
        let cache_folder = tempfile::tempdir().unwrap();
        let library = SoundLibrary::on_local_server(cache_folder.path(), server.port);
        Self {
            server,
            cache_folder,
            library,
        }
    }

    fn with_incompetech(self) -> Self {
        let pieces = include_str!("answers/incompetech-pieces.json");
        let genres = include_str!("answers/incompetech-genre.json");
        self.server.at(PIECES, Answer::json(pieces));
        self.server.at(GENRES, Answer::json(genres));
        self
    }

    fn with_archive(self) -> Self {
        let search = include_str!("answers/archive-search-lofi.json");
        self.server.at(ARCHIVE_SEARCH, Answer::json(search));
        for (identifier, album) in [
            (
                "jamendo-525343",
                include_str!("answers/archive-album-525343.json"),
            ),
            (
                "jamendo-130763",
                include_str!("answers/archive-album-130763.json"),
            ),
            (
                "jamendo-not-for-money",
                include_str!("answers/archive-album-limited.json"),
            ),
        ] {
            let path = format!("/archive.org/metadata/{identifier}");
            self.server.at(&path, Answer::json(album));
        }
        self
    }

    /// The same cache, read by a Kadr started again.
    fn started_again(self) -> Self {
        let library = SoundLibrary::on_local_server(self.cache_folder.path(), self.server.port);
        Self { library, ..self }
    }

    fn search(&self, typed: &str, kind: SoundKind) -> Vec<SoundSearchEvent> {
        self.search_page(typed, first_page(kind))
    }

    fn search_page(&self, typed: &str, page: SoundSearchPage) -> Vec<SoundSearchEvent> {
        let mut events = Vec::new();
        let query = SoundQuery::read(typed).unwrap();
        self.library
            .search(&query, page, &|| true, &mut |event| events.push(event));
        events
    }

    /// "Epic Unease", of Incompetech.
    fn epic_unease(&self) -> FoundSound {
        sounds(&self.search("Epic Unease", SoundKind::Music)).remove(0)
    }

    fn download(
        &self,
        sound: &FoundSound,
        heard: Option<&HeardSound>,
    ) -> Result<Vec<u8>, SoundFetchError> {
        let path = self.library.download(sound, heard, &|| true, &mut |_| {})?;
        Ok(fs::read(path).unwrap())
    }

    /// The files being received.
    fn part_file_count(&self) -> usize {
        fs::read_dir(self.cache_folder.path().join("downloads"))
            .map(Iterator::count)
            .unwrap_or_default()
    }
}

fn first_page(kind: SoundKind) -> SoundSearchPage {
    SoundSearchPage {
        kind,
        page: 1,
        shows_restricted: false,
    }
}

fn sounds(events: &[SoundSearchEvent]) -> Vec<FoundSound> {
    events
        .iter()
        .flat_map(|event| match event {
            SoundSearchEvent::Results { sounds } => sounds.clone(),
            _ => Vec::new(),
        })
        .collect()
}

fn titles(events: &[SoundSearchEvent]) -> Vec<String> {
    sounds(events)
        .into_iter()
        .map(|sound| sound.title)
        .collect()
}

fn troubles(events: &[SoundSearchEvent]) -> Vec<(SoundSite, SourceTrouble)> {
    events
        .iter()
        .filter_map(|event| match event {
            SoundSearchEvent::SourceFailed { source, reason, .. } => Some((*source, *reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_piece_of_incompetech_is_found_by_its_mood_and_its_instrument() {
    let sites = Sites::empty().with_incompetech();
    let events = sites.search("piano triste", SoundKind::Music);
    let found = sounds(&events);
    assert_eq!(found.len(), 2, "{found:#?}");
    let hopes = &found[0];
    assert_eq!(hopes.title, "SCP-x6x (Hopes)");
    assert_eq!(hopes.id, "incompetech:USUAN2000012");
    assert_eq!(hopes.author, "Kevin MacLeod (incompetech.com)");
    assert_eq!(hopes.duration_in_seconds, Some(210.0));
    assert_eq!(hopes.tags, ["Horror", "Dark", "Mysterious", "Somber"]);
    assert_eq!(hopes.allowed_use, SoundUse::Credit);
    assert_eq!(hopes.licence_name, "CC BY 4.0");
    // The Archive has nothing at its address: said, without losing the others.
    assert_eq!(
        troubles(&events),
        [(SoundSite::InternetArchive, SourceTrouble::Busy)]
    );
    assert_eq!(
        events.last(),
        Some(&SoundSearchEvent::Done {
            has_more: false,
            may_be_known_song: false
        })
    );
}

#[test]
fn the_title_counts_more_than_the_mood() {
    let sites = Sites::empty().with_incompetech();
    let found = titles(&sites.search("epic", SoundKind::Music));
    assert_eq!(found[0], "Epic Unease");
    assert_eq!(found.len(), 10);
}

#[test]
fn a_word_nobody_knows_does_not_hide_the_others() {
    let sites = Sites::empty().with_incompetech();
    let known = titles(&sites.search("epic", SoundKind::Music));
    let events = sites.search("epic zorglub", SoundKind::Music);
    assert_eq!(titles(&events), known);
    // Said once, though the site was asked twice.
    assert_eq!(troubles(&events).len(), 1);
    let done = |event: &&SoundSearchEvent| matches!(event, SoundSearchEvent::Done { .. });
    assert_eq!(events.iter().filter(done).count(), 1);
    assert_eq!(
        events.last(),
        Some(&SoundSearchEvent::Done {
            has_more: false,
            may_be_known_song: false
        })
    );
    // As long as something says every word, nothing else is shown.
    assert_eq!(
        titles(&sites.search("epic unease", SoundKind::Music)),
        ["Epic Unease"]
    );
}

#[test]
fn music_without_words_is_found() {
    let sites = Sites::empty().with_incompetech();
    let all = titles(&sites.search("epic", SoundKind::Music));
    let unsung = titles(&sites.search("epic sans paroles", SoundKind::Music));
    assert!(
        !unsung.is_empty() && unsung.len() < all.len(),
        "{unsung:?} of {all:?}"
    );
    assert!(all.iter().all(|title| all.contains(title)));
}

#[test]
fn an_unknown_song_says_so() {
    let sites = Sites::empty().with_incompetech();
    let last = |typed| sites.search(typed, SoundKind::Music).pop().unwrap();
    let done = |may_be_known_song| SoundSearchEvent::Done {
        has_more: false,
        may_be_known_song,
    };
    assert_eq!(last("Aya Nakamura Djadja"), done(true));
    assert_eq!(last("Epic Unease"), done(false));
    assert_eq!(last("Cloud Dancer"), done(false));
    assert_eq!(last("Djadja"), done(false));
}

#[test]
fn the_archive_gives_the_tracks_of_its_albums() {
    let sites = Sites::empty().with_archive().with_incompetech();
    let events = sites.search("lofi", SoundKind::Music);
    assert_eq!(troubles(&events), []);
    let mut found = titles(&events);
    found.sort();
    // Refused: a "type beat", a licence without derivatives, a limited use. Of
    // the album of five tracks, the two whose genre says "lofi".
    assert_eq!(
        found,
        ["Laid Back (Lofi Trip-hop)", "Sirius", "abstract autumn"]
    );
    let laid_back = sounds(&events)
        .into_iter()
        .find(|sound| sound.title.starts_with("Laid"))
        .unwrap();
    assert_eq!(laid_back.author, "Moonwalk");
    assert_eq!(laid_back.duration_in_seconds, Some(43.52));
    assert_eq!(laid_back.size_in_bytes, Some(1_047_744));
    assert_eq!(laid_back.licence_name, "CC BY 3.0");
    assert_eq!(laid_back.page_url, "https://www.jamendo.com/album/525343");
    assert_eq!(laid_back.tags, ["lofi", "sad", "triphop"]);
    assert_eq!(
        laid_back.id,
        "archive:jamendo-525343/01-2037688-Moonwalk-Laid Back _Lofi Trip-hop_.mp3"
    );
    let asked = sites.server.received_at("/archive.org/metadata/");
    assert_eq!(asked.len(), 2, "albums that cannot be shown are not asked");
    assert!(matches!(
        events.last(),
        Some(SoundSearchEvent::Done { has_more: true, .. })
    ));
}

#[test]
fn an_album_that_does_not_name_what_is_looked_for_gives_its_first_tracks() {
    let sites = Sites::empty().with_archive().with_incompetech();
    // Both albums are among the site's answers, whatever is asked here.
    let found = titles(&sites.search("ukulele", SoundKind::Music));
    let of_the_album: Vec<_> = found
        .iter()
        .filter(|title| !title.contains("Lofi"))
        .collect();
    assert_eq!(of_the_album, ["Indian drone", "Sad"]);
}

#[test]
fn sounds_with_limited_use_come_only_when_asked() {
    let sites = Sites::empty().with_archive().with_incompetech();
    let page = SoundSearchPage {
        shows_restricted: true,
        ..first_page(SoundKind::Music)
    };
    let found = sounds(&sites.search_page("lofi", page));
    let limited = found
        .iter()
        .find(|sound| sound.title == "Limited lofi")
        .unwrap();
    assert_eq!(limited.allowed_use, SoundUse::NonCommercialShareAlike);
    assert_eq!(
        limited.page_url,
        "https://archive.org/details/jamendo-not-for-money"
    );
    assert!(found.iter().all(|sound| !sound.licence_url.contains("nd")));
}

#[test]
fn a_site_is_not_asked_the_same_thing_twice() {
    let sites = Sites::empty().with_archive().with_incompetech();
    let first = titles(&sites.search("lofi", SoundKind::Music));
    let asked = sites.server.received().len();
    let sites = sites.started_again();
    let mut second = titles(&sites.search("lofi", SoundKind::Music));
    assert_eq!(sites.server.received().len(), asked);
    second.sort();
    let mut first = first;
    first.sort();
    assert_eq!(second, first);
}

#[test]
fn a_request_says_nothing_of_the_user() {
    let sites = Sites::empty().with_archive().with_incompetech();
    sites.search("lofi", SoundKind::Music);
    for request in sites.server.received() {
        let mut names: Vec<&str> = request.headers.keys().map(String::as_str).collect();
        names.sort_unstable();
        names.retain(|name| !["accept", "accept-encoding", "host", "user-agent"].contains(name));
        assert!(names.is_empty(), "{names:?}");
        let agent = &request.headers["user-agent"];
        assert!(
            agent.starts_with("Kadr/") && agent.ends_with(" (open source video editor)"),
            "{agent}"
        );
    }
}

#[test]
fn effects_are_there_at_once_and_commons_adds_to_them() {
    let sites = Sites::empty();
    let answer = include_str!("answers/commons-search-applause.json");
    sites.server.at(
        COMMONS_SEARCH,
        Answer::json(answer).after(Duration::from_millis(300)),
    );
    // Reads the index of effects, once per program.
    sites.search("rooster", SoundKind::Effects);
    let events = sites.search("applaudissements", SoundKind::Effects);
    let found = sounds(&events);
    let first_commons = found
        .iter()
        .position(|sound| sound.source == SoundSite::WikimediaCommons)
        .unwrap();
    assert!(first_commons >= 15);
    assert!(
        found[..first_commons]
            .iter()
            .all(|sound| sound.allowed_use == SoundUse::Free && sound.kind == SoundKind::Effects)
    );
    let commons = &found[first_commons..];
    assert_eq!(commons.len(), 2, "{commons:#?}");
    assert_eq!(
        (commons[0].title.as_str(), commons[0].author.as_str()),
        ("Long applause", "Ann")
    );
    assert_eq!(commons[1].author, "Someone & Co");
    assert_eq!(commons[1].licence_name, "Public domain");
    // Said to be done before Commons answered, then once more.
    let done: Vec<_> = events
        .iter()
        .enumerate()
        .filter_map(|(place, event)| match event {
            SoundSearchEvent::Done { .. } => Some(place),
            _ => None,
        })
        .collect();
    assert_eq!(done, [1, 3]);
    let asked = &sites.server.received_at(COMMONS_SEARCH)[1];
    assert!(
        asked
            .query
            .contains("gsrsearch=applause%20filetype%3Aaudio"),
        "{}",
        asked.query
    );
}

#[test]
fn commons_being_busy_is_not_the_users_concern() {
    let sites = Sites::empty();
    let busy = include_str!("answers/commons-busy.json");
    sites.server.at(COMMONS_SEARCH, Answer::json(busy));
    let events = sites.search("applause", SoundKind::Effects);
    assert_eq!(troubles(&events), []);
    assert!(sounds(&events).len() > 10);
    assert_eq!(sites.server.received_at(COMMONS_SEARCH).len(), 3);
    // Busy the first time only: asked again, and heard.
    let sites = Sites::empty();
    let answer = include_str!("answers/commons-search-applause.json");
    sites.server.at(COMMONS_SEARCH, Answer::json(busy));
    sites.server.at(COMMONS_SEARCH, Answer::json(answer));
    let found = sounds(&sites.search("applause", SoundKind::Effects));
    assert!(found.iter().any(|sound| sound.title == "Long applause"));
}

#[test]
fn words_read_aloud_are_no_effects() {
    let sites = Sites::empty();
    let answer = include_str!("answers/commons-search-camera.json");
    sites.server.at(COMMONS_SEARCH, Answer::json(answer));
    let found = titles(&sites.search("appareil photo", SoundKind::Effects));
    assert_eq!(
        found,
        ["261007 polecatz camera-canon-5d-iii", "Camera focus"]
    );
}

#[test]
fn a_site_asking_for_rest_is_left_alone() {
    let sites = Sites::empty().with_incompetech();
    let busy = Answer::status(429).header("Retry-After", "60");
    sites.server.at(ARCHIVE_SEARCH, busy);
    for typed in ["epic", "dark", "bright"] {
        let events = sites.search(typed, SoundKind::Music);
        assert!(!sounds(&events).is_empty());
        assert_eq!(
            troubles(&events),
            [(SoundSite::InternetArchive, SourceTrouble::Busy)]
        );
    }
    assert_eq!(sites.server.received_at(ARCHIVE_SEARCH).len(), 1);
}

#[test]
fn without_a_connection_the_kept_catalogue_still_answers() {
    let sites = Sites::empty().with_incompetech();
    assert_eq!(sites.search("epic", SoundKind::Music).len(), 4);
    let cache_folder = sites.cache_folder;
    drop(sites.server);
    // Nobody listens at this port any more.
    let closed_port = LocalServer::start().port;
    let library = SoundLibrary::on_local_server(cache_folder.path(), closed_port);
    let search = |kind| {
        let mut events = Vec::new();
        library.search(
            &SoundQuery::read("epic").unwrap(),
            first_page(kind),
            &|| true,
            &mut |event| events.push(event),
        );
        events
    };
    // The address holds the port: another port is another question.
    assert_eq!(
        {
            let mut troubles = troubles(&search(SoundKind::Music));
            troubles.sort_by_key(|(site, _)| *site == SoundSite::InternetArchive);
            troubles
        },
        [
            (SoundSite::Incompetech, SourceTrouble::Offline),
            (SoundSite::InternetArchive, SourceTrouble::Offline)
        ]
    );
    assert_eq!(
        troubles(&search(SoundKind::Effects)),
        [(SoundSite::WikimediaCommons, SourceTrouble::Offline)]
    );
}

#[test]
fn a_page_instead_of_the_catalogue_is_not_kept() {
    let sites = Sites::empty();
    sites
        .server
        .at(PIECES, Answer::new("text/html", "<html>Come back later"));
    let events = sites.search("epic", SoundKind::Music);
    assert!(troubles(&events).contains(&(SoundSite::Incompetech, SourceTrouble::Busy)));
    let sites = sites.with_incompetech().started_again();
    // The first answer at the address was given: the catalogue is next.
    sites.search("epic", SoundKind::Music);
    assert!(!sounds(&sites.search("epic", SoundKind::Music)).is_empty());
}

#[test]
fn a_connection_that_breaks_is_tried_once_more() {
    let sites = Sites::empty();
    sites
        .server
        .at(PIECES, Answer::hung_up())
        .at(GENRES, Answer::json("[{}, {}, {}]").cut_after(2));
    let sites = sites.with_incompetech();
    let events = sites.search("epic", SoundKind::Music);
    assert_eq!(sounds(&events).len(), 10, "{events:?}");
}

#[test]
fn a_search_nobody_wants_any_more_ends_at_once() {
    let sites = Sites::empty().with_incompetech();
    let slow = Answer::json("{}").after(Duration::from_secs(9));
    sites.server.at(ARCHIVE_SEARCH, slow);
    let is_wanted = AtomicBool::new(true);
    let started = Instant::now();
    let mut events = Vec::new();
    sites.library.search(
        &SoundQuery::read("epic").unwrap(),
        first_page(SoundKind::Music),
        &|| is_wanted.load(Ordering::SeqCst),
        &mut |event| {
            is_wanted.store(false, Ordering::SeqCst);
            events.push(event);
        },
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(events.len(), 1, "nothing is said after the search is over");
}

#[test]
fn a_search_left_for_another_asks_no_other_album() {
    const ALBUM_COUNT: usize = 12;
    let sites = Sites::empty().with_incompetech();
    let albums: Vec<_> = (0..ALBUM_COUNT)
        .map(|number| {
            serde_json::json!({
                "identifier": format!("album-{number}"),
                "title": "Epic",
                "licenseurl": "https://creativecommons.org/licenses/by/3.0/",
            })
        })
        .collect();
    let search = serde_json::json!({ "response": { "numFound": ALBUM_COUNT, "docs": albums } });
    sites
        .server
        .at(ARCHIVE_SEARCH, Answer::json(search.to_string()));
    for number in 0..ALBUM_COUNT {
        let path = format!("/archive.org/metadata/album-{number}");
        let slow = Answer::json("{}").after(Duration::from_millis(400));
        sites.server.at(&path, slow);
    }
    let asked = || sites.server.received_at("/archive.org/metadata/").len();
    sites.library.search(
        &SoundQuery::read("epic").unwrap(),
        first_page(SoundKind::Music),
        &|| asked() == 0,
        &mut |_| {},
    );
    // Requests already on their way have time to arrive.
    std::thread::sleep(Duration::from_millis(300));
    assert!((1..=4).contains(&asked()), "{} albums asked", asked());
}

#[test]
fn music_is_heard_by_its_start_and_an_effect_whole() {
    let sites = Sites::empty().with_incompetech();
    let file = fake_mp3(2_000_000);
    sites.server.at(
        EPIC_UNEASE,
        Answer::new("application/octet-stream", file.clone()),
    );
    let sound = sites.epic_unease();
    let heard = sites.library.listen(&sound, &|| true).unwrap();
    assert!(!heard.is_whole);
    assert_eq!(heard.bytes, file[..1_500_000]);
    assert_eq!(
        sites.server.received_at(EPIC_UNEASE)[0].headers["range"],
        "bytes=0-1499999"
    );

    let applause = sounds(&sites.search("applause", SoundKind::Effects)).remove(0);
    let effect = fake_mp3(200_000);
    let item = applause.id.strip_prefix("archive:").unwrap();
    let path = format!("/archive.org/download/{}", item.replace(' ', "%20"));
    // The Archive sends to one of its file servers.
    sites
        .server
        .at(
            &path,
            Answer::redirection(&sites.server.address("/ia1/applause.mp3")),
        )
        .at("/ia1/applause.mp3", Answer::mp3(effect.clone()));
    let heard = sites.library.listen(&applause, &|| true).unwrap();
    assert!(heard.is_whole);
    assert_eq!(heard.bytes, effect);
}

#[test]
fn a_download_goes_on_from_what_was_heard() {
    let sites = Sites::empty().with_incompetech();
    let file = fake_mp3(2_000_000);
    sites.server.at(EPIC_UNEASE, Answer::mp3(file.clone()));
    let sound = sites.epic_unease();
    let heard = sites.library.listen(&sound, &|| true).unwrap();
    let mut progress = Vec::new();
    let path = sites
        .library
        .download(&sound, Some(&heard), &|| true, &mut |step| {
            progress.push(step)
        })
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), file);
    assert_eq!(
        sites.server.received_at(EPIC_UNEASE)[1].headers["range"],
        "bytes=1500000-"
    );
    let step = |received_bytes| SoundProgress {
        received_bytes,
        total_bytes: Some(2_000_000),
    };
    assert_eq!(progress.first(), Some(&step(1_500_000)));
    assert_eq!(progress.last(), Some(&step(2_000_000)));
    sites.library.forget_download(&sound);
    assert_eq!(sites.part_file_count(), 0);
}

#[test]
fn a_sound_heard_whole_is_not_asked_again() {
    let sites = Sites::empty().with_incompetech();
    let file = fake_mp3(90_000);
    sites.server.at(EPIC_UNEASE, Answer::mp3(file.clone()));
    let sound = sites.epic_unease();
    let heard = sites.library.listen(&sound, &|| true).unwrap();
    assert!(heard.is_whole);
    assert_eq!(sites.download(&sound, Some(&heard)).unwrap(), file);
    assert_eq!(sites.server.received_at(EPIC_UNEASE).len(), 1);
}

#[test]
fn a_cut_download_goes_on_where_it_stopped() {
    let sites = Sites::empty().with_incompetech();
    let file = fake_mp3(600_000);
    sites
        .server
        .at(EPIC_UNEASE, Answer::mp3(file.clone()).cut_after(250_000))
        .at(EPIC_UNEASE, Answer::mp3(file.clone()));
    let sound = sites.epic_unease();
    let cut = sites.download(&sound, None);
    assert!(
        matches!(cut, Err(SoundFetchError::Interrupted(_))),
        "{cut:?}"
    );
    assert_eq!(sites.part_file_count(), 1);
    assert_eq!(sites.download(&sound, None).unwrap(), file);
    let asked = sites.server.received_at(EPIC_UNEASE);
    assert!(!asked[0].headers.contains_key("range"));
    let range = &asked[1].headers["range"];
    assert!(
        range.starts_with("bytes=") && range != "bytes=0-",
        "{range}"
    );
}

#[test]
fn a_server_without_ranges_or_a_file_that_changed_is_taken_from_the_start() {
    let file = fake_mp3(500_000);
    for second in [
        Answer::mp3(file.clone()).without_ranges(),
        // Shorter than what was kept: 416, then whole.
        Answer::mp3(fake_mp3(40_000)),
    ] {
        let expected = second.body.clone();
        let sites = Sites::empty().with_incompetech();
        sites
            .server
            .at(EPIC_UNEASE, Answer::mp3(file.clone()).cut_after(100_000))
            .at(EPIC_UNEASE, second.clone())
            .at(EPIC_UNEASE, second);
        let sound = sites.epic_unease();
        sites.download(&sound, None).unwrap_err();
        assert_eq!(sites.download(&sound, None).unwrap(), expected);
    }
}

#[test]
fn a_stopped_download_keeps_what_it_has_and_a_silent_one_is_given_up() {
    let sites = Sites::empty().with_incompetech();
    let file = fake_mp3(5_000_000);
    sites.server.at(
        EPIC_UNEASE,
        Answer::mp3(file.clone()).paced(Duration::from_millis(40)),
    );
    let sound = sites.epic_unease();
    let is_wanted = AtomicBool::new(true);
    let started = Instant::now();
    let stopped = sites.library.download(
        &sound,
        None,
        &|| is_wanted.load(Ordering::SeqCst),
        &mut |step| {
            if step.received_bytes > 100_000 {
                is_wanted.store(false, Ordering::SeqCst);
            }
        },
    );
    assert!(
        matches!(stopped, Err(SoundFetchError::Stopped)),
        "{stopped:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(sites.part_file_count(), 1);

    let sites = Sites::empty().with_incompetech();
    sites
        .server
        .at(EPIC_UNEASE, Answer::mp3(file).paced(Duration::from_secs(3)));
    let silent = sites.download(&sites.epic_unease(), None);
    assert!(
        matches!(silent, Err(SoundFetchError::Interrupted(_))),
        "{silent:?}"
    );
}

#[test]
fn what_is_not_a_sound_is_refused_and_not_kept() {
    let mp3 = fake_mp3(1_000);
    for (answer, why) in [
        (Answer::new("text/html", "<html>"), "a page"),
        (
            Answer::mp3("<html><body>Not here"),
            "a page said to be a sound",
        ),
        (Answer::new("image/jpeg", mp3.clone()), "another type"),
        (Answer::mp3(""), "nothing"),
        (Answer::status(404), "no file"),
        (
            Answer::redirection("http://127.0.0.1:1/x.mp3"),
            "another place",
        ),
        (
            Answer::redirection("https://example.com/x.mp3"),
            "another site",
        ),
        (Answer::status(302), "a redirection to nowhere"),
    ] {
        let sites = Sites::empty().with_incompetech();
        sites.server.at(EPIC_UNEASE, answer);
        let sound = sites.epic_unease();
        let refused = sites.download(&sound, None);
        assert!(
            matches!(refused, Err(SoundFetchError::Refused(_))),
            "{why}: {refused:?}"
        );
        let refused = sites.library.listen(&sound, &|| true);
        assert!(
            matches!(refused, Err(SoundFetchError::Refused(_))),
            "{why}: {refused:?}"
        );
        // At most an empty file, that the next try fills.
        let left: u64 = fs::read_dir(sites.cache_folder.path().join("downloads"))
            .unwrap()
            .map(|file| file.unwrap().metadata().unwrap().len())
            .sum();
        assert_eq!(left, 0, "{why}");
    }
}

#[test]
fn a_file_too_large_is_refused_before_it_is_received() {
    let sites = Sites::empty().with_incompetech();
    let large = Answer::mp3(fake_mp3(41 * 1024 * 1024));
    sites.server.at(EPIC_UNEASE, large);
    let sound = sites.epic_unease();
    let started = Instant::now();
    let refused = sites.download(&sound, None);
    assert!(
        matches!(refused, Err(SoundFetchError::Refused(_))),
        "{refused:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(matches!(
        sites.library.listen(&sound, &|| true),
        Err(SoundFetchError::Refused(_))
    ));
}

#[test]
fn redirections_that_never_end_are_refused() {
    let sites = Sites::empty().with_incompetech();
    let again = sites.server.address(EPIC_UNEASE);
    sites.server.at(EPIC_UNEASE, Answer::redirection(&again));
    let sound = sites.epic_unease();
    let refused = sites.download(&sound, None);
    assert!(
        matches!(refused, Err(SoundFetchError::Refused(_))),
        "{refused:?}"
    );
    assert_eq!(sites.server.received_at(EPIC_UNEASE).len(), 5);
}

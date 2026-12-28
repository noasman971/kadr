//! The sound of a video whose page the app reads itself, as a phone does: the
//! page is played by the test, and the sound received from a server of this
//! computer. Nothing asks YouTube.

// Helper functions unwrap too: clippy only allows it in the tests themselves.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use kadr_sounds::{
    ReceivedVideoSound, SoundProgress, VideoLink, VideoPage, VideoPageReader, VideoPageSound,
    VideoPages, VideoSoundError, VideoSoundStep,
};
use support::{Answer, LocalServer};
use tempfile::TempDir;

type PageAnswer = Result<VideoPage, VideoSoundError>;

/// How much of a sound is asked at once: less than the longest ones here.
const PIECE_IN_BYTES: u64 = 80_000;

/// Gives pages in turn; keeps whoever asks waiting once there is none left.
#[derive(Default)]
struct PagesInTurn {
    pages: Mutex<Vec<PageAnswer>>,
    waiting: Mutex<Vec<Sender<PageAnswer>>>,
}

impl VideoPageReader for PagesInTurn {
    fn read_page(&self, link: &VideoLink, answer: Sender<PageAnswer>) {
        assert_eq!(
            link.page_url(),
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
        );
        let mut pages = self.pages.lock().unwrap();
        if pages.is_empty() {
            self.waiting.lock().unwrap().push(answer);
        } else {
            answer.send(pages.remove(0)).unwrap();
        }
    }
}

/// The pages a video has, one for each time it is read, and the folder its sound
/// goes to.
struct Scene {
    folder: TempDir,
    server: LocalServer,
    reader: Arc<PagesInTurn>,
}

impl Scene {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            server: LocalServer::start(),
            reader: Arc::default(),
        }
    }

    fn sound(&self, path: &str) -> VideoPageSound {
        VideoPageSound {
            address: self.server.address(path),
            is_aac: true,
            bit_rate: 128,
            channel_count: 2,
            is_original: true,
        }
    }

    /// A video with one sound, at `path` of the server.
    fn page(&self, path: &str) -> VideoPage {
        VideoPage {
            title: "Big Buck Bunny".to_string(),
            author: "Blender".to_string(),
            duration_in_seconds: 635.0,
            licence: "Creative Commons Attribution licence (reuse allowed)".to_string(),
            is_live: false,
            sounds: vec![self.sound(path)],
        }
    }

    fn is_read_as(&self, page: PageAnswer) -> &Self {
        self.reader.pages.lock().unwrap().push(page);
        self
    }

    fn work_folder(&self) -> PathBuf {
        self.folder.path().join("work")
    }

    fn fetch_while(
        &self,
        wanted: &dyn Fn() -> bool,
    ) -> (
        Result<ReceivedVideoSound, VideoSoundError>,
        Vec<VideoSoundStep>,
    ) {
        let link = VideoLink::read("https://youtu.be/aqz-KE-bpKQ?si=shared").unwrap();
        let mut steps = Vec::new();
        let pages =
            VideoPages::on_local_server(self.reader.clone(), self.server.port, PIECE_IN_BYTES);
        let result = pages.fetch_sound(&link, &self.work_folder(), wanted, &mut |step| {
            steps.push(step);
        });
        (result, steps)
    }

    fn fetch(
        &self,
    ) -> (
        Result<ReceivedVideoSound, VideoSoundError>,
        Vec<VideoSoundStep>,
    ) {
        self.fetch_while(&|| true)
    }

    /// The `Range` of each request the server got for `path`.
    fn ranges_asked(&self, path: &str) -> Vec<String> {
        self.server
            .received_at(path)
            .iter()
            .map(|request| request.headers.get("range").cloned().unwrap_or_default())
            .collect()
    }
}

fn sound_bytes(size: usize) -> Vec<u8> {
    support::fake_mp3(size)
}

fn aac(bytes: &[u8]) -> Answer {
    Answer::new("audio/mp4", bytes)
}

#[test]
fn a_video_s_sound_is_received_from_its_page() {
    let scene = Scene::new();
    let bytes = sound_bytes(200_000);
    scene.server.at("/140", aac(&bytes));
    scene.is_read_as(Ok(scene.page("/140")));
    let (result, steps) = scene.fetch();
    let received = result.unwrap();
    assert_eq!(received.sound.id, "youtube:aqz-KE-bpKQ");
    assert_eq!(received.sound.title, "Big Buck Bunny");
    assert_eq!(received.sound.author, "Blender");
    assert_eq!(received.sound.licence_name, "CC BY 4.0");
    assert_eq!(received.sound.duration_in_seconds, Some(635.0));
    assert_eq!(received.file, scene.work_folder().join("sound.m4a"));
    assert_eq!(fs::read(&received.file).unwrap(), bytes);
    assert!(matches!(&steps[0], VideoSoundStep::Found(facts) if facts.author == "Blender"));
    assert_eq!(
        steps.last(),
        Some(&VideoSoundStep::Received(SoundProgress {
            received_bytes: 200_000,
            total_bytes: Some(200_000),
        }))
    );
    // Asked for more at once, YouTube sends it at the pace it is listened to.
    assert_eq!(
        scene.ranges_asked("/140"),
        ["bytes=0-79999", "bytes=80000-159999", "bytes=160000-239999"]
    );
}

#[test]
fn a_sound_that_ends_with_a_piece_is_whole() {
    let scene = Scene::new();
    let bytes = sound_bytes(160_000);
    scene.server.at("/140", aac(&bytes));
    scene.is_read_as(Ok(scene.page("/140")));
    let received = scene.fetch().0.unwrap();
    assert_eq!(fs::read(received.file).unwrap(), bytes);
    assert_eq!(scene.ranges_asked("/140").len(), 2);
}

#[test]
fn the_video_s_own_sound_is_chosen_then_aac_then_the_best() {
    let scene = Scene::new();
    let page = VideoPage {
        sounds: vec![
            VideoPageSound {
                bit_rate: 48,
                ..scene.sound("/low")
            },
            scene.sound("/chosen"),
            VideoPageSound {
                is_aac: false,
                bit_rate: 160,
                ..scene.sound("/opus")
            },
            VideoPageSound {
                channel_count: 6,
                bit_rate: 384,
                ..scene.sound("/cinema")
            },
            VideoPageSound {
                is_original: false,
                bit_rate: 256,
                ..scene.sound("/dubbed")
            },
        ],
        ..scene.page("/")
    };
    scene.server.at("/chosen", aac(b"aac"));
    scene.is_read_as(Ok(page.clone()));
    assert_eq!(scene.fetch().0.unwrap().file.extension().unwrap(), "m4a");

    // Without AAC, the best of the others.
    let without_aac = VideoPage {
        sounds: vec![page.sounds[2].clone(), page.sounds[4].clone()],
        ..page
    };
    scene
        .server
        .at("/opus", Answer::new("audio/webm", b"opus".as_slice()));
    scene.is_read_as(Ok(without_aac));
    let received = scene.fetch().0.unwrap();
    assert_eq!(received.file.extension().unwrap(), "webm");
    assert_eq!(fs::read(received.file).unwrap(), b"opus");
}

#[test]
fn a_sound_that_is_cut_goes_on_from_there() {
    let scene = Scene::new();
    let bytes = sound_bytes(100_000);
    scene
        .server
        .at("/140", aac(&bytes).cut_after(40_000))
        .at("/140", Answer::hung_up())
        .at("/140", aac(&bytes).cut_after(30_000))
        .at("/140", aac(&bytes));
    scene.is_read_as(Ok(scene.page("/140")));
    let received = scene.fetch().0.unwrap();
    assert_eq!(fs::read(received.file).unwrap(), bytes);
    let ranges = scene.ranges_asked("/140");
    assert_eq!(ranges.first().unwrap(), "bytes=0-79999");
    assert_eq!(ranges.last().unwrap(), "bytes=70000-149999");
}

#[test]
fn a_server_busy_for_a_moment_is_asked_again() {
    let scene = Scene::new();
    let bytes = sound_bytes(200_000);
    let busy = || Answer::status(503).header("Retry-After", "60");
    scene
        .server
        .at("/140", aac(&bytes).cut_after(60_000))
        .at("/140", busy())
        .at("/140", Answer::status(429))
        .at("/140", aac(&bytes))
        .at("/140", busy())
        .at("/140", aac(&bytes));
    scene.is_read_as(Ok(scene.page("/140")));
    let received = scene.fetch().0.unwrap();
    assert_eq!(fs::read(received.file).unwrap(), bytes);
}

#[test]
fn a_site_that_forgets_what_was_received_starts_again() {
    let scene = Scene::new();
    let bytes = sound_bytes(100_000);
    scene
        .server
        .at("/140", aac(&bytes).cut_after(60_000))
        .at("/140", aac(&bytes).without_ranges().cut_after(90_000))
        .at("/140", aac(&bytes).without_ranges());
    scene.is_read_as(Ok(scene.page("/140")));
    let received = scene.fetch().0.unwrap();
    assert_eq!(fs::read(received.file).unwrap(), bytes);
}

#[test]
fn a_connection_that_never_comes_back_ends_the_download() {
    let scene = Scene::new();
    scene
        .server
        .at("/140", aac(&sound_bytes(100_000)).cut_after(60_000))
        .at("/140", Answer::hung_up());
    scene.is_read_as(Ok(scene.page("/140")));
    let error = scene.fetch().0.unwrap_err();
    assert!(
        matches!(
            error,
            VideoSoundError::Busy(_) | VideoSoundError::Offline(_)
        ),
        "{error:?}"
    );
}

#[test]
fn an_address_refused_in_the_middle_has_the_page_read_again() {
    let scene = Scene::new();
    let bytes = sound_bytes(100_000);
    // The phone changed networks in the middle: its address is no longer good.
    scene
        .server
        .at("/old", aac(&bytes).cut_after(60_000))
        .at("/old", Answer::status(403))
        .at("/new", aac(&bytes));
    scene
        .is_read_as(Ok(scene.page("/old")))
        .is_read_as(Ok(scene.page("/new")));
    let received = scene.fetch().0.unwrap();
    assert_eq!(fs::read(received.file).unwrap(), bytes);
}

#[test]
fn addresses_refused_as_soon_as_given_have_the_page_read_up_to_five_times() {
    let scene = Scene::new();
    let bytes = sound_bytes(100_000);
    scene
        .server
        .at("/refused", Answer::status(403))
        .at("/140", aac(&bytes));
    for _ in 0..4 {
        scene.is_read_as(Ok(scene.page("/refused")));
    }
    scene.is_read_as(Ok(scene.page("/140")));
    let received = scene.fetch().0.unwrap();
    assert_eq!(fs::read(received.file).unwrap(), bytes);

    // Refused five times, it is said, and a sixth page is not asked for.
    for _ in 0..6 {
        scene.is_read_as(Ok(scene.page("/refused")));
    }
    let error = scene.fetch().0.unwrap_err();
    assert_eq!(scene.reader.pages.lock().unwrap().len(), 1);
    assert!(
        matches!(error, VideoSoundError::NotUnderstood(_)),
        "{error:?}"
    );
}

#[test]
fn a_page_in_place_of_a_sound_is_never_kept() {
    let scene = Scene::new();
    scene
        .server
        .at("/140", Answer::new("text/html", "<html>".as_bytes()));
    for _ in 0..5 {
        scene.is_read_as(Ok(scene.page("/140")));
    }
    let error = scene.fetch().0.unwrap_err();
    assert!(
        matches!(error, VideoSoundError::NotUnderstood(_)),
        "{error:?}"
    );
}

#[test]
fn lives_and_very_long_videos_are_refused_before_anything_is_received() {
    let scene = Scene::new();
    let page = scene.page("/140");
    scene.is_read_as(Ok(VideoPage {
        is_live: true,
        sounds: Vec::new(),
        ..page.clone()
    }));
    assert!(matches!(scene.fetch().0, Err(VideoSoundError::Live)));
    scene.is_read_as(Ok(VideoPage {
        duration_in_seconds: 7201.0,
        ..page
    }));
    let (result, steps) = scene.fetch();
    assert!(matches!(result, Err(VideoSoundError::TooLong)));
    assert_eq!(steps, []);
    assert_eq!(scene.server.received(), []);
}

#[test]
fn a_video_nobody_may_see_is_not_read_twice() {
    let scene = Scene::new();
    let private = VideoSoundError::Unavailable("This video is private".to_string());
    scene
        .is_read_as(Err(private))
        .is_read_as(Ok(scene.page("/140")));
    assert!(matches!(
        scene.fetch().0,
        Err(VideoSoundError::Unavailable(_))
    ));
    assert_eq!(scene.reader.pages.lock().unwrap().len(), 1);
}

#[test]
fn a_page_without_a_sound_is_read_once_more() {
    let scene = Scene::new();
    scene.server.at("/140", aac(b"aac"));
    let silent = VideoPage {
        sounds: Vec::new(),
        ..scene.page("/")
    };
    scene
        .is_read_as(Ok(silent))
        .is_read_as(Ok(scene.page("/140")));
    assert!(scene.fetch().0.is_ok());
}

#[test]
fn nobody_waits_for_a_page_that_is_not_wanted_any_more() {
    let scene = Scene::new();
    // No page is given: the reader never answers.
    let looks = Cell::new(0);
    let wanted = || {
        looks.set(looks.get() + 1);
        looks.get() < 4
    };
    let (result, _) = scene.fetch_while(&wanted);
    assert!(matches!(result, Err(VideoSoundError::Stopped)));
}

#[test]
fn a_reader_that_ends_without_a_word_is_an_error() {
    struct Silent;
    impl VideoPageReader for Silent {
        fn read_page(&self, _: &VideoLink, _: Sender<PageAnswer>) {}
    }
    let folder = tempfile::tempdir().unwrap();
    let link = VideoLink::read("https://youtu.be/aqz-KE-bpKQ").unwrap();
    let result = VideoPages::on_local_server(Arc::new(Silent), 1, PIECE_IN_BYTES).fetch_sound(
        &link,
        folder.path(),
        &|| true,
        &mut |_| {},
    );
    assert!(matches!(result, Err(VideoSoundError::NotUnderstood(_))));
}

#[test]
fn a_page_is_read_as_the_phone_s_plugin_writes_it() {
    let page: VideoPage = serde_json::from_str(
        r#"{"title":"Me at the zoo","author":"jawed","durationInSeconds":19,
            "licence":"YouTube licence","isLive":false,
            "sounds":[{"address":"https://rr5---sn-x.googlevideo.com/videoplayback?itag=140",
                       "isAac":true,"bitRate":128,"channelCount":2,"isOriginal":true}]}"#,
    )
    .unwrap();
    assert_eq!(page.duration_in_seconds, 19.0);
    assert_eq!(page.sounds[0].bit_rate, 128);
    // What YouTube does not say is left out.
    let bare: VideoPage = serde_json::from_str(r#"{"isLive":true}"#).unwrap();
    assert!(bare.is_live && bare.sounds.is_empty());
}

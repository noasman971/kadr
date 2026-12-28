//! Music and sound effects found on the internet, added to a phone's project
//! (decision record 0156), on the computer: a server of this computer plays the
//! sites, and the media backend really reads the MP3 received.

// Test helpers unwrap: a failure should stop the test at once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../../../crates/kadr-sounds/tests/support/mod.rs"]
mod local_server;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use kadr_app_backend::command_error::{CommandResult, ErrorCode};
use kadr_app_backend::editing::EditResponse;
use kadr_app_backend::open_project::OpenProject;
use kadr_app_backend::sound_search::{
    AddFoundSoundRequest, SoundAdditionProgress, SoundSearch, SoundSearchRequest,
    project_sound_credits,
};
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan};
use kadr_engine::{RendererPreference, create_platform_media_backend};
use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};
use kadr_mobile_lib::app_folders::AppFolders;
use kadr_mobile_lib::app_state::MobileState;
use kadr_mobile_lib::editor::create_project_from_video;
use kadr_mobile_lib::sound_search_commands::{land_sound, start_adding_sound};
use kadr_mobile_lib::trial_folder::TrialFolder;
use local_server::{Answer, LocalServer};
use tempfile::TempDir;

const SECOND: u64 = TICKS_PER_SECOND;
const PIECES: &str = "/incompetech.com/music/royalty-free/pieces.json";
const GENRES: &str = "/incompetech.com/music/royalty-free/genre.json";
const EPIC_UNEASE: &str = "/incompetech.com/music/royalty-free/mp3-royaltyfree/Epic%20Unease.mp3";
const EPIC_UNEASE_ID: &str = "incompetech:USUAN1100406";
const EPIC_UNEASE_FILE: &str = "Epic Unease - Kevin MacLeod (incompetech.com).mp3";

/// A real MP3 file of silence: frames of 128 kbit/s at 44.1 kHz, 26 ms each, whose
/// every bit after the header is zero.
fn silent_mp3(frame_count: usize) -> Vec<u8> {
    const FRAME_IN_BYTES: usize = 417;
    let mut frame = vec![0_u8; FRAME_IN_BYTES];
    frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    frame.repeat(frame_count)
}

/// The sites, the app in a folder of its own, and a four-second video open.
struct Phone {
    server: LocalServer,
    app: MobileState,
    _folder: TempDir,
}

impl Phone {
    fn new() -> Self {
        let server = LocalServer::start();
        let pieces =
            include_str!("../../../../crates/kadr-sounds/tests/answers/incompetech-pieces.json");
        let genres =
            include_str!("../../../../crates/kadr-sounds/tests/answers/incompetech-genre.json");
        server
            .at(PIECES, Answer::json(pieces))
            .at(GENRES, Answer::json(genres))
            .at(EPIC_UNEASE, Answer::mp3(silent_mp3(1_000)));
        let folder = tempfile::tempdir().unwrap();
        let app = MobileState::start(
            AppFolders::create(folder.path().join("app")).unwrap(),
            TrialFolder::create(folder.path().join("trial")).unwrap(),
            Arc::from(create_platform_media_backend().unwrap()),
            // A test opens no GPU.
            RendererPreference::CpuOnly,
            SoundSearch::on_local_server(&folder.path().join("cache"), server.port),
            |_| None,
        )
        .unwrap();
        let phone = Self {
            server,
            app,
            _folder: folder,
        };
        phone.open_new_project("VID_1.mp4");
        phone.search("Epic Unease");
        phone
    }

    fn open_new_project(&self, video_name: &str) {
        let video = self.app.folders.media_folder().join(video_name);
        let duration = TimeSpan::from_whole_seconds(4);
        write_test_video(
            self.app.backend.as_ref(),
            &TestVideoDescription {
                output_path: video.clone(),
                width_in_pixels: 320,
                height_in_pixels: 240,
                frame_rate: FrameRate::FPS_30,
                duration,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::every_second(
                    1_000.0,
                    0.5,
                    duration,
                    TimeSpan::from_milliseconds(100),
                ),
            },
        )
        .unwrap();
        let project_path = self.app.folders.new_project_path_for(&video);
        let project = create_project_from_video(self.app.backend.as_ref(), &video, project_path);
        self.app.replace_project(Some(project.unwrap()));
    }

    fn search(&self, query: &str) {
        let request = serde_json::json!({
            "query": query, "kind": "music", "showsRestricted": false, "page": 1
        });
        let request: SoundSearchRequest = serde_json::from_value(request).unwrap();
        self.app.sound_search.search(&request, |_| {});
    }

    /// Adds the piece at one second, as `add_found_sound` does.
    fn add(
        &self,
        opening_identity: u64,
        on_progress: impl FnMut(SoundAdditionProgress),
    ) -> CommandResult<EditResponse> {
        let request = AddFoundSoundRequest {
            sound_id: EPIC_UNEASE_ID.to_string(),
            start_ticks: SECOND,
            opening_identity,
        };
        let addition = start_adding_sound(&self.app, &request)?;
        let fetched =
            self.app
                .sound_search
                .fetch_file(&addition, self.app.backend.as_ref(), on_progress)?;
        land_sound(&self.app, fetched, addition.landing())
    }

    fn opening(&self) -> u64 {
        self.app.editor.lock().as_ref().unwrap().identity()
    }

    /// The names of the media folder's files, but for the videos'.
    fn sound_files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.app.folders.media_folder())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| !name.ends_with(".mp4"))
            .collect();
        names.sort();
        names
    }
}

fn code_of<Output>(result: CommandResult<Output>) -> ErrorCode {
    result.err().expect("it should have failed").code
}

#[test]
fn a_found_sound_goes_to_the_media_folder_and_is_credited_once_the_project_is_reopened() {
    let phone = Phone::new();
    let mut last_progress = None;
    let answer = phone
        .add(phone.opening(), |progress| last_progress = Some(progress))
        .unwrap();
    assert_eq!(last_progress.unwrap().received_bytes, 417_000);
    assert_eq!(answer.view.undo_label.as_deref(), Some("addFoundSound"));
    let created = answer.outcome.created_clip_ids[0];
    let clip = answer
        .view
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == created)
        .unwrap();
    // 26 s of music: it ends with the four seconds of video.
    assert_eq!(
        (clip.start_ticks, clip.duration_ticks),
        (SECOND, 3 * SECOND)
    );
    assert_eq!(answer.view.duration_ticks, 4 * SECOND);
    assert_eq!(
        phone.sound_files(),
        [
            EPIC_UNEASE_FILE.to_string(),
            format!("{EPIC_UNEASE_FILE}.credit.json")
        ]
    );

    let project_path = phone.app.folders.project_path("VID_1.kadr").unwrap();
    phone.app.replace_project(None);
    let reopened = reopen(&project_path);
    let credits = project_sound_credits(reopened.project());
    assert_eq!(credits.sound_count, 1);
    let text = credits.text.unwrap();
    assert!(text.contains("Kevin MacLeod"), "{text}");
}

fn reopen(project_path: &Path) -> OpenProject {
    let backend = create_platform_media_backend().unwrap();
    OpenProject::open(project_path.to_path_buf(), &|media_path| {
        backend.describe_video_stream(media_path).ok()
    })
    .unwrap()
}

#[test]
fn leaving_the_project_stops_the_download_and_leaves_no_file() {
    let phone = Phone::new();
    let first = phone.opening();
    let stopped = phone.add(first, |_| phone.app.replace_project(None));
    assert_eq!(code_of(stopped), ErrorCode::Superseded);
    assert!(phone.sound_files().is_empty());
    assert_eq!(phone.server.received_at(EPIC_UNEASE).len(), 1);

    // A page that still shows the project left cannot add to the next one.
    phone.open_new_project("VID_2.mp4");
    assert_eq!(code_of(phone.add(first, |_| {})), ErrorCode::ProjectChanged);
    assert!(phone.sound_files().is_empty());
}

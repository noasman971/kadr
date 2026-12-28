//! The sound of a video whose link was given: the program that reads it is
//! downloaded from a server of this computer, or played by a script. Nothing
//! asks GitHub or YouTube.

// Helper functions unwrap too: clippy only allows it in the tests themselves.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(not(target_os = "android"))]

mod support;
#[path = "support/video_program.rs"]
mod video_program;

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kadr_sounds::{
    SoundFetchError, SoundProgress, VideoLink, VideoSoundError, VideoSoundStep, VideoTool,
};
use sha2::{Digest, Sha256};
use support::{Answer, LocalServer};
use tempfile::TempDir;
use video_program::{Turn, VideoProgram};

const LATEST: &str = "/github.com/yt-dlp/yt-dlp/releases/latest/download";

fn link() -> VideoLink {
    VideoLink::read("https://youtu.be/aqz-KE-bpKQ?si=shared").unwrap()
}

/// A stand-in, and the folder its sounds go to.
struct Scene {
    folder: TempDir,
    program: VideoProgram,
    tool: VideoTool,
}

impl Scene {
    fn new(without_engine: &Turn, with_engine: &Turn) -> Self {
        let folder = tempfile::tempdir().unwrap();
        // A folder name that a script, a command line or yt-dlp could misread.
        let programs = folder.path().join("L'été 100% & co");
        let program = VideoProgram::write(&programs, without_engine, with_engine);
        let tool = VideoTool::stand_in(programs, program.path.clone());
        Self {
            folder,
            program,
            tool,
        }
    }

    fn work_folder(&self) -> PathBuf {
        self.folder.path().join("50% work")
    }

    fn fetch(
        &self,
    ) -> (
        Result<(String, PathBuf), VideoSoundError>,
        Vec<VideoSoundStep>,
    ) {
        let mut steps = Vec::new();
        let result = self
            .tool
            .fetch_sound(&link(), &self.work_folder(), &|| true, &mut |step| {
                steps.push(step);
            })
            .map(|received| (received.sound.title, received.file));
        (result, steps)
    }
}

#[test]
fn a_video_s_sound_is_fetched_in_one_run() {
    let scene = Scene::new(&Turn::gives("the sound"), &Turn::fails_with("ERROR: no"));
    let (result, steps) = scene.fetch();
    let (title, file) = result.unwrap();
    assert_eq!(title, "Big Buck Bunny");
    assert_eq!(fs::read(&file).unwrap(), b"the sound");
    assert_eq!(file.parent(), Some(scene.work_folder().as_path()));

    let VideoSoundStep::Found(facts) = &steps[0] else {
        panic!("what the video is comes first: {steps:?}");
    };
    assert!(facts.is_creative_commons());
    assert_eq!(facts.author, "Blender");
    assert_eq!(
        steps.last(),
        Some(&VideoSoundStep::Received(SoundProgress {
            received_bytes: 4000,
            total_bytes: Some(4000)
        }))
    );
    let runs = scene.program.runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    // Nothing of what was pasted, nor of the user's own settings.
    assert!(runs[0].contains("https://www.youtube.com/watch?v=aqz-KE-bpKQ"));
    assert!(!runs[0].contains("shared"));
    assert!(runs[0].contains("--ignore-config") && runs[0].contains("--no-plugin-dirs"));
}

#[test]
fn what_the_program_does_not_understand_is_tried_with_the_engine() {
    let scene = Scene::new(
        &Turn::fails_with("ERROR: [youtube] a: Requested format is not available."),
        &Turn::gives("the sound"),
    );
    scene.fetch().0.unwrap();
    assert_eq!(scene.program.runs().len(), 2);
}

#[test]
fn an_address_refused_is_asked_again_before_the_engine_is_tried() {
    let scene = Scene::new(
        &Turn::fails_with("ERROR: unable to download video data: HTTP Error 403: Forbidden"),
        &Turn::gives("the sound"),
    );
    scene.fetch().0.unwrap();
    let runs = scene.program.runs();
    let with_engine = runs.iter().filter(|run| run.contains("quickjs:")).count();
    assert_eq!((runs.len(), with_engine), (4, 1), "{runs:?}");
}

#[test]
fn a_video_nobody_may_see_is_not_tried_twice() {
    let scene = Scene::new(
        &Turn::fails_with("ERROR: [youtube] a: Private video. Sign in"),
        &Turn::gives("the sound"),
    );
    let (result, _) = scene.fetch();
    assert!(matches!(result, Err(VideoSoundError::Unavailable(_))));
    assert_eq!(scene.program.runs().len(), 1);
}

#[test]
fn lives_and_very_long_videos_are_refused_before_they_are_received() {
    let live = Turn::says(r#"KADR-VIDEO {"title": "Live", "live_status": "is_live"}"#).then_waits();
    let scene = Scene::new(&live, &live);
    assert!(matches!(scene.fetch().0, Err(VideoSoundError::Live)));
    assert!(!scene.program.waited_to_the_end());

    let long = Turn::says(r#"KADR-VIDEO {"title": "Ten hours", "duration": 36000}"#).then_waits();
    let scene = Scene::new(&long, &long);
    assert!(matches!(scene.fetch().0, Err(VideoSoundError::TooLong)));
    assert!(!scene.program.waited_to_the_end());
}

#[test]
fn stopping_ends_the_program_and_what_it_started() {
    let turn = Turn::gives("the sound").then_waits();
    let scene = Scene::new(&turn, &turn);
    let is_found = Cell::new(false);
    let result = scene.tool.fetch_sound(
        &link(),
        &scene.work_folder(),
        &|| !is_found.get(),
        &mut |step| is_found.set(matches!(step, VideoSoundStep::Found(_)) || is_found.get()),
    );
    assert!(matches!(result, Err(VideoSoundError::Stopped)));
    assert!(!scene.program.waited_to_the_end());
    scene
        .program
        .wait_for_the_end_of_what_it_started(&scene.work_folder());
}

#[test]
fn the_second_try_starts_from_nothing() {
    let half_done = Turn {
        fails_with: Some("ERROR: [youtube] a: Something new\n".to_string()),
        ..Turn::gives("the first try's sound")
    };
    let scene = Scene::new(&half_done, &Turn::fails_with("ERROR: Something else"));
    let (result, _) = scene.fetch();
    assert!(matches!(result, Err(VideoSoundError::NotUnderstood(_))));
    assert!(!scene.work_folder().join("sound.m4a").exists());
}

#[test]
fn a_program_that_is_gone_is_said_so() {
    let folder = tempfile::tempdir().unwrap();
    let gone = folder.path().join(program_name("yt-dlp"));
    let tool = VideoTool::stand_in(folder.path().to_path_buf(), gone);
    assert!(!tool.is_installed());
    let refused = tool.fetch_sound(&link(), &folder.path().join("work"), &|| true, &mut |_| {});
    assert!(matches!(refused, Err(VideoSoundError::ProgramRefused(_))));
}

/// A tool with its QuickJS-ng, whose checksum Kadr knows: only yt-dlp is
/// received.
fn tool_without_reader(folder: &Path, server: &LocalServer) -> VideoTool {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(program_name("qjs")), "the engine").unwrap();
    VideoTool::on_local_server(folder.to_path_buf(), server.port)
}

fn program_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Every yt-dlp program of a release is `program`, with its checksum beside it.
fn publish(server: &LocalServer, program: &[u8], announced: &[u8]) {
    let names = [
        "yt-dlp.exe",
        "yt-dlp_arm64.exe",
        "yt-dlp_macos",
        "yt-dlp_linux",
        "yt-dlp_linux_aarch64",
    ];
    let checksum: String = Sha256::digest(announced)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let checksums: String = names
        .iter()
        .map(|name| format!("{checksum}  {name}\n"))
        .collect();
    server.at(
        &format!("{LATEST}/SHA2-256SUMS"),
        Answer::new("application/octet-stream", checksums),
    );
    for name in names {
        server.at(
            &format!("{LATEST}/{name}"),
            Answer::new("application/octet-stream", program),
        );
    }
}

#[test]
fn the_program_is_received_checked_and_updated() {
    let server = LocalServer::start();
    let folder = tempfile::tempdir().unwrap();
    let tool = tool_without_reader(folder.path(), &server);
    let reader = folder.path().join(program_name("yt-dlp"));
    let program = vec![7_u8; 300_000];
    publish(&server, &program, &program);
    // What the server gives the second time.
    publish(&server, b"newer", b"newer");
    assert!(!tool.is_installed());
    assert!(tool.download_size_in_bytes().unwrap() > 20_000_000);

    let mut last = None;
    tool.install(&|| true, &mut |progress| last = Some(progress))
        .unwrap();
    assert!(tool.is_installed());
    assert!(fs::read(&reader).unwrap() == program);
    assert_eq!(last.unwrap().received_bytes, 300_000);
    // Already there: nothing is asked again.
    tool.install(&|| true, &mut |_| {}).unwrap();
    assert_eq!(server.received().len(), 2);

    // Just received: another link that failed at the same time asks nothing.
    tool.update(&|| true, &mut |_| {}).unwrap();
    assert!(fs::read(&reader).unwrap() == program);
    let an_hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&reader)
        .unwrap()
        .set_modified(an_hour_ago)
        .unwrap();
    tool.update(&|| true, &mut |_| {}).unwrap();
    assert_eq!(fs::read(&reader).unwrap(), b"newer");
}

#[test]
fn a_program_that_is_not_the_one_announced_is_not_kept() {
    let server = LocalServer::start();
    let folder = tempfile::tempdir().unwrap();
    let tool = tool_without_reader(folder.path(), &server);
    publish(&server, b"something else", b"yt-dlp");
    let refused = tool.install(&|| true, &mut |_| {});
    assert!(matches!(refused, Err(SoundFetchError::Refused(_))));
    assert!(!tool.is_installed());
    let left: Vec<_> = fs::read_dir(folder.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "only the engine: {left:?}");
}

#[test]
fn a_download_nobody_wants_any_more_stops() {
    let server = LocalServer::start();
    let folder = tempfile::tempdir().unwrap();
    let tool = tool_without_reader(folder.path(), &server);
    publish(&server, b"yt-dlp", b"yt-dlp");
    let stopped = tool.install(&|| false, &mut |_| {});
    assert!(matches!(stopped, Err(SoundFetchError::Stopped)));
    assert!(server.received().is_empty());
}

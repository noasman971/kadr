//! How long opening a project of many videos takes.
//!
//! ```text
//! cargo run --release -p kadr-app-backend --features kadr-engine/ffmpeg --example open_speed -- <video> [count] [folder]
//! ```
//!
//! The video is copied `count` times (50) in `folder`, each copy a media file of
//! the project with a clip on the timeline. The project is then opened as the
//! apps do, which describes every file (decision record 0070), and its view is
//! built (decision record 0076). The copies are deleted at the end.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kadr_app_backend::open_project::OpenProject;
use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
use kadr_core::history::EditSession;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::Timestamp;
use kadr_core::timeline::TrackKind;
use kadr_engine::platform_media::create_platform_media_backend;
use kadr_media::MediaBackend;

/// Openings timed.
const OPENING_COUNT: usize = 11;

/// Views timed after a pause, and the pause: longer than what the disk said of
/// the files is believed.
const LATER_VIEW_COUNT: usize = 7;
const PAUSE: Duration = Duration::from_millis(2_300);

/// A project whose media files are `videos`, one second of each on the timeline.
fn project_of(backend: &dyn MediaBackend, videos: &[PathBuf]) -> Result<Project, Box<dyn Error>> {
    let mut session = EditSession::new(Project::new(ProjectSettings::landscape_1080p()))?;
    let track = session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))?;
    let track_id = track.first_track_id().ok_or("no track was made")?;
    for (index, video) in videos.iter().enumerate() {
        let media = session.execute(ImportMedia::new(backend.probe(video)?))?;
        let media_asset_id = media
            .first_media_asset_id()
            .ok_or("no media was imported")?;
        session.execute(AddClip::media(
            track_id,
            media_asset_id,
            Timestamp::ZERO,
            Timestamp::from_whole_seconds(1),
            Timestamp::from_whole_seconds(index as u64),
        ))?;
    }
    Ok(session.project().clone())
}

fn copies_of(video: &Path, count: usize, folder: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    std::fs::create_dir_all(folder)?;
    (0..count)
        .map(|number| {
            let copy = folder.join(format!("video {number}.mp4"));
            std::fs::copy(video, &copy)?;
            Ok(copy)
        })
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let video = PathBuf::from(arguments.next().ok_or("give a video")?);
    let count = arguments.next().map_or(Ok(50), |count| count.parse())?;
    let folder = arguments.next().map_or_else(
        || std::env::temp_dir().join("kadr-open-speed"),
        PathBuf::from,
    );
    let backend = create_platform_media_backend()?;
    let videos = copies_of(&video, count, &folder)?;
    let file_path = folder.join("fifty videos.kadr");
    if file_path.exists() {
        std::fs::remove_file(&file_path)?;
    }
    let project = project_of(backend.as_ref(), &videos)?;
    drop(OpenProject::create_with_project(
        file_path.clone(),
        project,
        false,
    )?);

    let (mut openings, mut views) = (Vec::new(), Vec::new());
    for _ in 0..OPENING_COUNT {
        let start = Instant::now();
        let open_project = OpenProject::open(file_path.clone(), &|media_path| {
            backend.describe_video_stream(media_path).ok()
        })?;
        let opened = start.elapsed();
        let view = open_project.view();
        openings.push(opened);
        views.push(start.elapsed() - opened);
        assert!(view.media.iter().all(|media| !media.is_missing));
    }
    let open_project = OpenProject::open(file_path.clone(), &|_| None)?;
    let mut later_views = Vec::new();
    for _ in 0..LATER_VIEW_COUNT {
        std::thread::sleep(PAUSE);
        let start = Instant::now();
        open_project.view();
        later_views.push(start.elapsed());
    }
    drop(open_project);
    println!(
        "{count} videos: opened in {:.1} ms ({}), view built in {:.2} ms, {:.2} ms after a pause \
         ({})",
        median(&mut openings),
        spread(&openings),
        median(&mut views),
        median(&mut later_views),
        spread(&later_views),
    );
    for file in videos.iter().chain([&file_path]) {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

/// The middle one of `durations`, in milliseconds.
fn median(durations: &mut [Duration]) -> f64 {
    durations.sort();
    durations[durations.len() / 2].as_secs_f64() * 1_000.0
}

/// The quickest and the slowest of `durations`, sorted.
fn spread(durations: &[Duration]) -> String {
    let in_milliseconds = |duration: Option<&Duration>| {
        duration.map_or(0.0, |duration| duration.as_secs_f64() * 1_000.0)
    };
    format!(
        "{:.1} to {:.1}",
        in_milliseconds(durations.first()),
        in_milliseconds(durations.last())
    )
}

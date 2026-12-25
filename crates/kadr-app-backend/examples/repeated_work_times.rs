//! Measures what the app does a second time with a file, against the first time, and
//! checks that both give the same result (decision record 0077).
//!
//! ```powershell
//! cargo run --release -p kadr-app-backend --features kadr-engine/ffmpeg --example repeated_work_times -- video.mp4
//! ```
//!
//! - **Silences**: the cuts of a clip for each setting of a grid, with a whole search
//!   each time, then from the sound levels kept by the first search. The first ones read
//!   the same sound: any difference between them is the other programs'.
//! - **Strip**: the thumbnails of a timeline, one a second then five (zoomed in), made
//!   from the last to the first, from the first to the last, then read from the cache on
//!   disk.
//! - **Waveform**: made, then read from the cache on disk by another session.
//! - **Play**: the first second of sound in the middle of the file, decoded when it is
//!   asked, then prepared while the playhead rests there and asked afterwards.
//!
//! Each comparison is repeated (`--runs`, 3 by default), its two sides one after the
//! other: other programs then slow both down. The cache is in a temporary folder.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kadr_app_backend::playback_sound::PlaybackSound;
use kadr_app_backend::waveforms::Waveforms;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_engine::media_overview::ThumbnailMaker;
use kadr_engine::overview_cache::{OVERVIEW_CACHE_LIMIT_IN_BYTES, OverviewCache};
use kadr_engine::quick_assembly::assemble_project_from_files;
use kadr_engine::silence_analysis::SoundLevelCache;
use kadr_engine::silence_removal::{
    SilenceRemovalSettings, plan_silence_removal, plan_silence_removal_keeping_levels,
};
use kadr_engine::{MediaBackend, create_platform_media_backend};

/// A strip's thumbnails, as the desktop's timeline asks for them.
const THUMBNAIL_SIZE: PictureSize = PictureSize {
    width_in_pixels: 160,
    height_in_pixels: 90,
};
const MOST_THUMBNAILS: u64 = 60;
/// The strips measured, by the time between two thumbnails.
const STRIPS: [(&str, TimeSpan); 2] = [
    ("strip of one a second", TimeSpan::from_whole_seconds(1)),
    ("strip of five a second", TimeSpan::from_milliseconds(200)),
];
const SAMPLES_IN_A_SECOND: u32 = 48_000;

type Outcome<Value> = Result<Value, Box<dyn Error>>;

fn main() -> Outcome<()> {
    let mut arguments = std::env::args().skip(1);
    let file_path = arguments.next().ok_or("which file?")?;
    let runs: usize = match arguments.next().as_deref() {
        Some("--runs") => arguments.next().ok_or("how many runs?")?.parse()?,
        _ => 3,
    };
    let backend = create_platform_media_backend()?;
    let measured = Measured::of(backend.as_ref(), Path::new(&file_path))?;
    println!("| {file_path} | before | after | times |\n|---|---|---|---|");
    for _ in 0..runs {
        measured.compare_silence_searches()?;
        for (name, interval) in STRIPS {
            measured.compare_strips(name, interval)?;
        }
        measured.compare_waveforms()?;
        measured.compare_starts_of_playback()?;
    }
    Ok(())
}

/// The file measured, alone in a project.
struct Measured<'backend> {
    backend: &'backend dyn MediaBackend,
    file_path: PathBuf,
    project: Project,
    clip_id: ClipId,
    duration: TimeSpan,
}

impl<'backend> Measured<'backend> {
    fn of(backend: &'backend dyn MediaBackend, file_path: &Path) -> Outcome<Self> {
        let project = assemble_project_from_files(
            backend,
            &[file_path.to_path_buf()],
            ProjectSettings::landscape_1080p(),
            TimeSpan::from_whole_seconds(5),
        )?;
        let (_, clip) = project.timeline().all_clips().next().ok_or("no clip")?;
        Ok(Self {
            backend,
            file_path: file_path.to_path_buf(),
            clip_id: clip.id,
            duration: clip.timeline_duration(),
            project,
        })
    }

    fn compare_silence_searches(&self) -> Outcome<()> {
        let levels = SoundLevelCache::default();
        let mut whole_searches = Duration::ZERO;
        let mut kept_levels = Duration::ZERO;
        let settings = settings_tried();
        for (index, settings) in settings.iter().copied().enumerate() {
            let (whole, whole_time) =
                timed(|| plan_silence_removal(&self.project, self.backend, self.clip_id, settings));
            let (kept, kept_time) = timed(|| {
                plan_silence_removal_keeping_levels(
                    &self.project,
                    self.backend,
                    self.clip_id,
                    settings,
                    &levels,
                    |_| true,
                )
            });
            check_same(&whole?, &kept?)?;
            if index == 0 {
                print_comparison("first silence search", whole_time, kept_time);
            } else {
                whole_searches += whole_time;
                kept_levels += kept_time;
            }
        }
        let later_searches = u32::try_from(settings.len() - 1)?;
        print_comparison(
            "each silence search after it",
            whole_searches / later_searches,
            kept_levels / later_searches,
        );
        Ok(())
    }

    fn compare_strips(&self, name: &str, interval: TimeSpan) -> Outcome<()> {
        if self.backend.probe(&self.file_path)?.picture_size.is_none() {
            return Ok(());
        }
        let fitting = self.duration.ticks() / interval.ticks();
        let times: Vec<Timestamp> = (0..fitting.min(MOST_THUMBNAILS))
            .map(|index| Timestamp::from_ticks(index * interval.ticks()))
            .collect();
        let make = |maker: &mut ThumbnailMaker, time: Timestamp| {
            maker.thumbnail_at(self.backend, &self.file_path, time, THUMBNAIL_SIZE)
        };

        let mut maker = ThumbnailMaker::new();
        let (backwards, backwards_time) = timed(|| {
            let pictures = times.iter().rev().map(|time| make(&mut maker, *time));
            pictures.collect::<Result<Vec<_>, _>>()
        });
        let mut backwards = backwards?;
        backwards.reverse();

        let folder = tempfile::tempdir()?;
        let mut maker = ThumbnailMaker::new();
        maker.keep_thumbnails_in(cache_in(folder.path())?);
        let (in_order, in_order_time) = timed(|| {
            let pictures = times.iter().map(|time| make(&mut maker, *time));
            pictures.collect::<Result<Vec<_>, _>>()
        });
        check_same(&backwards, &in_order?)?;
        print_comparison(
            &format!("{name}, first opening"),
            backwards_time,
            in_order_time,
        );
        // Dropped with its maker, the cache ends its writing.
        drop(maker);

        let mut maker = ThumbnailMaker::new();
        maker.keep_thumbnails_in(cache_in(folder.path())?);
        let (kept, kept_time) = timed(|| {
            let kept = times
                .iter()
                .map(|time| maker.kept_thumbnail(&self.file_path, *time, THUMBNAIL_SIZE));
            kept.collect::<Option<Vec<_>>>()
        });
        check_same(&backwards, &kept.ok_or("a thumbnail was not kept")?)?;
        print_comparison(
            &format!("{name}, second opening"),
            backwards_time,
            kept_time,
        );
        Ok(())
    }

    fn compare_waveforms(&self) -> Outcome<()> {
        let folder = tempfile::tempdir()?;
        let description = self.backend.probe(&self.file_path)?;
        let mut sessions = Vec::new();
        for _ in 0..2 {
            let waveforms = Waveforms::keeping_in(cache_in(folder.path())?);
            let (encoded, time) =
                timed(|| waveforms.encoded_waveform_of(self.backend, &description));
            let encoded = encoded.map_err(|error| format!("{error:?}"))?;
            sessions.push((encoded, time));
        }
        check_same(&sessions[0].0, &sessions[1].0)?;
        print_comparison("waveform, second opening", sessions[0].1, sessions[1].1);
        Ok(())
    }

    fn compare_starts_of_playback(&self) -> Outcome<()> {
        let middle_in_seconds = self.duration.ticks() / TimeSpan::from_whole_seconds(1).ticks() / 2;
        let first_sample = middle_in_seconds * u64::from(SAMPLES_IN_A_SECOND);
        let mut starts = Vec::new();
        for is_prepared in [false, true] {
            let sound = PlaybackSound::new();
            if is_prepared {
                sound.prepare_where_playhead_rests(
                    &self.project,
                    self.backend,
                    first_sample,
                    SAMPLES_IN_A_SECOND,
                );
            }
            let (bytes, time) = timed(|| {
                sound.mix_range(
                    &self.project,
                    self.backend,
                    first_sample,
                    SAMPLES_IN_A_SECOND,
                )
            });
            starts.push((bytes.map_err(|error| format!("{error:?}"))?, time));
        }
        check_same(&starts[0].0, &starts[1].0)?;
        print_comparison("Play, once its sound is prepared", starts[0].1, starts[1].1);
        Ok(())
    }
}

/// The default settings, then what someone moving the dialog's sliders tries.
fn settings_tried() -> Vec<SilenceRemovalSettings> {
    let mut tried = vec![SilenceRemovalSettings::default()];
    for threshold_in_decibels in [-60.0, -45.0, -30.0, -20.0] {
        for minimum_silence_in_seconds in [0.2, 0.5, 1.5] {
            let mut settings = SilenceRemovalSettings::default();
            settings.detection.threshold_in_decibels = threshold_in_decibels;
            settings.detection.minimum_silence_in_seconds = minimum_silence_in_seconds;
            tried.push(settings);
        }
    }
    tried
}

fn cache_in(folder: &Path) -> std::io::Result<Arc<OverviewCache>> {
    OverviewCache::start(folder.join("overviews"), OVERVIEW_CACHE_LIMIT_IN_BYTES).map(Arc::new)
}

fn timed<Value>(work: impl FnOnce() -> Value) -> (Value, Duration) {
    let start = Instant::now();
    let value = work();
    (value, start.elapsed())
}

fn check_same<Value: PartialEq>(before: &Value, after: &Value) -> Outcome<()> {
    if before == after {
        Ok(())
    } else {
        Err("the two ways give different results".into())
    }
}

fn print_comparison(what: &str, before: Duration, after: Duration) {
    let in_milliseconds = |time: Duration| time.as_secs_f64() * 1_000.0;
    println!(
        "| {what} | {:.1} ms | {:.2} ms | {:.1} |",
        in_milliseconds(before),
        in_milliseconds(after),
        before.as_secs_f64() / after.as_secs_f64()
    );
}

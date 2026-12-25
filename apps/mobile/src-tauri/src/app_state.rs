//! What the app's commands share: its folders, the preview, thumbnail and
//! proxy threads, the media backend, the project being edited, its sound, its
//! transcriptions, the blur tool's analysis, the stabilisation's, the Sound
//! sheet's, and the sounds found on the internet.
//!
//! A phone gives an app a few decoders at a time, and little memory: what a
//! project no longer needs is given back when it is left
//! ([`MobileState::replace_project`]), and what an export needs more, when it
//! starts ([`MobileState::make_room_for_an_export`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kadr_app_backend::beat_jobs::BeatAnalyses;
use kadr_app_backend::loudness_jobs::LoudnessMeasures;
use kadr_app_backend::media_workers::ThumbnailWorker;
use kadr_app_backend::open_project::OpenProject;
use kadr_app_backend::playback_sound::OpenProjectSound;
use kadr_app_backend::silence_search::SilenceSearches;
use kadr_app_backend::sound_search::{SoundSearch, SoundWork};
use kadr_app_backend::speech_jobs::Transcriptions;
use kadr_app_backend::stabilization_job::StabilizationJobs;
use kadr_app_backend::tracking_job::TrackingJobs;
use kadr_app_backend::waveforms::Waveforms;
use kadr_core::media_asset::MediaKind;
use kadr_core::project::Project;
use kadr_engine::overview_cache::OverviewCache;
use kadr_engine::{MediaBackend, RendererPreference};

use crate::app_folders::AppFolders;
use crate::editor::{Editor, MobileExportFormat};
use crate::export_follow::{ExportFollower, GalleryMoves};
use crate::preview_engine::PreviewEngine;
use crate::proxy_maker::{ProxyMaker, ProxyPause};
use crate::trial_folder::TrialFolder;

/// How many of the timeline's thumbnails wait at most: more than a screen shows,
/// and far fewer than a finger sliding a long timeline goes past, which the phone
/// would go on making once they are out of sight.
const LONGEST_LINE_OF_THUMBNAILS: usize = 64;
/// What the thumbnails and waveforms kept on the phone may take (decision record
/// 0077): several thousand thumbnails, a fifth of the computer's.
const OVERVIEW_CACHE_LIMIT_IN_BYTES: u64 = 100_000_000;

/// The app's shared state, managed by Tauri.
pub struct MobileState {
    /// Where projects, their videos and exports are.
    pub folders: AppFolders,
    /// Where the trial's videos, measurement requests and reports are.
    pub trial: TrialFolder,
    /// The thread making preview frames.
    pub engine: PreviewEngine,
    /// The thread making the proxies the preview reads.
    pub proxies: ProxyMaker,
    /// Reads videos (probing, opening projects) and writes exports; the
    /// preview thread has its own.
    pub backend: Arc<dyn MediaBackend>,
    /// The project being edited and the export slot. Another project takes its
    /// place through [`Self::replace_project`].
    pub editor: Arc<Editor>,
    /// How the last export stands, for a page that starts in the middle of it.
    pub export_follower: ExportFollower,
    /// The exports moved into the phone's gallery.
    pub gallery_moves: GalleryMoves,
    /// The exports an earlier run of the app finished without moving them into
    /// the gallery; taken by the first page that asks.
    pub waiting_exports: Mutex<Vec<PathBuf>>,
    /// Mixes the project's sound while it plays (decision 0049).
    pub sound: OpenProjectSound,
    /// The thread making the touch timeline's thumbnails (decision 0049), from
    /// the videos' proxies once made; the desktop's.
    pub thumbnails: ThumbnailWorker,
    /// The waveforms drawn on the timeline's sound lanes.
    pub waveforms: Arc<Waveforms>,
    /// The automatic subtitles' transcriptions (decision 0125): opening,
    /// creating or closing a project stops the running one.
    pub transcriptions: Transcriptions,
    /// The blur tool's analysis (decision 0140): opening, creating or closing
    /// a project stops the running one.
    pub tracking: TrackingJobs,
    /// The picture tool's stabilisation (phase 9n): opening, creating or
    /// closing a project stops the running one.
    pub stabilization: StabilizationJobs,
    /// The Sound sheet's loudness measure (decision 0142): opening, creating
    /// or closing a project stops the running one.
    pub loudness_measures: LoudnessMeasures,
    /// The Sound sheet's search for a clip's silences (decision 0143).
    pub silence_searches: SilenceSearches,
    /// The Sound sheet's search for a clip's beats (decision 0143).
    pub beat_analyses: BeatAnalyses,
    /// Music and sounds looked for on the internet, and those on their way into
    /// the project (decision 0156): opening, creating or closing a project stops
    /// them.
    pub sound_search: Arc<SoundSearch>,
}

impl MobileState {
    /// Starts the app's threads, no project open. The preview draws with the GPU
    /// or the CPU as `renderer` says; `sound_search` asks the sound sites (or, in
    /// a test, a server of this computer); `free_space_in` reads the free space, in
    /// bytes, of the storage a folder is on, `None` when it cannot be known.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start(
        folders: AppFolders,
        trial: TrialFolder,
        backend: Arc<dyn MediaBackend>,
        renderer: RendererPreference,
        sound_search: SoundSearch,
        free_space_in: impl Fn(&Path) -> Option<u64> + Send + 'static,
    ) -> std::io::Result<Self> {
        let proxies = ProxyMaker::start(folders.proxies_folder(), free_space_in)?;
        let overviews = Arc::new(OverviewCache::start(
            folders.overviews_folder(),
            OVERVIEW_CACHE_LIMIT_IN_BYTES,
        )?);
        Ok(Self {
            engine: PreviewEngine::start(renderer, proxies.ready_proxies(), proxies.preview_use())?,
            thumbnails: ThumbnailWorker::start_with_short_line(
                Arc::clone(&backend),
                proxies.ready_proxies(),
                Arc::clone(&overviews),
                LONGEST_LINE_OF_THUMBNAILS,
            )?,
            waiting_exports: Mutex::new(folders.finished_exports()),
            folders,
            trial,
            proxies,
            backend,
            editor: Arc::default(),
            export_follower: ExportFollower::default(),
            gallery_moves: GalleryMoves::default(),
            sound: OpenProjectSound::default(),
            waveforms: Arc::new(Waveforms::keeping_in(overviews)),
            transcriptions: Transcriptions::default(),
            tracking: TrackingJobs::default(),
            stabilization: StabilizationJobs::default(),
            loudness_measures: LoudnessMeasures::default(),
            silence_searches: SilenceSearches::default(),
            beat_analyses: BeatAnalyses::default(),
            sound_search: Arc::new(sound_search),
        })
    }

    /// Makes `open_project` the one being edited (`None`: none is), shown by the
    /// preview, its videos' proxies made. The project it replaces is left: its
    /// analyses, thumbnails and waveforms stop, its files close and its sounds are
    /// forgotten. The proxies of a project that is only closed are still made: it
    /// is often opened again. Waits for none of the threads, but for the last
    /// change of the project left to be saved.
    pub fn replace_project(&self, open_project: Option<OpenProject>) {
        {
            // All under the project's lock, where every request for a project
            // takes what it needs: one for the project left comes before, or is
            // refused, and never reaches the next one.
            let mut edited = self.editor.lock();
            let shown = open_project.as_ref().map(OpenProject::snapshot);
            // Drops the project left, which waits until it is saved: the next one
            // may be the same file.
            *edited = open_project;
            self.engine.show_project(shown.clone(), true);
            self.thumbnails.leave_project();
            self.waveforms.stop_all();
            self.sound.forget_every_sound();
            if let Some(project) = shown {
                self.proxies
                    .make_only_proxies_of(&videos_in_timeline_order(&project));
            }
        }
        self.stop_analyses();
    }

    /// Waits until the open project is on the disk, trying a failed save once
    /// more: for the app that is about to be stopped. The project is not held
    /// meanwhile.
    pub fn finish_saving_open_project(&self) {
        let saving = self.editor.lock().as_ref().map(OpenProject::saving);
        if let Some(saving) = saving {
            let _ = saving.finish();
        }
    }

    /// Stops the analyses of the project left, or of a page that is gone (a
    /// transcription, the blur tool's tracking, a stabilisation, the Sound
    /// sheet's), and the search for sounds with those being added. Never call it
    /// with the project locked: an analysis that lands
    /// locks it. For a project left, call it **after** the replacement: an
    /// analysis starting in between would otherwise see the old opening and run on.
    pub fn stop_analyses(&self) {
        self.transcriptions.stop_all();
        self.tracking.cancel();
        self.stabilization.cancel();
        self.loudness_measures.stop_all();
        self.silence_searches.stop_all();
        self.beat_analyses.stop_all();
        self.sound_search.stop(&SoundWork::Everything);
    }

    /// Drops the timeline's thumbnails still waiting, and the waveforms being
    /// made, for a page that is gone: the next one asks for its own.
    pub fn stop_timeline_pictures(&self) {
        self.thumbnails.forget_timeline_thumbnails();
        self.waveforms.stop_all();
    }

    /// Gives an export in `format` what nothing else needs meanwhile: the
    /// thumbnails' decoders and, when it draws the whole timeline, which takes
    /// minutes, the preview's, the sounds kept for playback, and the proxies'
    /// codecs for as long as the answer is kept. The preview, the thumbnails and
    /// playback open or decode again what they are asked for. Waits a moment: call
    /// it from a blocking task.
    pub fn make_room_for_an_export(&self, format: MobileExportFormat) -> Option<ProxyPause> {
        self.thumbnails.close_files();
        format.draws_the_timeline().then(|| {
            self.engine.close_files();
            self.sound.forget_every_sound();
            self.proxies.pause()
        })
    }
}

/// The files of the videos `project` uses, the ones shown first coming first:
/// the order their proxies are made in.
fn videos_in_timeline_order(project: &Project) -> Vec<PathBuf> {
    let mut clips: Vec<_> = project
        .timeline()
        .all_clips()
        .filter_map(|(_, clip)| Some((clip.timeline_start, clip.media_asset_id()?)))
        .collect();
    clips.sort_by_key(|(start, _)| *start);
    let shown = clips
        .into_iter()
        .filter_map(|(_, media_id)| project.media_asset(media_id));
    let mut videos: Vec<PathBuf> = Vec::new();
    // Media no clip shows any more come last: an undo can bring them back.
    for media_asset in shown.chain(project.media_assets()) {
        let description = &media_asset.description;
        if description.kind == MediaKind::Video && !videos.contains(&description.file_path) {
            videos.push(description.file_path.clone());
        }
    }
    videos
}

#[cfg(test)]
mod tests {
    use kadr_app_backend::media_workers::bounded_size;
    use kadr_core::commands::{AddTrack, TrackPosition};
    use kadr_core::media_asset::PictureSize;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
    use kadr_core::timeline::TrackKind;
    use kadr_engine::create_platform_media_backend;
    use kadr_engine::project_files::load_project_file;
    use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};

    use super::*;
    use crate::command_error::ErrorCode;
    use crate::editor::create_project_from_video;
    use crate::timed_frame::RequestArrival;

    const SIZE: PictureSize = PictureSize {
        width_in_pixels: 320,
        height_in_pixels: 240,
    };

    /// The app in `folder`, its preview drawn by the CPU: a test opens no GPU.
    fn app_in(folder: &Path) -> MobileState {
        MobileState::start(
            AppFolders::create(folder.join("app")).unwrap(),
            TrialFolder::create(folder.join("trial")).unwrap(),
            Arc::from(create_platform_media_backend().unwrap()),
            RendererPreference::CpuOnly,
            SoundSearch::on_local_server(&folder.join("sounds"), 0),
            |_| None,
        )
        .unwrap()
    }

    /// A project of a one-second video called `name`, and that video.
    fn project_named(app: &MobileState, name: &str) -> (OpenProject, PathBuf) {
        let video = app.folders.media_folder().join(name);
        let duration = TimeSpan::from_whole_seconds(1);
        write_test_video(
            app.backend.as_ref(),
            &TestVideoDescription {
                output_path: video.clone(),
                width_in_pixels: SIZE.width_in_pixels,
                height_in_pixels: SIZE.height_in_pixels,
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
        let project_path = app.folders.new_project_path_for(&video);
        let project = create_project_from_video(app.backend.as_ref(), &video, project_path);
        (project.unwrap(), video)
    }

    /// Waits for the preview's frame at `time`: its error code when it has none.
    fn frame_at(app: &MobileState, time: Timestamp) -> Result<(), ErrorCode> {
        app.engine
            .render_frame(time, SIZE, None, false, RequestArrival::now())
            .recv()
            .unwrap()
            .map(|_| ())
            .map_err(|error| error.code)
    }

    /// Waits for a thumbnail of `video`.
    fn thumbnail_of(app: &MobileState, video: &Path) {
        app.thumbnails
            .request_thumbnail(
                video.to_path_buf(),
                Timestamp::ZERO,
                bounded_size(64, 64, 64),
            )
            .recv()
            .unwrap()
            .unwrap();
    }

    #[test]
    fn leaving_a_project_closes_its_files_and_forgets_its_sounds() {
        let folder = tempfile::tempdir().unwrap();
        let app = app_in(folder.path());
        let (first, first_video) = project_named(&app, "VID_1.mp4");
        let (second, second_video) = project_named(&app, "VID_2.mp4");
        let first_project = first.snapshot();
        app.replace_project(Some(first));
        frame_at(&app, Timestamp::ZERO).unwrap();
        thumbnail_of(&app, &first_video);
        let first_sound = app.sound.current();
        first_sound
            .mix_range(&first_project, app.backend.as_ref(), 0, 48_000)
            .unwrap();

        app.replace_project(Some(second));
        assert!(!Arc::ptr_eq(&first_sound, &app.sound.current()));
        assert_eq!(Arc::strong_count(&first_sound), 1);
        // Each thread has done it before what is asked next.
        frame_at(&app, Timestamp::ZERO).unwrap();
        thumbnail_of(&app, &second_video);
        // Windows refuses to delete a file a decoder holds open.
        app.proxies.make_only_proxies_of(&[]);
        drop(app.proxies.pause());
        std::fs::remove_file(&first_video).unwrap();

        app.replace_project(None);
        assert_eq!(frame_at(&app, Timestamp::ZERO), Err(ErrorCode::NoVideoOpen));
        assert!(app.editor.lock().is_none());
    }

    /// A new empty project of `app`, open, with `count` tracks just added.
    fn open_with_tracks_just_added(app: &MobileState, name: &str, count: usize) -> PathBuf {
        let project_path = app.folders.new_project_path_for(Path::new(name));
        let empty = Project::new(ProjectSettings::landscape_1080p());
        let project = OpenProject::create_with_project(project_path.clone(), empty, false);
        app.replace_project(Some(project.unwrap()));
        for _ in 0..count {
            app.editor
                .with_open_project(|open_project| {
                    open_project.edit(|session, _| {
                        session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                    })
                })
                .unwrap();
        }
        project_path
    }

    fn tracks_saved_in(project_path: &Path) -> usize {
        let project = load_project_file(project_path).unwrap();
        project.timeline().tracks().len()
    }

    #[test]
    fn leaving_a_project_or_the_app_waits_until_the_last_change_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let app = app_in(folder.path());
        // Android stops the app in the background without another word.
        let first = open_with_tracks_just_added(&app, "VID_1.mp4", 12);
        app.finish_saving_open_project();
        assert_eq!(tracks_saved_in(&first), 12);

        // Another project opens, then none is.
        let second = open_with_tracks_just_added(&app, "VID_2.mp4", 9);
        let third = open_with_tracks_just_added(&app, "VID_3.mp4", 7);
        assert_eq!(tracks_saved_in(&second), 9);
        app.replace_project(None);
        assert_eq!(tracks_saved_in(&third), 7);
        app.finish_saving_open_project();
    }

    #[test]
    fn an_export_that_draws_the_timeline_has_the_decoders_and_the_preview_still_works() {
        let folder = tempfile::tempdir().unwrap();
        let app = app_in(folder.path());
        let (project, video) = project_named(&app, "VID_1.mp4");
        app.replace_project(Some(project));
        frame_at(&app, Timestamp::ZERO).unwrap();
        thumbnail_of(&app, &video);
        let sound = app.sound.current();
        // The sound alone leaves the preview, its sound and the proxies as they are.
        assert!(
            app.make_room_for_an_export(MobileExportFormat::Mp3)
                .is_none()
        );
        assert!(Arc::ptr_eq(&sound, &app.sound.current()));

        let pause = app.make_room_for_an_export(MobileExportFormat::Mp4);
        assert!(pause.is_some());
        assert!(!Arc::ptr_eq(&sound, &app.sound.current()));
        // Windows refuses to rename a file a decoder holds open.
        let moved = video.with_file_name("moved.mp4");
        std::fs::rename(&video, &moved).unwrap();
        std::fs::rename(&moved, &video).unwrap();
        frame_at(&app, Timestamp::from_milliseconds(500)).unwrap();
        thumbnail_of(&app, &video);
    }
}

//! The mobile blur tool's back end, end to end on the computer (phase 9j,
//! decision record 0140): a box drawn on a phone video's project is followed
//! through the clip on the analysis thread, and its blur lands as one undo
//! step, saved, only on the opening it started on. On the phone the same code
//! runs with MediaCodec (docs/android.md, "Mobile editor").

// Test helpers unwrap: a failure should stop the test at once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use kadr_app_backend::blur_overlay::SourceRegion;
use kadr_app_backend::blur_results::{
    BLUR_REGION_UNDO_LABEL, add_tracking_result, prepare_region_tracking,
};
use kadr_app_backend::command_error::ErrorCode;
use kadr_app_backend::editing::BlurShapeChoice;
use kadr_app_backend::open_project::OpenProject;
use kadr_app_backend::tracking_job::{TrackingEvent, TrackingJobs};
use kadr_core::ids::ClipId;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_engine::{MediaBackend, create_platform_media_backend};
use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};
use kadr_mobile_lib::app_folders::AppFolders;
use kadr_mobile_lib::editor::{Editor, create_project_from_video};

/// Longer than any analysis of the test's two seconds of video takes.
const ANALYSIS_TIME_LIMIT: Duration = Duration::from_secs(120);

fn backend() -> Arc<dyn MediaBackend> {
    Arc::from(create_platform_media_backend().unwrap())
}

/// Two seconds of 30 fps video in the media folder, named `name`.
fn phone_video(folders: &AppFolders, backend: &dyn MediaBackend, name: &str) -> std::path::PathBuf {
    let output_path = folders.media_folder().join(name);
    write_test_video(
        backend,
        &TestVideoDescription {
            output_path: output_path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 240,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: TimeSpan::from_whole_seconds(2),
            audio_sample_rate_in_hertz: 48_000,
            sound: BeepPattern::every_second(
                1_000.0,
                0.5,
                TimeSpan::from_whole_seconds(2),
                TimeSpan::from_milliseconds(100),
            ),
        },
    )
    .unwrap();
    output_path
}

fn only_clip(open_project: &OpenProject) -> ClipId {
    let (_, clip) = open_project
        .project()
        .timeline()
        .all_clips()
        .next()
        .unwrap();
    clip.id
}

fn box_on_the_picture() -> SourceRegion {
    SourceRegion {
        left: 100.0,
        top: 60.0,
        width: 80.0,
        height: 90.0,
    }
}

/// Starts following the box on the editor's open project, as the
/// `start_region_tracking` command does; answers the channel its events
/// arrive on.
fn start_tracking(
    editor: &Arc<Editor>,
    tracking: &TrackingJobs,
    backend: &Arc<dyn MediaBackend>,
) -> mpsc::Receiver<TrackingEvent> {
    let prepared = editor
        .with_open_project(|open_project| {
            let (project, identity) = open_project.snapshot_of_shown_opening(None)?;
            prepare_region_tracking(
                &project,
                identity,
                only_clip(open_project),
                Timestamp::from_milliseconds(1_000),
                box_on_the_picture(),
                BlurShapeChoice::Ellipse,
                None,
            )
        })
        .unwrap();
    let (sender, receiver) = mpsc::channel();
    let finishing_editor = Arc::clone(editor);
    tracking
        .start(
            Arc::clone(backend),
            prepared.request.clone(),
            move |event| {
                let _ = sender.send(event);
            },
            move |report| {
                let mut open_project = finishing_editor.lock();
                add_tracking_result(open_project.as_mut(), &prepared, &report)
                    .unwrap_or_else(TrackingEvent::failed)
            },
        )
        .unwrap();
    receiver
}

/// The event that ends the analysis (progress events skipped).
fn last_event(receiver: &mpsc::Receiver<TrackingEvent>) -> TrackingEvent {
    loop {
        match receiver.recv_timeout(ANALYSIS_TIME_LIMIT).unwrap() {
            TrackingEvent::Progress { .. } => {}
            event => return event,
        }
    }
}

#[test]
fn a_box_followed_on_the_phone_becomes_one_saved_undo_step() {
    let directory = tempfile::tempdir().unwrap();
    let folders = AppFolders::create(directory.path().join("app")).unwrap();
    let backend = backend();
    let video = phone_video(&folders, backend.as_ref(), "VID_0001.mp4");
    let project_path = folders.new_project_path_for(&video);
    let editor = Arc::new(Editor::default());
    editor.replace(Some(
        create_project_from_video(backend.as_ref(), &video, project_path.clone()).unwrap(),
    ));
    let tracking = TrackingJobs::default();

    let receiver = start_tracking(&editor, &tracking, &backend);
    let TrackingEvent::Finished {
        view,
        clip_id,
        is_correction,
        ..
    } = last_event(&receiver)
    else {
        panic!("expected the blur to be added");
    };
    assert!(!is_correction);
    assert_eq!(view.undo_label.as_deref(), Some(BLUR_REGION_UNDO_LABEL));
    let clip = view
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == clip_id)
        .unwrap();
    assert_eq!(clip.tracked_blurs.len(), 1, "one blur on the clip");
    assert!(!tracking.is_running());

    // Saved at once: the reopened file has the blur.
    editor.replace(None);
    let reopened = OpenProject::open(project_path, &|path| {
        backend.describe_video_stream(path).ok()
    })
    .unwrap();
    let (_, reopened_clip) = reopened.project().timeline().all_clips().next().unwrap();
    assert_eq!(reopened_clip.effects.len(), 1);
}

#[test]
fn a_project_opened_meanwhile_gets_no_blur() {
    let directory = tempfile::tempdir().unwrap();
    let folders = AppFolders::create(directory.path().join("app")).unwrap();
    let backend = backend();
    let first_video = phone_video(&folders, backend.as_ref(), "VID_0001.mp4");
    let second_video = phone_video(&folders, backend.as_ref(), "VID_0002.mp4");
    let editor = Arc::new(Editor::default());
    editor.replace(Some(
        create_project_from_video(
            backend.as_ref(),
            &first_video,
            folders.new_project_path_for(&first_video),
        )
        .unwrap(),
    ));
    // Made before the analysis starts, so that it replaces the first project
    // (a swap under the lock) long before the analysis can end.
    let second_project = create_project_from_video(
        backend.as_ref(),
        &second_video,
        folders.new_project_path_for(&second_video),
    )
    .unwrap();
    let tracking = TrackingJobs::default();
    let receiver = start_tracking(&editor, &tracking, &backend);

    // Another project opened while the box is followed, then the analysis
    // stopped, as `show_project` does; its clip of the same id is another clip.
    editor.replace(Some(second_project));
    tracking.cancel();
    match last_event(&receiver) {
        TrackingEvent::Cancelled => {}
        TrackingEvent::Failed { code, .. } => assert_eq!(code, ErrorCode::TrackingProjectClosed),
        other => panic!("expected no blur, got {other:?}"),
    }
    let has_a_blur = editor
        .with_open_project(|open_project| {
            Ok(open_project
                .project()
                .timeline()
                .all_clips()
                .any(|(_, clip)| !clip.effects.is_empty()))
        })
        .unwrap();
    assert!(!has_a_blur, "the project opened meanwhile stays as it was");
}

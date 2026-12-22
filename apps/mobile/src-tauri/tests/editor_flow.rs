//! The mobile editor's first slice, end to end on the computer (decision
//! record 0047): a project started from a video of the app's media folder, cut
//! with the requests the touch front end sends (split, delete with the gap
//! closed, ripple trim), reopened from its file, and exported to an MP4 whose
//! frames are checked one by one. On the phone the same code runs with
//! MediaCodec (docs/android.md, "Mobile editor").

// Test helpers unwrap: a failure should stop the test at once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use kadr_app_backend::editing::{EditRequest, TrimEdge, apply_edit_request};
use kadr_app_backend::export_job::{ExportEvent, ExportJobs};
use kadr_app_backend::open_project::OpenProject;
use kadr_app_backend::project_view::TrackKindView;
use kadr_core::ids::ClipId;
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_engine::{MediaBackend, create_platform_media_backend};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, read_frame_index_barcode, write_test_video,
};
use kadr_mobile_lib::app_folders::AppFolders;
use kadr_mobile_lib::editor::{
    MobileExportFormat, create_project_from_files, create_project_from_video, export_settings,
    read_files,
};

const FRAMES_PER_SECOND: u32 = 30;
const SECOND: u64 = TICKS_PER_SECOND;

fn backend() -> Arc<dyn MediaBackend> {
    Arc::from(create_platform_media_backend().unwrap())
}

/// Four seconds of 30 fps video whose frames show their number, in the media
/// folder.
fn barcode_video(folders: &AppFolders, backend: &dyn MediaBackend) -> std::path::PathBuf {
    let output_path = folders.media_folder().join("VID_0001.mp4");
    write_test_video(
        backend,
        &TestVideoDescription {
            output_path: output_path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 240,
            frame_rate: FrameRate::new(FRAMES_PER_SECOND, 1).unwrap(),
            duration: TimeSpan::from_whole_seconds(4),
            audio_sample_rate_in_hertz: 48_000,
            sound: BeepPattern::every_second(
                1_000.0,
                0.5,
                TimeSpan::from_whole_seconds(4),
                TimeSpan::from_milliseconds(100),
            ),
        },
    )
    .unwrap();
    output_path
}

fn edit(open_project: &mut OpenProject, request: EditRequest) -> Vec<ClipId> {
    open_project
        .edit(|session, adopts_format| apply_edit_request(session, adopts_format, &request))
        .unwrap()
        .created_clip_ids
}

/// The main track's clips, as (start, duration) in ticks.
fn clips(open_project: &OpenProject) -> Vec<(u64, u64)> {
    let view = open_project.view();
    let track = view
        .tracks
        .iter()
        .rev()
        .find(|track| track.kind == TrackKindView::Video)
        .unwrap();
    track
        .clips
        .iter()
        .map(|clip| (clip.start_ticks, clip.duration_ticks))
        .collect()
}

#[test]
fn a_video_is_cut_saved_reopened_and_exported() {
    let directory = tempfile::tempdir().unwrap();
    let folders = AppFolders::create(directory.path().join("app")).unwrap();
    let backend = backend();
    let video = barcode_video(&folders, backend.as_ref());
    let project_path = folders.new_project_path_for(&video);

    let mut open_project =
        create_project_from_video(backend.as_ref(), &video, project_path.clone()).unwrap();
    let view = open_project.view();
    assert_eq!(view.name, "VID_0001");
    assert_eq!(view.undo_label, None, "a new project has no history");
    assert_eq!(
        (view.settings.canvas_width, view.settings.canvas_height),
        (320, 240),
        "the project takes its video's format"
    );
    assert_eq!(clips(&open_project), [(0, 4 * SECOND)]);

    // Split at 1 s, delete the first second, the rest closing up.
    let first_clip = open_project.view().tracks.last().unwrap().clips[0].id;
    let created = edit(
        &mut open_project,
        EditRequest::SplitClips {
            clip_ids: Vec::new(),
            time_ticks: SECOND,
        },
    );
    assert_eq!(created.len(), 1);
    edit(
        &mut open_project,
        EditRequest::RemoveClips {
            clip_ids: vec![first_clip],
            close_gaps: true,
        },
    );
    assert_eq!(clips(&open_project), [(0, 3 * SECOND)]);
    // Keep two of the three seconds left: the file's 1 s to 3 s.
    let clip = created[0];
    edit(
        &mut open_project,
        EditRequest::RippleTrimClip {
            clip_id: clip,
            edge: TrimEdge::End,
            duration_ticks: 2 * SECOND,
        },
    );
    assert_eq!(clips(&open_project), [(0, 2 * SECOND)]);
    assert_eq!(
        open_project.view().undo_label.as_deref(),
        Some("rippleTrimClip")
    );
    drop(open_project);

    // Every change was saved: the file opens as it was left.
    let reopened = OpenProject::open(project_path, &|media_path| {
        backend.describe_video_stream(media_path).ok()
    })
    .unwrap();
    assert_eq!(clips(&reopened), [(0, 2 * SECOND)]);

    let export_path = folders.new_export_path_for("VID_0001", MobileExportFormat::Mp4);
    let exports = ExportJobs::default();
    let (events, received_events) = mpsc::channel();
    exports
        .start(
            &reopened.snapshot(),
            Arc::clone(&backend),
            &export_settings(MobileExportFormat::Mp4, export_path.clone()),
            move |event| {
                let _ = events.send(event);
            },
        )
        .unwrap();
    let finished = loop {
        match received_events
            .recv_timeout(Duration::from_secs(120))
            .unwrap()
        {
            ExportEvent::Progress { .. } => {}
            other => break other,
        }
    };
    let ExportEvent::Finished {
        frame_count,
        duration_seconds,
        ..
    } = finished
    else {
        panic!("the export did not finish: {finished:?}");
    };
    assert_eq!(frame_count, 60);
    assert!(
        (duration_seconds - 2.0).abs() < 0.05,
        "{duration_seconds} s"
    );

    // The export shows the file's frames 30 to 89, in order.
    let mut exported = backend.open_video_source(&export_path).unwrap();
    for timeline_frame in [0_u64, 1, 29, 30, 59] {
        let time = Timestamp::from_ticks(timeline_frame * SECOND / u64::from(FRAMES_PER_SECOND));
        let frame = exported.frame_at(time).unwrap();
        assert_eq!(
            u64::from(read_frame_index_barcode(&frame)),
            30 + timeline_frame,
            "timeline frame {timeline_frame}"
        );
    }
}

#[test]
fn several_files_start_one_project_in_the_order_chosen() {
    let directory = tempfile::tempdir().unwrap();
    let folders = AppFolders::create(directory.path().join("app")).unwrap();
    let backend = backend();
    let video = barcode_video(&folders, backend.as_ref());
    let photo = folders.media_folder().join("IMG_0002.png");
    image::RgbaImage::from_pixel(60, 80, image::Rgba([200, 40, 40, 255]))
        .save(&photo)
        .unwrap();
    let damaged = folders.media_folder().join("VID_0003.mp4");
    std::fs::write(&damaged, b"not a video").unwrap();

    // The upright photo first: the video still sets the format.
    let chosen = [photo.clone(), damaged.clone(), video.clone()];
    let files = read_files(backend.as_ref(), &chosen).unwrap();
    let (open_project, left_out) =
        create_project_from_files(files, folders.new_project_path_for(&photo)).unwrap();
    assert_eq!(left_out, ["VID_0003.mp4"]);
    let view = open_project.view();
    assert_eq!(view.name, "IMG_0002");
    assert_eq!(view.undo_label, None, "a new project has no history");
    assert_eq!(
        (view.settings.canvas_width, view.settings.canvas_height),
        (320, 240)
    );
    let clips = clips(&open_project);
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[1], (clips[0].1, 4 * SECOND), "one after the other");

    // Photos alone: upright like the first one.
    let files = read_files(backend.as_ref(), std::slice::from_ref(&photo)).unwrap();
    let (photo_project, _) =
        create_project_from_files(files, folders.new_project_path_for(&photo)).unwrap();
    let settings = photo_project.view().settings;
    assert_eq!(
        (settings.canvas_width, settings.canvas_height),
        (1080, 1920)
    );

    // Nothing that can be read: the first file is named.
    let refused = read_files(backend.as_ref(), &[damaged]).unwrap_err();
    assert_eq!(refused.file_name.as_deref(), Some("VID_0003.mp4"));
}

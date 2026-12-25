//! Tracking a region through a real (encoded) video file: forwards and
//! backwards from the selection, through an obstacle, with progress,
//! cancellation and the debug video; then the export that blurs it.
//!
//! The videos are synthetic scenes from `kadr-vision`, encoded to H.264, so the
//! true position of the object is known in every frame.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};
use kadr_core::commands::{AddEffect, ClipEdge, CreatedObjectsExt, SetClipTransition, SplitClip};
use kadr_core::effect::{
    EffectKind, PixelRegion, RegionSampleOrigin, TrackedBlur, TrackingConfidence,
};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::transition::{Transition, TransitionStyle};
use kadr_engine::quick_assembly::assemble_project_from_files;
use kadr_engine::region_tracking::{DebugVideoRequest, export_tracking_debug_video};
use kadr_engine::{
    ExportCancellation, ExportRequest, RegionTrackingError, RegionTrackingReport,
    RegionTrackingRequest, RendererPreference, TrackingCancellation, TrackingProgress,
    export_project, track_region,
};
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, MediaBackend, VideoCodec, VideoEncoderPreference,
    VideoFrame, VideoQuality,
};
use kadr_vision::Region;
use kadr_vision::synthetic_scenes::{SceneFrame, SceneObject};

mod support;
use support::{keep_export_for_inspection, test_media_backend};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const FRAME_RATE: FrameRate = FrameRate::FPS_25;
const FRAME_COUNT: u64 = 75;

/// Where the object truly is in frame `index`.
fn true_region(index: u64) -> Region {
    let time = index as f32;
    Region::from_top_left(60.0 + 2.4 * time, 80.0 + 0.6 * time, 44.0, 52.0)
}

/// Writes the scene as a 3-second H.264 video. `hidden_frames` are covered by
/// an obstacle.
fn write_scene_video(directory: &Path, name: &str, hidden_frames: std::ops::Range<u64>) -> PathBuf {
    let path = directory.join(name);
    let backend = test_media_backend();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.clone(),
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
            frame_rate: FRAME_RATE,
            audio_sample_rate_in_hertz: 48_000,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Balanced,
        })
        .unwrap();
    let obstacle = true_region(hidden_frames.start.midpoint(hidden_frames.end)).scaled_by(1.8);
    for index in 0..FRAME_COUNT {
        let is_hidden = hidden_frames.contains(&index);
        let grey = SceneFrame {
            width: WIDTH as usize,
            height: HEIGHT as usize,
            background_seed: 7,
            background_offset_in_pixels: 0.0,
            object: Some(SceneObject {
                region: true_region(index),
                texture_seed: 8,
            }),
            obstacle: is_hidden.then_some(obstacle),
        }
        .render();
        let picture = RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
            let value = grey.value(x as usize, y as usize).round().clamp(0.0, 255.0) as u8;
            Rgba([value, value, value, 255])
        });
        sink.write_video_frame(&VideoFrame::Rgba(picture)).unwrap();
    }
    sink.finish().unwrap();
    path
}

fn project_with(video: &Path) -> Project {
    let settings = ProjectSettings {
        canvas_size: PictureSize {
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
        },
        frame_rate: FRAME_RATE,
        ..ProjectSettings::landscape_1080p()
    };
    assemble_project_from_files(
        &test_media_backend(),
        &[video.to_path_buf()],
        settings,
        TimeSpan::from_whole_seconds(5),
    )
    .unwrap()
}

fn pixels_of(region: Region) -> PixelRegion {
    PixelRegion {
        left_in_pixels: region.left(),
        top_in_pixels: region.top(),
        width_in_pixels: region.width,
        height_in_pixels: region.height,
    }
}

fn center_error(tracked: &PixelRegion, truth: Region) -> f32 {
    let center_x = tracked.left_in_pixels + tracked.width_in_pixels / 2.0;
    let center_y = tracked.top_in_pixels + tracked.height_in_pixels / 2.0;
    (center_x - truth.center_x).hypot(center_y - truth.center_y)
}

/// Tracks from frame `selected_frame`, with the true region as the selection.
fn track_from(
    video: &Path,
    selected_frame: u64,
) -> (
    RegionTrackingRequest,
    RegionTrackingReport,
    Vec<TrackingProgress>,
) {
    let project = project_with(video);
    let clip_id = project.timeline().clip_ids()[0];
    let request = RegionTrackingRequest::for_clip(
        &project,
        clip_id,
        FRAME_RATE.timestamp_of_frame(selected_frame),
        pixels_of(true_region(selected_frame)),
    )
    .unwrap();
    let mut progress = Vec::new();
    let report = track_region(
        &test_media_backend(),
        &request,
        &mut |step| progress.push(step),
        &TrackingCancellation::new(),
    )
    .unwrap();
    (request, report, progress)
}

#[test]
fn a_region_is_followed_forwards_and_backwards_from_the_selection() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "moving.mp4", 0..0);
    let (_, report, progress) = track_from(&video, 37);

    assert_eq!(report.frames.len() as u64, FRAME_COUNT);
    let largest_error = report
        .frames
        .iter()
        .enumerate()
        .map(|(index, frame)| center_error(&frame.region, true_region(index as u64)))
        .fold(0.0, f32::max);
    eprintln!(
        "largest centre error {largest_error:.2} px, {} samples",
        report.region_samples.len()
    );
    assert!(largest_error < 3.0, "largest centre error {largest_error}");
    assert_eq!(report.confidence_counts(), (FRAME_COUNT as usize, 0, 0));
    assert!(report.unsure_ranges.is_empty());

    // The selection is stored exactly, marked as the user's.
    let selection = &report.frames[37];
    assert_eq!(selection.origin, RegionSampleOrigin::UserSelection);
    assert_eq!(selection.region, pixels_of(true_region(37)));
    assert!(
        report
            .region_samples
            .iter()
            .any(|sample| sample.origin == RegionSampleOrigin::UserSelection)
    );

    // Fewer samples than frames, and the blur still finds every frame's region.
    assert!(report.region_samples.len() < report.frames.len() / 2);
    let blur = report.tracked_blur_like(&TrackedBlur::with_default_style());
    for frame in &report.frames {
        let (region, _) = blur.region_at(frame.source_time).unwrap();
        assert!(
            center_error(
                &region,
                Region::from_top_left(
                    frame.region.left_in_pixels,
                    frame.region.top_in_pixels,
                    frame.region.width_in_pixels,
                    frame.region.height_in_pixels,
                )
            ) < 1.5
        );
    }

    // Progress went from 1 to every frame.
    assert_eq!(progress.first().unwrap().analysed_frame_count, 1);
    assert_eq!(progress.last().unwrap().analysed_frame_count, FRAME_COUNT);
    assert_eq!(progress.last().unwrap().fraction(), 1.0);
}

#[test]
fn the_region_is_followed_where_a_transition_shows_the_clip_past_its_cut() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "dissolve.mp4", 0..0);
    let mut session = EditSession::new(project_with(&video)).unwrap();
    let first_part = session.project().timeline().clip_ids()[0];
    // Cut at frame 40, and dissolve into the second part for 10 frames: the
    // first part goes on showing frames 40 to 49 underneath.
    let second_part = session
        .execute(SplitClip::new(
            first_part,
            FRAME_RATE.timestamp_of_frame(40),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    session
        .execute(SetClipTransition::new(
            second_part,
            ClipEdge::Start,
            Some(Transition {
                style: TransitionStyle::Fade,
                duration: FRAME_RATE
                    .timestamp_of_frame(10)
                    .span_since(Timestamp::ZERO)
                    .unwrap(),
            }),
        ))
        .unwrap();
    let request = RegionTrackingRequest::for_clip(
        session.project(),
        first_part,
        FRAME_RATE.timestamp_of_frame(20),
        pixels_of(true_region(20)),
    )
    .unwrap();
    let report = track_region(
        &test_media_backend(),
        &request,
        &mut |_| {},
        &TrackingCancellation::new(),
    )
    .unwrap();

    let blur = report.tracked_blur_like(&TrackedBlur::with_default_style());
    for frame_index in 40..50 {
        let (region, _) = blur
            .region_at(FRAME_RATE.timestamp_of_frame(frame_index))
            .unwrap();
        let error = center_error(&region, true_region(frame_index));
        assert!(error < 3.0, "frame {frame_index}: {error} px away");
    }
}

#[test]
fn a_hidden_stretch_is_reported_as_unsure() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "hidden.mp4", 30..42);
    let (_, report, _) = track_from(&video, 5);
    let states: String = report
        .frames
        .iter()
        .map(|frame| match frame.confidence {
            TrackingConfidence::Confident => 'C',
            TrackingConfidence::Uncertain => 'u',
            TrackingConfidence::Lost => '.',
        })
        .collect();
    eprintln!("{states}");
    let [range] = report.unsure_ranges[..] else {
        panic!(
            "expected one unsure range: {:?}\n{states}",
            report.unsure_ranges
        );
    };
    assert!(
        range.first_source_time <= FRAME_RATE.timestamp_of_frame(31),
        "{states}"
    );
    assert!(
        range.last_source_time >= FRAME_RATE.timestamp_of_frame(40),
        "{states}"
    );
    assert!(
        range.last_source_time <= FRAME_RATE.timestamp_of_frame(46),
        "{states}"
    );
    assert_eq!(range.confidence, TrackingConfidence::Lost);
    let last = report.frames.last().unwrap();
    assert_eq!(last.confidence, TrackingConfidence::Confident, "{states}");
    assert!(center_error(&last.region, true_region(FRAME_COUNT - 1)) < 3.0);
}

#[test]
fn a_correction_retracks_from_the_redrawn_region_up_to_the_selection() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "corrected.mp4", 30..42);
    let mut project = project_with(&video);
    let clip_id = project.timeline().clip_ids()[0];
    let (_, report, _) = track_from(&video, 5);
    let blur = report.tracked_blur_like(&TrackedBlur::with_default_style());
    let mut session = EditSession::new(project.clone()).unwrap();
    let effect_id = session
        .execute(AddEffect::new(
            clip_id,
            EffectKind::TrackedBlur(blur.clone()),
        ))
        .unwrap()
        .first_effect_id()
        .unwrap();
    project = session.project().clone();

    // Redrawn on the first frame after the obstacle: analysed from the
    // selection (frame 5) to the end of the clip.
    let corrected_frame = 42;
    let request = RegionTrackingRequest::for_correction(
        &project,
        clip_id,
        effect_id,
        FRAME_RATE.timestamp_of_frame(corrected_frame),
        pixels_of(true_region(corrected_frame)),
    )
    .unwrap();
    assert_eq!(request.source_start, FRAME_RATE.timestamp_of_frame(5));
    assert_eq!(
        request.selection_origin,
        RegionSampleOrigin::ManualCorrection
    );
    let correction = track_region(
        &test_media_backend(),
        &request,
        &mut |_| {},
        &TrackingCancellation::new(),
    )
    .unwrap();
    assert_eq!(correction.frames.len() as u64, FRAME_COUNT - 5);
    let corrected = kadr_engine::corrected_tracked_blur(&blur, &request, &correction);

    // The selection and the correction are both kept as anchors.
    let anchors: Vec<_> = corrected
        .region_samples
        .iter()
        .filter(|sample| sample.origin != RegionSampleOrigin::Tracker)
        .map(|sample| (FRAME_RATE.frame_index_at(sample.source_time), sample.origin))
        .collect();
    assert_eq!(
        anchors,
        vec![
            (5, RegionSampleOrigin::UserSelection),
            (corrected_frame, RegionSampleOrigin::ManualCorrection)
        ]
    );
    // Once the object is visible again, the blur is on it and sure.
    for frame_index in corrected_frame..FRAME_COUNT {
        let (region, confidence) = corrected
            .region_at(FRAME_RATE.timestamp_of_frame(frame_index))
            .unwrap();
        assert!(
            center_error(&region, true_region(frame_index)) < 3.0,
            "frame {frame_index}"
        );
        assert_eq!(
            confidence,
            TrackingConfidence::Confident,
            "frame {frame_index}"
        );
    }
    // Before the obstacle, the old sure track is unchanged.
    for frame_index in 0..28 {
        let time = FRAME_RATE.timestamp_of_frame(frame_index);
        assert_eq!(
            corrected.region_at(time),
            blur.region_at(time),
            "frame {frame_index}"
        );
    }
    // What stays unsure is within the hidden frames.
    for range in corrected.unsure_ranges() {
        assert!(range.last_source_time < FRAME_RATE.timestamp_of_frame(corrected_frame));
    }
}

#[test]
fn requests_say_what_is_wrong() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "short.mp4", 0..0);
    let project = project_with(&video);
    let clip_id = project.timeline().clip_ids()[0];
    let selection = pixels_of(true_region(0));
    let unknown = RegionTrackingRequest::for_clip(
        &project,
        ClipId::from_raw(999),
        Timestamp::ZERO,
        selection,
    );
    assert!(matches!(
        unknown,
        Err(RegionTrackingError::Edit(EditError::ClipNotFound { .. }))
    ));
    let too_late = RegionTrackingRequest::for_clip(
        &project,
        clip_id,
        Timestamp::from_whole_seconds(10),
        selection,
    );
    assert!(matches!(
        too_late,
        Err(RegionTrackingError::TimeOutsideClip { .. })
    ));
    let message = too_late.unwrap_err().to_string();
    assert!(message.contains("not on screen"), "{message}");
}

#[test]
fn cancelling_stops_the_analysis() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "cancelled.mp4", 0..0);
    let project = project_with(&video);
    let request = RegionTrackingRequest::for_clip(
        &project,
        project.timeline().clip_ids()[0],
        Timestamp::ZERO,
        pixels_of(true_region(0)),
    )
    .unwrap();
    let cancellation = TrackingCancellation::new();
    cancellation.cancel();
    let result = track_region(&test_media_backend(), &request, &mut |_| {}, &cancellation);
    assert!(matches!(result, Err(RegionTrackingError::Cancelled)));
}

#[test]
fn cancelling_while_both_passes_run_stops_them() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "cancelled_midway.mp4", 0..0);
    let project = project_with(&video);
    let selected_frame = FRAME_COUNT / 2;
    let request = RegionTrackingRequest::for_clip(
        &project,
        project.timeline().clip_ids()[0],
        FRAME_RATE.timestamp_of_frame(selected_frame),
        pixels_of(true_region(selected_frame)),
    )
    .unwrap();
    let cancellation = TrackingCancellation::new();
    // The first report comes once the selected frame is read, while the
    // decoding threads of both passes are already running.
    let result = track_region(
        &test_media_backend(),
        &request,
        &mut |_| cancellation.cancel(),
        &cancellation,
    );
    assert!(matches!(result, Err(RegionTrackingError::Cancelled)));
}

#[test]
fn a_selection_on_the_first_or_last_frame_is_followed_one_way() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "one_way.mp4", 0..0);
    for selected_frame in [0, FRAME_COUNT - 1] {
        let (_, report, progress) = track_from(&video, selected_frame);
        assert_eq!(report.frames.len() as u64, FRAME_COUNT);
        let largest_error = report
            .frames
            .iter()
            .enumerate()
            .map(|(index, frame)| center_error(&frame.region, true_region(index as u64)))
            .fold(0.0, f32::max);
        assert!(
            largest_error < 3.0,
            "selected frame {selected_frame}: largest centre error {largest_error}"
        );
        assert_eq!(progress.first().unwrap().analysed_frame_count, 1);
        assert_eq!(progress.last().unwrap().analysed_frame_count, FRAME_COUNT);
    }
}

#[test]
fn a_video_that_cannot_be_read_is_reported_not_cancelled() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "removed.mp4", 0..0);
    let project = project_with(&video);
    let selected_frame = FRAME_COUNT / 2;
    let request = RegionTrackingRequest::for_clip(
        &project,
        project.timeline().clip_ids()[0],
        FRAME_RATE.timestamp_of_frame(selected_frame),
        pixels_of(true_region(selected_frame)),
    )
    .unwrap();
    std::fs::remove_file(&video).unwrap();
    // Both passes fail to open it: the error says why, and nothing waits.
    let error = track_region(
        &test_media_backend(),
        &request,
        &mut |_| {},
        &TrackingCancellation::new(),
    )
    .err();
    assert!(
        matches!(error, Some(RegionTrackingError::Media(_))),
        "{error:?}"
    );
}

/// The average colour of a rectangle of a frame.
fn average_color(frame: &RgbaImage, left: u32, top: u32, width: u32, height: u32) -> [f32; 3] {
    let mut sums = [0.0; 3];
    for y in top..top + height {
        for x in left..left + width {
            for (sum, value) in sums.iter_mut().zip(frame.get_pixel(x, y).0) {
                *sum += f32::from(value);
            }
        }
    }
    sums.map(|sum| sum / (width * height) as f32)
}

#[test]
fn the_debug_video_shows_the_box_and_its_state() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "debugged.mp4", 0..0);
    let (request, report, _) = track_from(&video, 37);
    let debug_path = directory.path().join("debugged.debug.mp4");
    let backend = test_media_backend();
    export_tracking_debug_video(
        &backend,
        &request,
        &report,
        &DebugVideoRequest {
            output_path: debug_path.clone(),
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        },
        &mut |_| {},
        &TrackingCancellation::new(),
    )
    .unwrap();
    keep_export_for_inspection(&debug_path, "tracking_debug.mp4");
    let description = backend.probe(&debug_path).unwrap();
    let frames_in_file =
        description.duration.unwrap().as_seconds() * FRAME_RATE.as_frames_per_second();
    assert!(
        (frames_in_file - FRAME_COUNT as f64).abs() <= 1.0,
        "{frames_in_file} frames"
    );
    // The label sits just above the box: blue on the selected frame, green elsewhere.
    let mut source = backend.open_video_source(&debug_path).unwrap();
    let mut label_color_at = |index: u64| {
        let frame = source
            .frame_at(FRAME_RATE.timestamp_of_frame(index))
            .unwrap()
            .to_rgba()
            .into_owned();
        let region = &report.frames[index as usize].region;
        average_color(
            &frame,
            region.left_in_pixels as u32 + 2,
            region.top_in_pixels as u32 - 9,
            24,
            6,
        )
    };
    let [red, green, blue] = label_color_at(37);
    assert!(
        blue > red + 40.0 && blue > green,
        "selection label {red} {green} {blue}"
    );
    let [red, green, blue] = label_color_at(60);
    assert!(
        green > red + 40.0 && green > blue + 40.0,
        "confident label {red} {green} {blue}"
    );
}

/// How much neighbouring pixels differ, on average, in a rectangle of a grey
/// picture: high on the scene's textures, low once blurred.
fn detail_in(frame: &RgbaImage, left: u32, top: u32, width: u32, height: u32) -> f32 {
    let mut sum = 0.0;
    for y in top..top + height {
        for x in left..left + width {
            let value = f32::from(frame.get_pixel(x, y).0[0]);
            let right = f32::from(frame.get_pixel(x + 1, y).0[0]);
            let below = f32::from(frame.get_pixel(x, y + 1).0[0]);
            sum += (value - right).abs() + (value - below).abs();
        }
    }
    sum / (2 * width * height) as f32
}

#[test]
fn the_tracked_region_is_blurred_in_the_export() {
    let directory = tempfile::tempdir().unwrap();
    let video = write_scene_video(directory.path(), "blurred.mp4", 0..0);
    let (_, report, _) = track_from(&video, 37);
    let mut session = EditSession::new(project_with(&video)).unwrap();
    let clip_id = session.project().timeline().clip_ids()[0];
    session
        .execute(AddEffect::new(
            clip_id,
            EffectKind::TrackedBlur(report.tracked_blur_like(&TrackedBlur::with_default_style())),
        ))
        .unwrap();
    let output_path = directory.path().join("export.mp4");
    let backend = test_media_backend();
    let export_report = export_project(
        session.project(),
        &backend,
        &ExportRequest {
            output_path: output_path.clone(),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::GpuIfAvailable,
            copies_unchanged_parts: false,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap();
    assert!(
        export_report.warnings.is_empty(),
        "{:?}",
        export_report.warnings
    );
    keep_export_for_inspection(&output_path, "tracked_blur.mp4");

    // On the object, the texture is gone; far from it, the background keeps its own.
    let mut source = backend.open_video_source(&video).unwrap();
    let mut exported = backend.open_video_source(&output_path).unwrap();
    for frame_index in [5, 37, 70] {
        let time = FRAME_RATE.timestamp_of_frame(frame_index);
        let source_frame = source.frame_at(time).unwrap().to_rgba().into_owned();
        let exported_frame = exported.frame_at(time).unwrap().to_rgba().into_owned();
        let object = true_region(frame_index);
        let middle_of_object = |frame: &RgbaImage| {
            detail_in(
                frame,
                (object.center_x - 11.0) as u32,
                (object.center_y - 13.0) as u32,
                22,
                26,
            )
        };
        let far_corner = |frame: &RgbaImage| detail_in(frame, 4, 192, 56, 40);
        let (object_before, object_after) = (
            middle_of_object(&source_frame),
            middle_of_object(&exported_frame),
        );
        assert!(
            object_after < object_before * 0.3,
            "frame {frame_index}: detail on the object {object_before} before, {object_after} after"
        );
        let (corner_before, corner_after) =
            (far_corner(&source_frame), far_corner(&exported_frame));
        assert!(
            corner_after > corner_before * 0.7,
            "frame {frame_index}: detail far from the object {corner_before} before, {corner_after} after"
        );
    }
}

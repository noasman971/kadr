//! Stabilisation on a real encoded video: a synthetic scene filmed by a camera
//! that pans and shakes in a known way is written as H.264, then analysed. The
//! measured camera path must follow the true one, and the steadied clip must
//! barely move once drawn.

// Integration tests use helper functions outside `#[test]` functions, which
// clippy's `allow-unwrap-in-tests` does not cover.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use image::{Rgba, RgbaImage};
use kadr_core::clip::{PlaybackDirection, PlaybackSpeed};
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, ReplaceEffect,
    SetClipDirection, SetClipSpeed, SetClipSpeedRamp, SplitClip, TrackPosition, TrimClip,
};
use kadr_core::effect::{EffectKind, Stabilization};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::speed_ramp::SpeedRampPreset;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::clip_geometry::{SourceToCanvasMapping, clip_source_placement};
use kadr_engine::quick_assembly::assemble_project_from_files;
use kadr_engine::still_frames::{clip_pictures_at, timeline_pictures_at};
use kadr_engine::{
    ExportCancellation, ExportRequest, RendererPreference, StabilizationError,
    StabilizationRequest, TrackingCancellation, analyse_camera_path, export_project,
    stabilization_summary,
};
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, MediaBackend, VideoCodec, VideoEncoderPreference,
    VideoFrame, VideoQuality,
};
use kadr_vision::camera_motion::CameraMotionEstimator;
use kadr_vision::camera_path::CameraPose;
use kadr_vision::synthetic_scenes::ShakenCameraFrame;
use kadr_vision::{GreyImage, Point, SimilarityTransform};

mod support;
use support::test_media_backend;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const FRAME_RATE: FrameRate = FrameRate::FPS_30;
/// Four seconds.
const FRAME_COUNT: u64 = 120;

/// Where the camera is at each frame: a steady pan to the right with a shake
/// in both directions and a little roll. Frame 0 is the reference (no motion).
fn camera_at(frame_index: u64) -> SimilarityTransform {
    let frame = frame_index as f32;
    SimilarityTransform {
        center: Point {
            x: WIDTH as f32 / 2.0,
            y: HEIGHT as f32 / 2.0,
        },
        shift_x_in_pixels: 1.5 * frame + 3.0 * (0.9 * frame).sin(),
        shift_y_in_pixels: 2.0 * (1.3 * frame).sin(),
        rotation_in_degrees: 0.3 * (0.7 * frame).sin(),
        scale_factor: 1.0,
    }
}

/// The shaky video, encoded once for all the tests of this file.
fn shaky_video() -> &'static Path {
    static VIDEO: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let (_, path) = VIDEO.get_or_init(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shaky.mp4");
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
        for frame_index in 0..FRAME_COUNT {
            let grey = ShakenCameraFrame {
                width: WIDTH as usize,
                height: HEIGHT as usize,
                background_seed: 7,
                camera: camera_at(frame_index),
                moving_object: None,
                noise_amplitude: 0.0,
                noise_seed: 0,
            }
            .render();
            let picture = RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
                let value = grey.value(x as usize, y as usize).round().clamp(0.0, 255.0) as u8;
                Rgba([value, value, value, 255])
            });
            sink.write_video_frame(&VideoFrame::Rgba(picture)).unwrap();
        }
        sink.finish().unwrap();
        (directory, path)
    });
    path
}

fn project_settings() -> ProjectSettings {
    ProjectSettings {
        canvas_size: PictureSize {
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
        },
        frame_rate: FRAME_RATE,
        ..ProjectSettings::landscape_1080p()
    }
}

/// A project showing the video `file` from the start of the timeline.
fn project_with(file: &Path) -> Project {
    assemble_project_from_files(
        &test_media_backend(),
        &[file.to_path_buf()],
        project_settings(),
        TimeSpan::from_whole_seconds(2),
    )
    .unwrap()
}

#[test]
fn the_camera_path_follows_a_known_shake() {
    let project = project_with(shaky_video());
    let clip_id = project.timeline().clip_ids()[0];
    let request = StabilizationRequest::for_clip(&project, clip_id).unwrap();
    assert_eq!(request.frame_count(), FRAME_COUNT);

    let mut last_progress = None;
    let report = analyse_camera_path(
        &test_media_backend(),
        &request,
        &mut |progress| last_progress = Some(progress),
        &TrackingCancellation::new(),
    )
    .unwrap();

    assert_eq!(last_progress.unwrap().fraction(), 1.0);
    let path = &report.camera_path;
    assert_eq!(path.len() as u64, FRAME_COUNT);
    assert_eq!(report.unmeasured_frame_count, 0);
    assert_eq!(path[0].source_time, Timestamp::ZERO);
    assert!(!path[0].motion_was_measured);
    for frame_index in 1..FRAME_COUNT {
        let (previous, current) = (&path[frame_index as usize - 1], &path[frame_index as usize]);
        let (true_previous, true_current) = (camera_at(frame_index - 1), camera_at(frame_index));
        assert_eq!(
            current.source_time,
            FRAME_RATE.timestamp_of_frame(frame_index)
        );
        assert!(current.motion_was_measured, "frame {frame_index}");
        let step_error_x = (current.shift_x_in_pixels - previous.shift_x_in_pixels)
            - (true_current.shift_x_in_pixels - true_previous.shift_x_in_pixels);
        let step_error_y = (current.shift_y_in_pixels - previous.shift_y_in_pixels)
            - (true_current.shift_y_in_pixels - true_previous.shift_y_in_pixels);
        assert!(
            step_error_x.hypot(step_error_y) <= 0.3,
            "frame {frame_index}: the step is off by ({step_error_x}, {step_error_y}) pixels"
        );
        let roll_error = (current.rotation_in_degrees - previous.rotation_in_degrees)
            - (true_current.rotation_in_degrees - true_previous.rotation_in_degrees);
        assert!(
            roll_error.abs() <= 0.05,
            "frame {frame_index}: the roll step is off by {roll_error}°"
        );
    }
    // Four seconds of steps add up to almost no drift.
    let (last, truth) = (&path[path.len() - 1], camera_at(FRAME_COUNT - 1));
    assert!(
        (last.shift_x_in_pixels - truth.shift_x_in_pixels).abs() < 3.0,
        "{last:?}"
    );
    assert!(
        (last.shift_y_in_pixels - truth.shift_y_in_pixels).abs() < 3.0,
        "{last:?}"
    );
    assert!((last.scale_factor - 1.0).abs() < 0.01, "{last:?}");

    // The effect made from the report is accepted by the project's rules, and a
    // few pixels of shake need only a small enlargement.
    let stabilization = report.stabilization_with(Stabilization::DEFAULT_SMOOTHING_IN_SECONDS);
    let summary = stabilization_summary(&stabilization);
    assert!(
        summary.zoom_factor > 1.005 && summary.zoom_factor < 1.05,
        "{summary:?}"
    );
    assert_eq!(summary.partly_corrected_frame_count, 0);
    assert!(summary.largest_shift_in_pixels > 2.0 && summary.largest_shift_in_pixels < 12.0);
    let mut session = EditSession::new(project).unwrap();
    session
        .execute(AddEffect::new(
            clip_id,
            EffectKind::Stabilization(stabilization),
        ))
        .unwrap();
}

#[test]
fn the_analysis_covers_the_clip_and_a_second_around_it() {
    let mut session = EditSession::new(project_with(shaky_video())).unwrap();
    let first_clip_id = session.project().timeline().clip_ids()[0];
    let middle_clip_id = session
        .execute(SplitClip::new(
            first_clip_id,
            Timestamp::from_milliseconds(1_500),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    let last_clip_id = session
        .execute(SplitClip::new(
            middle_clip_id,
            Timestamp::from_milliseconds(2_500),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    let project = session.project();

    // The middle clip shows 1.5 s to 2.5 s of the file.
    let middle = StabilizationRequest::for_clip(project, middle_clip_id).unwrap();
    assert_eq!(middle.source_start, Timestamp::from_milliseconds(500));
    assert_eq!(middle.source_end, Timestamp::from_milliseconds(3_500));
    assert_eq!(middle.frame_count(), 90);
    // Nothing is analysed before the start of the file…
    let first = StabilizationRequest::for_clip(project, first_clip_id).unwrap();
    assert_eq!(first.source_start, Timestamp::ZERO);
    assert_eq!(first.source_end, Timestamp::from_milliseconds(2_500));
    // … or after its end.
    let last = StabilizationRequest::for_clip(project, last_clip_id).unwrap();
    assert_eq!(last.source_start, Timestamp::from_milliseconds(1_500));
    assert!(
        last.source_end < Timestamp::from_milliseconds(4_200),
        "{last:?}"
    );
    assert!(last.frame_count() <= FRAME_COUNT - 45, "{last:?}");
}

#[test]
fn cancelling_stops_the_analysis() {
    let project = project_with(shaky_video());
    let request =
        StabilizationRequest::for_clip(&project, project.timeline().clip_ids()[0]).unwrap();
    let cancellation = TrackingCancellation::new();
    cancellation.cancel();
    let result = analyse_camera_path(&test_media_backend(), &request, &mut |_| {}, &cancellation);
    assert!(matches!(result, Err(StabilizationError::Cancelled)));
}

#[test]
fn images_and_titles_are_refused() {
    let mut session = EditSession::new(Project::new(project_settings())).unwrap();
    let track_id = session
        .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap();

    // A still image: nothing moves in it. The rules do not look at the disk, so
    // the file does not have to exist.
    let image_asset_id = session
        .execute(ImportMedia::new(MediaAssetDescription {
            file_path: PathBuf::from("images/logo.png"),
            display_name: "logo.png".to_string(),
            kind: MediaKind::Image,
            duration: None,
            picture_size: Some(PictureSize {
                width_in_pixels: WIDTH,
                height_in_pixels: HEIGHT,
            }),
            frame_rate: None,
            audio_format: None,
        }))
        .unwrap()
        .first_media_asset_id()
        .unwrap();
    let image_clip_id = session
        .execute(AddClip::media(
            track_id,
            image_asset_id,
            Timestamp::ZERO,
            Timestamp::from_whole_seconds(2),
            Timestamp::from_whole_seconds(5),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    let refused = StabilizationRequest::for_clip(session.project(), image_clip_id);
    assert!(matches!(
        refused,
        Err(StabilizationError::NotAVideoClip { clip_id }) if clip_id == image_clip_id
    ));
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("does not show a video"), "{message}");

    // A title.
    let title_clip_id = session
        .execute(AddClip::text(
            track_id,
            "KADR",
            TimeSpan::from_whole_seconds(1),
            Timestamp::ZERO,
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    assert!(matches!(
        StabilizationRequest::for_clip(session.project(), title_clip_id),
        Err(StabilizationError::NotAVideoClip { .. })
    ));

    // A clip that does not exist.
    assert!(matches!(
        StabilizationRequest::for_clip(session.project(), ClipId::from_raw(999)),
        Err(StabilizationError::Edit(EditError::ClipNotFound { .. }))
    ));
}

/// The project of [`project_with`] on the shaky video, its clip stabilised with
/// the default smoothing.
fn stabilized_project() -> (Project, ClipId) {
    let project = project_with(shaky_video());
    let clip_id = project.timeline().clip_ids()[0];
    let stabilization = stabilization_of(&project, clip_id);
    let mut session = EditSession::new(project).unwrap();
    session
        .execute(AddEffect::new(
            clip_id,
            EffectKind::Stabilization(stabilization),
        ))
        .unwrap();
    (session.project().clone(), clip_id)
}

/// The stabilisation of clip `clip_id` with the default smoothing.
fn stabilization_of(project: &Project, clip_id: ClipId) -> Stabilization {
    let request = StabilizationRequest::for_clip(project, clip_id).unwrap();
    analyse_camera_path(
        &test_media_backend(),
        &request,
        &mut |_| {},
        &TrackingCancellation::new(),
    )
    .unwrap()
    .stabilization_with(Stabilization::DEFAULT_SMOOTHING_IN_SECONDS)
}

/// The timeline's pictures at `frame_indices`, drawn by the CPU.
fn timeline_frames(project: &Project, frame_indices: impl Iterator<Item = u64>) -> Vec<RgbaImage> {
    let times: Vec<Timestamp> = frame_indices
        .map(|frame_index| FRAME_RATE.timestamp_of_frame(frame_index))
        .collect();
    timeline_pictures_at(
        project,
        &test_media_backend(),
        RendererPreference::CpuOnly,
        &times,
    )
    .unwrap()
}

/// The green channel of `picture` (the pictures are grey) as a grey image.
fn grey_image_of(picture: &RgbaImage) -> GreyImage {
    GreyImage::from_fn(
        picture.width() as usize,
        picture.height() as usize,
        |column, row| f32::from(picture.get_pixel(column as u32, row as u32)[1]),
    )
}

/// How much the pictures still shake: their camera path, measured again, at
/// the centre and the corners, minus its own Gaussian average over a quarter
/// of a second (root mean square, in pixels).
fn shake_left_in(pictures: &[RgbaImage]) -> f64 {
    let center = Point {
        x: WIDTH as f32 / 2.0,
        y: HEIGHT as f32 / 2.0,
    };
    let mut estimator = CameraMotionEstimator::new();
    let mut pose = CameraPose::IDENTITY;
    let mut poses = Vec::new();
    for (index, picture) in pictures.iter().enumerate() {
        let motion = estimator.push_frame(grey_image_of(picture)).unwrap();
        if index > 0 {
            let motion = motion.unwrap_or_else(|| panic!("frame {index} could not be followed"));
            pose = pose.followed_by(&motion, center);
        }
        poses.push(pose);
    }
    let half_width = f64::from(WIDTH) / 2.0;
    let half_height = f64::from(HEIGHT) / 2.0;
    let check_points = [
        (0.0, 0.0),
        (-half_width, -half_height),
        (half_width, -half_height),
        (-half_width, half_height),
        (half_width, half_height),
    ];
    let mut square_sum = 0.0;
    let mut count = 0;
    for (x, y) in check_points {
        let seen: Vec<(f64, f64)> = poses
            .iter()
            .map(|pose| {
                let (sin, cos) = pose.rotation_in_degrees.to_radians().sin_cos();
                let scale = pose.scale_factor;
                (
                    scale * (cos * x - sin * y) + pose.shift_x_in_pixels,
                    scale * (sin * x + cos * y) + pose.shift_y_in_pixels,
                )
            })
            .collect();
        for (shake_x, shake_y) in high_passed(&seen) {
            square_sum += shake_x * shake_x + shake_y * shake_y;
            count += 1;
        }
    }
    (square_sum / f64::from(count)).sqrt()
}

/// `positions` minus their Gaussian average over a quarter of a second,
/// continued past the ends by point reflection (a steady pan is no shake).
fn high_passed(positions: &[(f64, f64)]) -> Vec<(f64, f64)> {
    const FRAMES_PER_SECOND: f64 = 30.0;
    let sigma = 0.25 * FRAMES_PER_SECOND;
    let reach = (3.0 * sigma) as i64;
    let last = positions.len() as i64 - 1;
    let position_at = |index: i64| -> (f64, f64) {
        let mirrored = |end: i64, other: i64| {
            let (end, other) = (positions[end as usize], positions[other as usize]);
            (2.0 * end.0 - other.0, 2.0 * end.1 - other.1)
        };
        if index < 0 {
            mirrored(0, (-index).min(last))
        } else if index > last {
            mirrored(last, (2 * last - index).max(0))
        } else {
            positions[index as usize]
        }
    };
    (0..=last)
        .map(|index| {
            let (mut sum_x, mut sum_y, mut weight_sum) = (0.0, 0.0, 0.0);
            for offset in -reach..=reach {
                let weight = (-((offset * offset) as f64) / (2.0 * sigma * sigma)).exp();
                let (x, y) = position_at(index + offset);
                sum_x += weight * x;
                sum_y += weight * y;
                weight_sum += weight;
            }
            let (x, y) = positions[index as usize];
            (x - sum_x / weight_sum, y - sum_y / weight_sum)
        })
        .collect()
}

#[test]
fn stabilized_timeline_frames_barely_move() {
    let (stabilized, _) = stabilized_project();
    let shake_filmed = shake_left_in(&timeline_frames(
        &project_with(shaky_video()),
        0..FRAME_COUNT,
    ));
    let shake_left = shake_left_in(&timeline_frames(&stabilized, 0..FRAME_COUNT));
    assert!(shake_filmed > 2.0, "the video shakes by {shake_filmed} px");
    assert!(
        shake_left <= 0.5,
        "{shake_left} px of shake left (the video shakes by {shake_filmed} px)"
    );
}

#[test]
fn a_split_leaves_the_frames_on_both_sides_unchanged() {
    let (project, clip_id) = stabilized_project();
    let frames = 57..63;
    let before = timeline_frames(&project, frames.clone());
    let mut session = EditSession::new(project).unwrap();
    session
        .execute(SplitClip::new(clip_id, FRAME_RATE.timestamp_of_frame(60)))
        .unwrap();
    assert_eq!(session.project().timeline().clip_ids().len(), 2);
    let after = timeline_frames(session.project(), frames);
    for (index, (before, after)) in before.iter().zip(&after).enumerate() {
        assert!(before == after, "frame {} changed", 57 + index);
    }
}

#[test]
fn half_speed_repeats_each_frames_correction() {
    let (project, clip_id) = stabilized_project();
    let mut session = EditSession::new(project).unwrap();
    session
        .execute(SetClipSpeed::new(
            clip_id,
            PlaybackSpeed::from_fraction(1, 2).unwrap(),
        ))
        .unwrap();
    // At half speed, timeline frames 2k and 2k + 1 both show source frame k.
    let pictures = timeline_frames(session.project(), 80..86);
    for [first, second] in pictures.as_chunks::<2>().0 {
        assert!(first == second, "a source frame is drawn two ways");
    }
    assert!(
        pictures[1] != pictures[2],
        "the next source frame is the same"
    );
}

#[test]
fn a_reversed_stabilized_clip_draws_the_steadied_frames_backwards() {
    let (project, clip_id) = stabilized_project();
    let forwards = timeline_frames(&project, 0..FRAME_COUNT);
    let mut session = EditSession::new(project).unwrap();
    session
        .execute(SetClipDirection::new(clip_id, PlaybackDirection::Reversed))
        .unwrap();
    // The correction belongs to the source frame: timeline frame n of the
    // reversed clip is frame 119 − n of the forward one, pixel for pixel.
    let backwards = timeline_frames(session.project(), 0..FRAME_COUNT);
    for (index, picture) in backwards.iter().enumerate() {
        let forward_index = FRAME_COUNT as usize - 1 - index;
        assert!(
            *picture == forwards[forward_index],
            "reversed frame {index} is not forward frame {forward_index}"
        );
    }
}

#[test]
fn a_stabilized_clip_along_a_speed_curve_steadies_each_frame_as_forwards() {
    let (project, clip_id) = stabilized_project();
    let forwards = timeline_frames(&project, 0..FRAME_COUNT);
    let mut session = EditSession::new(project).unwrap();
    session
        .execute(SetClipSpeedRamp::new(
            clip_id,
            Some(SpeedRampPreset::Hero.shape()),
        ))
        .unwrap();
    let clip = session.project().require_clip(clip_id).unwrap().1.clone();
    let ramped_frame_count = FRAME_RATE.frame_count_covering(clip.timeline_duration());
    let checked: Vec<u64> = (0..ramped_frame_count).step_by(5).collect();
    let ramped = timeline_frames(session.project(), checked.iter().copied());
    for (frame_index, picture) in checked.iter().zip(&ramped) {
        let source_time = clip
            .source_time_at(FRAME_RATE.timestamp_of_frame(*frame_index))
            .unwrap();
        let source_frame = FRAME_RATE.frame_index_at(source_time) as usize;
        assert!(
            *picture == forwards[source_frame],
            "frame {frame_index} along the curve is not forward frame {source_frame}"
        );
    }
}

/// The grey level of `picture` at the point `(x, y)` (in pixels, from the
/// top-left corner), interpolated between pixel centres.
fn grey_at(picture: &RgbaImage, x: f32, y: f32) -> f32 {
    let (x, y) = (x - 0.5, y - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (along_x, along_y) = (x - left, y - top);
    let value = |column: f32, row: f32| {
        let column = column.clamp(0.0, picture.width() as f32 - 1.0) as u32;
        let row = row.clamp(0.0, picture.height() as f32 - 1.0) as u32;
        f32::from(picture.get_pixel(column, row)[1])
    };
    let upper = value(left, top) * (1.0 - along_x) + value(left + 1.0, top) * along_x;
    let lower = value(left, top + 1.0) * (1.0 - along_x) + value(left + 1.0, top + 1.0) * along_x;
    upper * (1.0 - along_y) + lower * along_y
}

/// Mean difference between `drawn` (the timeline's picture) and `source` seen
/// through `mapping`, over a grid of canvas pixels.
fn mean_difference_through(
    mapping: &SourceToCanvasMapping,
    source: &RgbaImage,
    drawn: &RgbaImage,
) -> f32 {
    // The canvas-to-source map: the inverse of the mapping's affine matrix.
    let [a, b, c, d, e, f] = mapping.matrix;
    let determinant = a * d - b * c;
    let mut total = 0.0;
    let mut count = 0;
    for row in (20..HEIGHT - 20).step_by(7) {
        for column in (20..WIDTH - 20).step_by(7) {
            let (x, y) = (column as f32 + 0.5 - e, row as f32 + 0.5 - f);
            let source_x = (d * x - c * y) / determinant;
            let source_y = (-b * x + a * y) / determinant;
            let drawn_value = f32::from(drawn.get_pixel(column, row)[1]);
            total += (drawn_value - grey_at(source, source_x, source_y)).abs();
            count += 1;
        }
    }
    total / count as f32
}

#[test]
fn clip_source_placement_matches_the_rendered_picture() {
    let (project, clip_id) = stabilized_project();
    let frame_index = 47;
    let timeline_time = FRAME_RATE.timestamp_of_frame(frame_index);
    let placement = clip_source_placement(&project, clip_id, timeline_time)
        .unwrap()
        .unwrap();
    assert_eq!(placement.source_time, timeline_time);
    let source = clip_pictures_at(&project, &test_media_backend(), clip_id, &[timeline_time])
        .unwrap()
        .remove(0)
        .picture;
    let drawn = timeline_frames(&project, [frame_index].into_iter()).remove(0);
    let steadied_difference = mean_difference_through(&placement.mapping, &source, &drawn);
    // Without its correction, the mapping misses the drawn picture.
    let unsteadied = clip_source_placement(&project_with(shaky_video()), clip_id, timeline_time)
        .unwrap()
        .unwrap();
    let unsteadied_difference = mean_difference_through(&unsteadied.mapping, &source, &drawn);
    // The correction moves the picture inside the clip's place, which stays.
    let whole_canvas = [0.0, 0.0, WIDTH as f32, HEIGHT as f32];
    assert_eq!(placement.resting_bounds, whole_canvas);
    assert_eq!(unsteadied.resting_bounds, whole_canvas);
    assert!(
        steadied_difference < 3.0 && unsteadied_difference > 3.0 * steadied_difference,
        "the drawn picture differs by {steadied_difference} grey levels from the mapped one, \
         {unsteadied_difference} without the correction"
    );
}

#[test]
fn frames_are_decoded_at_their_sample_time() {
    let (project, clip_id) = stabilized_project();
    let mut session = EditSession::new(project).unwrap();
    // The clip now starts half a frame into the file: its timeline frames fall
    // between the file's frames.
    let half_a_frame = TimeSpan::from_ticks(FRAME_RATE.timestamp_of_frame(1).ticks() / 2);
    session
        .execute(TrimClip::new(
            clip_id,
            ClipEdge::Start,
            Timestamp::ZERO + half_a_frame,
        ))
        .unwrap();
    let project = session.project();
    let clip = project.timeline().find_clip(clip_id).unwrap().1;
    for frame_index in [10, 11, 40] {
        let timeline_time = clip.timeline_start
            + TimeSpan::from_ticks(FRAME_RATE.timestamp_of_frame(frame_index).ticks());
        let placement = clip_source_placement(project, clip_id, timeline_time)
            .unwrap()
            .unwrap();
        // The source moment shown is the start of the file's frame there: the
        // moment its camera path sample was measured at.
        assert_eq!(
            placement.source_time,
            FRAME_RATE.timestamp_of_frame(frame_index),
            "frame {frame_index}"
        );
    }
}

#[test]
fn the_export_warns_about_frames_outside_the_analysed_part() {
    let mut session = EditSession::new(project_with(shaky_video())).unwrap();
    let first_clip_id = session.project().timeline().clip_ids()[0];
    let second_clip_id = session
        .execute(SplitClip::new(
            first_clip_id,
            Timestamp::from_whole_seconds(2),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    // The second clip's analysis covers 1 s to the end of the file: it steadies
    // all of the second clip, and only the second half of the first one.
    let stabilization = stabilization_of(session.project(), second_clip_id);
    for clip_id in [first_clip_id, second_clip_id] {
        session
            .execute(AddEffect::new(
                clip_id,
                EffectKind::Stabilization(stabilization.clone()),
            ))
            .unwrap();
    }
    let warnings = exported_warnings(session.project());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains(&format!("clip {first_clip_id} shows frames outside"))
            && warnings[0].contains("from 1.00 s"),
        "{warnings:?}"
    );

    // A stabilisation whose enlargement is too small for its shake.
    let (project, clip_id) = stabilized_project();
    let mut session = EditSession::new(project).unwrap();
    let effect_id = session
        .project()
        .timeline()
        .find_clip(clip_id)
        .unwrap()
        .1
        .effects[0]
        .id;
    let not_enlarged = Stabilization {
        zoom_factor: Stabilization::MINIMUM_ZOOM_FACTOR,
        ..stabilization_of(session.project(), clip_id)
    };
    session
        .execute(ReplaceEffect::new(
            clip_id,
            effect_id,
            EffectKind::Stabilization(not_enlarged),
        ))
        .unwrap();
    let warnings = exported_warnings(session.project());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("only partly steadied"), "{warnings:?}");
}

/// The warnings of a CPU export of `project`.
fn exported_warnings(project: &Project) -> Vec<String> {
    let directory = tempfile::tempdir().unwrap();
    export_project(
        project,
        &test_media_backend(),
        &ExportRequest {
            output_path: directory.path().join("steady.mp4"),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::CpuOnly,
            copies_unchanged_parts: false,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap()
    .warnings
}

#[test]
fn cpu_and_gpu_pictures_of_a_stabilized_clip_agree() {
    let (project, _) = stabilized_project();
    let times: Vec<Timestamp> = [0, 31, 64, 119]
        .into_iter()
        .map(|frame_index| FRAME_RATE.timestamp_of_frame(frame_index))
        .collect();
    let backend = test_media_backend();
    let by_the_cpu =
        timeline_pictures_at(&project, &backend, RendererPreference::CpuOnly, &times).unwrap();
    // Without a GPU this draws on the CPU again, and agrees trivially.
    let by_the_gpu = timeline_pictures_at(
        &project,
        &backend,
        RendererPreference::GpuIfAvailable,
        &times,
    )
    .unwrap();
    for (cpu, gpu) in by_the_cpu.iter().zip(&by_the_gpu) {
        let square_sum: f64 = cpu
            .pixels()
            .zip(gpu.pixels())
            .flat_map(|(cpu, gpu)| (0..3).map(move |channel| (cpu[channel], gpu[channel])))
            .map(|(cpu, gpu)| (f64::from(cpu) - f64::from(gpu)).powi(2))
            .sum();
        let mean_square = square_sum / (3.0 * f64::from(WIDTH * HEIGHT));
        let peak_signal_to_noise = 10.0 * (255.0 * 255.0 / mean_square.max(1e-9)).log10();
        assert!(
            peak_signal_to_noise >= 42.0,
            "the CPU and GPU pictures differ: PSNR {peak_signal_to_noise:.1} dB"
        );
    }
}

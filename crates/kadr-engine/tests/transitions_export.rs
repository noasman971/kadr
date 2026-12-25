//! Transitions and text animations in exports: a dissolve mixes the two clips, a
//! slide pushes one out while the other comes in, a fade starts from the
//! background, and a typed-on title shows its first letters first.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use image::{Rgba, RgbaImage};
use kadr_core::color::Color;
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, SetClipTransition,
    SetTextAnimation, TrackPosition,
};
use kadr_core::effect::{
    BlurShape, BlurStyle, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
    TrackingConfidence,
};
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::text_animation::{TextAnimation, TextAnimationStyle};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_core::transition::{SlideDirection, Transition, TransitionKind, TransitionStyle};
use kadr_engine::still_frames::timeline_pictures_at;
use kadr_engine::{ExportCancellation, ExportRequest, RendererPreference, export_project};
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, MediaBackend, VideoCodec, VideoEncoderPreference,
    VideoFrame, VideoQuality,
};

mod support;
use support::test_media_backend;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
/// Colour tolerance after the H.264 round trip.
const COLOUR_TOLERANCE: u8 = 40;

/// Makes the tests of this file render one at a time: the calling test waits for
/// its turn, and keeps it until its thread ends.
///
/// Software GPUs (WARP on Windows, lavapipe on Linux) crash now and then when
/// several tests render at once: `effects_export.rs` crashed CI's Linux with a
/// segmentation fault. Same helper as in `proxies.rs` and `gpu_matches_cpu.rs`.
fn wait_for_a_turn_on_the_gpu() {
    static TURN: Mutex<()> = Mutex::new(());
    thread_local! {
        static HELD_TURN: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
    }
    HELD_TURN.with(|held_turn| {
        let mut held_turn = held_turn.borrow_mut();
        if held_turn.is_none() {
            // A test that failed while holding the turn must not fail the others.
            *held_turn = Some(TURN.lock().unwrap_or_else(PoisonError::into_inner));
        }
    });
}

/// A one-second video entirely of one colour.
fn solid_colour_video(directory: &Path, name: &str, color: [u8; 3]) -> PathBuf {
    let [red, green, blue] = color;
    let picture = RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([red, green, blue, 255]));
    still_video(directory, name, picture)
}

/// A one-second video showing `picture`, as large as the canvas.
fn still_video(directory: &Path, name: &str, picture: RgbaImage) -> PathBuf {
    let path = directory.join(name);
    let backend = test_media_backend();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.clone(),
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
            frame_rate: FrameRate::FPS_25,
            audio_sample_rate_in_hertz: 48_000,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    let picture = VideoFrame::Rgba(picture);
    for _ in 0..25 {
        sink.write_video_frame(&picture).unwrap();
    }
    sink.finish().unwrap();
    path
}

/// A small black project being edited, with one video track.
struct EditedProject {
    session: EditSession,
    track_id: TrackId,
}

impl EditedProject {
    fn new() -> Self {
        let settings = ProjectSettings {
            canvas_size: PictureSize {
                width_in_pixels: WIDTH,
                height_in_pixels: HEIGHT,
            },
            ..ProjectSettings::landscape_1080p()
        };
        let mut session = EditSession::new(Project::new(settings)).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        Self { session, track_id }
    }

    /// Places the whole of a one-second `video` at `start_second`.
    fn add_video(&mut self, video: &Path, start_second: u64) -> ClipId {
        let backend = test_media_backend();
        let media_id = self
            .session
            .execute(ImportMedia::new(backend.probe(video).unwrap()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        self.session
            .execute(AddClip::media(
                self.track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(1),
                Timestamp::from_whole_seconds(start_second),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap()
    }

    fn set_entry_transition(&mut self, clip_id: ClipId, style: TransitionStyle, milliseconds: u64) {
        self.session
            .execute(SetClipTransition::new(
                clip_id,
                ClipEdge::Start,
                Some(Transition {
                    style,
                    duration: TimeSpan::from_milliseconds(milliseconds),
                }),
            ))
            .unwrap();
    }

    /// Exports the project and returns the colour of the pixels at the given
    /// columns (middle row) at each of the given moments.
    fn export_and_read(
        &self,
        directory: &Path,
        renderer_preference: RendererPreference,
        moments_in_milliseconds: &[u64],
        columns: &[u32],
    ) -> Vec<Vec<[u8; 3]>> {
        let output = export(self.session.project(), directory, renderer_preference);
        let backend = test_media_backend();
        let mut source = backend.open_video_source(&output).unwrap();
        moments_in_milliseconds
            .iter()
            .map(|&milliseconds| {
                let frame = source
                    .frame_at(Timestamp::from_milliseconds(milliseconds))
                    .unwrap();
                let picture = frame.to_rgba();
                columns
                    .iter()
                    .map(|&column| {
                        let pixel = picture.get_pixel(column, HEIGHT / 2);
                        [pixel[0], pixel[1], pixel[2]]
                    })
                    .collect()
            })
            .collect()
    }
}

fn export(project: &Project, directory: &Path, renderer_preference: RendererPreference) -> PathBuf {
    wait_for_a_turn_on_the_gpu();
    let output_path = directory.join(format!("export-{renderer_preference:?}.mp4"));
    export_project(
        project,
        &test_media_backend(),
        &ExportRequest {
            output_path: output_path.clone(),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference,
            copies_unchanged_parts: false,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap();
    output_path
}

fn assert_colour_close(found: [u8; 3], expected: [u8; 3], context: &str) {
    let is_close = found
        .iter()
        .zip(expected)
        .all(|(found, expected)| found.abs_diff(expected) <= COLOUR_TOLERANCE);
    assert!(
        is_close,
        "{context}: {found:?} instead of about {expected:?}"
    );
}

#[test]
fn a_fade_between_two_clips_dissolves_one_into_the_other() {
    let directory = tempfile::tempdir().unwrap();
    let mut edited = EditedProject::new();
    edited.add_video(&solid_colour_video(directory.path(), "red.mp4", RED), 0);
    let blue_clip_id = edited.add_video(&solid_colour_video(directory.path(), "blue.mp4", BLUE), 1);
    edited.set_entry_transition(blue_clip_id, TransitionStyle::Fade, 600);

    for renderer_preference in [
        RendererPreference::CpuOnly,
        RendererPreference::GpuIfAvailable,
    ] {
        let colours = edited.export_and_read(
            directory.path(),
            renderer_preference,
            &[900, 1_300, 1_700],
            &[WIDTH / 2],
        );
        // The red file ends at 1 s: its last frame is held under the dissolve.
        assert_colour_close(colours[0][0], RED, "before the cut");
        assert_colour_close(colours[1][0], [128, 0, 128], "halfway through the dissolve");
        assert_colour_close(colours[2][0], BLUE, "after the dissolve");
    }
}

#[test]
fn a_slide_pushes_the_previous_clip_out() {
    let directory = tempfile::tempdir().unwrap();
    let mut edited = EditedProject::new();
    edited.add_video(&solid_colour_video(directory.path(), "red.mp4", RED), 0);
    let blue_clip_id = edited.add_video(&solid_colour_video(directory.path(), "blue.mp4", BLUE), 1);
    let slide_left = TransitionStyle::Slide {
        direction: SlideDirection::Left,
    };
    edited.set_entry_transition(blue_clip_id, slide_left, 1_000);

    let colours = edited.export_and_read(
        directory.path(),
        RendererPreference::GpuIfAvailable,
        &[1_500],
        &[WIDTH / 4, WIDTH * 3 / 4],
    );
    // Halfway: the red clip fills the left half, the blue one the right half.
    assert_colour_close(colours[0][0], RED, "left half");
    assert_colour_close(colours[0][1], BLUE, "right half");
}

#[test]
fn a_fade_with_nothing_before_starts_from_the_background() {
    let directory = tempfile::tempdir().unwrap();
    let mut edited = EditedProject::new();
    let red_clip_id = edited.add_video(&solid_colour_video(directory.path(), "red.mp4", RED), 0);
    edited.set_entry_transition(red_clip_id, TransitionStyle::Fade, 800);

    let colours = edited.export_and_read(
        directory.path(),
        RendererPreference::GpuIfAvailable,
        &[0, 400, 900],
        &[WIDTH / 2],
    );
    assert_colour_close(colours[0][0], [0, 0, 0], "first frame");
    assert_colour_close(colours[1][0], [128, 0, 0], "halfway");
    assert_colour_close(colours[2][0], RED, "after the fade");
}

/// A lone video as large as the canvas is copied untouched, except during its
/// transitions: here through white, from and into the background.
#[test]
fn a_dip_to_white_at_free_edges_goes_from_the_background_and_back() {
    let directory = tempfile::tempdir().unwrap();
    let mut edited = EditedProject::new();
    let clip_id = edited.add_video(&solid_colour_video(directory.path(), "red.mp4", RED), 0);
    for edge in [ClipEdge::Start, ClipEdge::End] {
        edited
            .session
            .execute(SetClipTransition::new(
                clip_id,
                edge,
                Some(Transition {
                    style: TransitionStyle::DipToWhite,
                    duration: TimeSpan::from_milliseconds(400),
                }),
            ))
            .unwrap();
    }
    for renderer_preference in [
        RendererPreference::CpuOnly,
        RendererPreference::GpuIfAvailable,
    ] {
        let colours = edited.export_and_read(
            directory.path(),
            renderer_preference,
            &[0, 200, 500, 800, 980],
            &[WIDTH / 2],
        );
        assert_colour_close(colours[0][0], [0, 0, 0], "first frame");
        assert_colour_close(colours[1][0], [255, 255, 255], "halfway in");
        assert_colour_close(colours[2][0], RED, "between the two");
        assert_colour_close(colours[3][0], [255, 255, 255], "halfway out");
        assert_colour_close(colours[4][0], [0, 0, 0], "last frame");
    }
}

/// A red square ("the face") in the middle of a green picture.
fn face_video(directory: &Path) -> PathBuf {
    let picture = RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
        if (130..190).contains(&x) && (90..150).contains(&y) {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 255, 0, 255])
        }
    });
    still_video(directory, "face.mp4", picture)
}

/// Hides the square of [`face_video`] under the green around it.
fn blur_over_the_face() -> EffectKind {
    let sample_at = |second| RegionSample {
        source_time: Timestamp::from_whole_seconds(second),
        region: PixelRegion {
            left_in_pixels: 130.0,
            top_in_pixels: 90.0,
            width_in_pixels: 60.0,
            height_in_pixels: 60.0,
        },
        confidence: TrackingConfidence::Confident,
        origin: RegionSampleOrigin::Tracker,
    };
    EffectKind::TrackedBlur(TrackedBlur {
        style: BlurStyle::SolidFill {
            color: Color::from_rgb(0, 255, 0),
        },
        shape: BlurShape::Rectangle,
        margin_in_percent: 20.0,
        edge_softness_in_pixels: 0.0,
        region_samples: vec![sample_at(0), sample_at(1)].into(),
        hand_placed_boxes: Vec::new(),
        off_stretches: Vec::new(),
    })
}

/// How many pixels of two pictures clearly differ.
fn differing_pixel_count(first: &RgbaImage, second: &RgbaImage) -> usize {
    first
        .pixels()
        .zip(second.pixels())
        .filter(|(first, second)| {
            (0..3).any(|channel| first[channel].abs_diff(second[channel]) > 50)
        })
        .count()
}

/// Privacy: whatever a transition does with the two pictures, a face hidden by
/// a tracked blur is hidden before, on the side leaving and on the one arriving.
/// The blur paints the face like what is around it, so each picture must be the
/// one a video without any face gives (some styles bring red light of their own).
#[test]
fn a_blurred_face_stays_hidden_during_every_transition() {
    let directory = tempfile::tempdir().unwrap();
    let face = face_video(directory.path());
    let faceless = solid_colour_video(directory.path(), "green.mp4", [0, 255, 0]);
    let blue = solid_colour_video(directory.path(), "blue.mp4", BLUE);
    // The transition lasts 0.6 s from 1 s on: a moment showing each side.
    for (face_leaves, milliseconds) in [(true, 1_230), (false, 1_370)] {
        let edit_with = |video: &Path| {
            let mut edited = EditedProject::new();
            let videos = if face_leaves {
                [video, &blue]
            } else {
                [&blue, video]
            };
            let clip_ids = [
                edited.add_video(videos[0], 0),
                edited.add_video(videos[1], 1),
            ];
            (edited, clip_ids)
        };
        let (mut with_face, [first_clip_id, second_clip_id]) = edit_with(&face);
        let (mut without_face, [_, faceless_second_clip_id]) = edit_with(&faceless);
        let mut face_pixels_during = |with_face: &mut EditedProject, style, preference| {
            wait_for_a_turn_on_the_gpu();
            with_face.set_entry_transition(second_clip_id, style, 600);
            without_face.set_entry_transition(faceless_second_clip_id, style, 600);
            let picture_of = |edited: &EditedProject| {
                timeline_pictures_at(
                    edited.session.project(),
                    &test_media_backend(),
                    preference,
                    &[Timestamp::from_milliseconds(milliseconds)],
                )
                .unwrap()
                .remove(0)
            };
            differing_pixel_count(&picture_of(with_face), &picture_of(&without_face))
        };
        // Without the blur, the test does see the face.
        let seen = face_pixels_during(
            &mut with_face,
            TransitionStyle::Fade,
            RendererPreference::CpuOnly,
        );
        assert!(seen > 1_000, "only {seen} pixels of the face are seen");
        let face_clip_id = if face_leaves {
            first_clip_id
        } else {
            second_clip_id
        };
        with_face
            .session
            .execute(AddEffect::new(face_clip_id, blur_over_the_face()))
            .unwrap();
        let on_the_cpu = TransitionKind::ALL
            .iter()
            .map(|&kind| (kind, RendererPreference::CpuOnly));
        let on_the_gpu = [TransitionKind::WhipPan, TransitionKind::Shrink]
            .map(|kind| (kind, RendererPreference::GpuIfAvailable));
        for (kind, preference) in on_the_cpu.chain(on_the_gpu) {
            let style = TransitionStyle::of_kind(kind, None);
            let seen = face_pixels_during(&mut with_face, style, preference);
            assert_eq!(
                seen, 0,
                "{style:?}, {preference:?}, the face leaves: {face_leaves}"
            );
        }
    }
}

#[test]
fn a_typed_on_title_shows_its_first_letters_first() {
    let directory = tempfile::tempdir().unwrap();
    let mut edited = EditedProject::new();
    let title_clip_id = edited
        .session
        .execute(AddClip::text(
            edited.track_id,
            "KADR",
            TimeSpan::from_whole_seconds(2),
            Timestamp::ZERO,
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    edited
        .session
        .execute(SetTextAnimation::new(
            title_clip_id,
            ClipEdge::Start,
            Some(TextAnimation {
                style: TextAnimationStyle::TypeOn,
                duration: TimeSpan::from_whole_seconds(1),
            }),
        ))
        .unwrap();
    let output = export(
        edited.session.project(),
        directory.path(),
        RendererPreference::GpuIfAvailable,
    );

    let backend = test_media_backend();
    let mut source = backend.open_video_source(&output).unwrap();
    let mut bright_columns_at = |milliseconds| {
        let frame = source
            .frame_at(Timestamp::from_milliseconds(milliseconds))
            .unwrap();
        let VideoFrame::Yuv420(picture) = frame.as_ref() else {
            panic!("decoded videos are YUV");
        };
        let is_bright_column = |column: u32| {
            (0..HEIGHT).any(|row| picture.y_plane()[(row * WIDTH + column) as usize] > 128)
        };
        let bright: Vec<u32> = (0..WIDTH)
            .filter(|&column| is_bright_column(column))
            .collect();
        bright.first().copied().zip(bright.last().copied())
    };
    let (whole_left, whole_right) = bright_columns_at(1_500).expect("the whole title");
    // Halfway through typing "KADR": "KA" only, starting where the title starts.
    let (half_left, half_right) = bright_columns_at(500).expect("the first letters");
    assert!(
        half_left.abs_diff(whole_left) <= 2,
        "{half_left} vs {whole_left}"
    );
    let whole_width = whole_right - whole_left;
    assert!(
        half_right < whole_left + whole_width * 6 / 10,
        "{half_right}: more than half the title is shown ({whole_left}–{whole_right})"
    );
    assert!(
        bright_columns_at(0).is_none(),
        "nothing is typed yet at the start"
    );
}

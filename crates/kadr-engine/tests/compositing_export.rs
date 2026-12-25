//! Picture features in exports (phase 8o), on both renderers: a landscape clip
//! in a vertical project fills the canvas with its blurred copy or a colour, a
//! clip dissolving in brings its fill along without showing it through itself,
//! a chroma key lets the track below show, and blend modes mix with it.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use image::{Rgba, RgbaImage};
use kadr_core::color::Color;
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, SetClipBackgroundFill,
    SetClipBlendMode, SetClipTransition, TrackPosition,
};
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::effect::{ChromaKey, ColorAdjustment, EffectKind};
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_core::transition::{Transition, TransitionStyle};
use kadr_engine::{ExportCancellation, ExportRequest, RendererPreference, export_project};
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, MediaBackend, VideoCodec, VideoEncoderPreference,
    VideoFrame, VideoQuality,
};

mod support;
use support::test_media_backend;

/// A vertical canvas.
const CANVAS_WIDTH: u32 = 180;
const CANVAS_HEIGHT: u32 = 320;
/// The landscape clips' size: shown fitted, they cover rows 109 to 211.
const LANDSCAPE_WIDTH: u32 = 320;
const LANDSCAPE_HEIGHT: u32 = 180;

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN_SCREEN: [u8; 3] = [0, 177, 64];
const GREY: [u8; 3] = [128, 128, 128];
/// Encoding and the YUV round trip move colours by a few levels.
const COLOUR_TOLERANCE: u8 = 24;

/// Makes the tests of this file render one at a time (see `gpu_matches_cpu.rs`):
/// software GPUs crash now and then when several tests render at once.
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

/// A one-second video of `width` × `height` entirely of `color`.
fn solid_colour_video(directory: &Path, name: &str, size: (u32, u32), color: [u8; 3]) -> PathBuf {
    let (width, height) = size;
    let path = directory.join(name);
    let backend = test_media_backend();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.clone(),
            width_in_pixels: width,
            height_in_pixels: height,
            frame_rate: FrameRate::FPS_25,
            audio_sample_rate_in_hertz: 48_000,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
        })
        .unwrap();
    let [red, green, blue] = color;
    let picture = VideoFrame::Rgba(RgbaImage::from_pixel(
        width,
        height,
        Rgba([red, green, blue, 255]),
    ));
    for _ in 0..25 {
        sink.write_video_frame(&picture).unwrap();
    }
    sink.finish().unwrap();
    path
}

/// A vertical black project being edited.
struct EditedProject {
    session: EditSession,
}

impl EditedProject {
    fn new() -> Self {
        let settings = ProjectSettings {
            canvas_size: PictureSize {
                width_in_pixels: CANVAS_WIDTH,
                height_in_pixels: CANVAS_HEIGHT,
            },
            ..ProjectSettings::landscape_1080p()
        };
        Self {
            session: EditSession::new(Project::new(settings)).unwrap(),
        }
    }

    /// A new video track above the others.
    fn add_track(&mut self) -> TrackId {
        self.session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap()
    }

    /// Places the whole of a one-second `video` on `track_id` at `start_second`.
    fn add_video(&mut self, track_id: TrackId, video: &Path, start_second: u64) -> ClipId {
        let backend = test_media_backend();
        let media_id = self
            .session
            .execute(ImportMedia::new(backend.probe(video).unwrap()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        self.session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(1),
                Timestamp::from_whole_seconds(start_second),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap()
    }

    fn set_fill(&mut self, clip_id: ClipId, fill: BackgroundFill) {
        self.session
            .execute(SetClipBackgroundFill::new(clip_id, Some(fill)))
            .unwrap();
    }

    /// Exports the project and returns the colour of the pixels at `points`
    /// at each of the given moments.
    fn export_and_read(
        &self,
        directory: &Path,
        renderer_preference: RendererPreference,
        moments_in_milliseconds: &[u64],
        points: &[(u32, u32)],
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
                points
                    .iter()
                    .map(|&(x, y)| {
                        let pixel = picture.get_pixel(x, y);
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
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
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

const RENDERERS: [RendererPreference; 2] = [
    RendererPreference::CpuOnly,
    RendererPreference::GpuIfAvailable,
];

/// Above the landscape clip, in the middle of it, below it.
const ABOVE: (u32, u32) = (CANVAS_WIDTH / 2, 30);
const MIDDLE: (u32, u32) = (CANVAS_WIDTH / 2, CANVAS_HEIGHT / 2);
const BELOW: (u32, u32) = (CANVAS_WIDTH / 2, CANVAS_HEIGHT - 30);

#[test]
fn a_landscape_clip_in_a_vertical_project_fills_the_canvas() {
    let directory = tempfile::tempdir().unwrap();
    let blue = solid_colour_video(
        directory.path(),
        "blue.mp4",
        (LANDSCAPE_WIDTH, LANDSCAPE_HEIGHT),
        BLUE,
    );
    let mut edited = EditedProject::new();
    let track_id = edited.add_track();
    let clip_id = edited.add_video(track_id, &blue, 0);
    for renderer_preference in RENDERERS {
        let colours = edited.export_and_read(
            directory.path(),
            renderer_preference,
            &[500],
            &[ABOVE, MIDDLE],
        );
        assert_colour_close(colours[0][0], [0, 0, 0], "no fill: the background");
        assert_colour_close(colours[0][1], BLUE, "no fill: the clip");
    }

    // A blurred copy of a single colour is that colour, everywhere.
    edited.set_fill(clip_id, BackgroundFill::BlurredCopy { blur_strength: 0.6 });
    for renderer_preference in RENDERERS {
        let colours = edited.export_and_read(
            directory.path(),
            renderer_preference,
            &[500],
            &[ABOVE, MIDDLE, BELOW],
        );
        for (found, place) in colours[0].iter().zip(["above", "middle", "below"]) {
            assert_colour_close(
                *found,
                BLUE,
                &format!("blurred copy, {renderer_preference:?}, {place}"),
            );
        }
    }

    // A colour fill is drawn as chosen, even when the clip is graded: the
    // clip one stop darker, its red fill still red.
    edited.set_fill(
        clip_id,
        BackgroundFill::Color {
            color: Color::from_rgb(255, 0, 0),
        },
    );
    edited
        .session
        .execute(AddEffect::new(
            clip_id,
            EffectKind::ColorAdjustment(ColorAdjustment {
                exposure_in_stops: -1.0,
                ..ColorAdjustment::NEUTRAL
            }),
        ))
        .unwrap();
    for renderer_preference in RENDERERS {
        let colours = edited.export_and_read(
            directory.path(),
            renderer_preference,
            &[500],
            &[ABOVE, MIDDLE, BELOW],
        );
        assert_colour_close(colours[0][0], RED, "colour fill above");
        assert_colour_close(
            colours[0][1],
            [0, 0, 128],
            "the darkened clip over its fill",
        );
        assert_colour_close(colours[0][2], RED, "colour fill below");
    }
}

#[test]
fn a_clip_dissolving_in_brings_its_fill_without_showing_it_through_itself() {
    let directory = tempfile::tempdir().unwrap();
    let red = solid_colour_video(
        directory.path(),
        "red.mp4",
        (CANVAS_WIDTH, CANVAS_HEIGHT),
        RED,
    );
    let blue = solid_colour_video(
        directory.path(),
        "blue.mp4",
        (LANDSCAPE_WIDTH, LANDSCAPE_HEIGHT),
        BLUE,
    );
    let mut edited = EditedProject::new();
    let track_id = edited.add_track();
    edited.add_video(track_id, &red, 0);
    let blue_clip_id = edited.add_video(track_id, &blue, 1);
    edited.set_fill(
        blue_clip_id,
        BackgroundFill::BlurredCopy { blur_strength: 0.5 },
    );
    edited
        .session
        .execute(SetClipTransition::new(
            blue_clip_id,
            ClipEdge::Start,
            Some(Transition {
                style: TransitionStyle::Fade,
                duration: TimeSpan::from_milliseconds(600),
            }),
        ))
        .unwrap();

    for renderer_preference in RENDERERS {
        let colours = edited.export_and_read(
            directory.path(),
            renderer_preference,
            &[1_300, 1_700],
            &[ABOVE, MIDDLE],
        );
        // Halfway, the fill and the clip both half cover the red clip: the
        // same mix everywhere. Drawn under the clip, the fill would make the
        // middle bluer ([64, 0, 191]).
        let halfway = [128, 0, 128];
        assert_colour_close(colours[0][0], halfway, "halfway, above the clip");
        assert_colour_close(colours[0][1], halfway, "halfway, in the clip");
        assert_colour_close(colours[1][0], BLUE, "after the dissolve, above the clip");
        assert_colour_close(colours[1][1], BLUE, "after the dissolve, in the clip");
    }
}

#[test]
fn a_keyed_green_screen_shows_the_track_below() {
    let directory = tempfile::tempdir().unwrap();
    let red = solid_colour_video(
        directory.path(),
        "red.mp4",
        (CANVAS_WIDTH, CANVAS_HEIGHT),
        RED,
    );
    let screen = solid_colour_video(
        directory.path(),
        "screen.mp4",
        (CANVAS_WIDTH, CANVAS_HEIGHT),
        GREEN_SCREEN,
    );
    let mut edited = EditedProject::new();
    let background_track = edited.add_track();
    edited.add_video(background_track, &red, 0);
    let screen_track = edited.add_track();
    let screen_clip = edited.add_video(screen_track, &screen, 0);
    let [red_level, green_level, blue_level] = GREEN_SCREEN;
    edited
        .session
        .execute(AddEffect::new(
            screen_clip,
            EffectKind::ChromaKey(ChromaKey::for_color(Color::from_rgb(
                red_level,
                green_level,
                blue_level,
            ))),
        ))
        .unwrap();
    for renderer_preference in RENDERERS {
        let colours =
            edited.export_and_read(directory.path(), renderer_preference, &[500], &[MIDDLE]);
        assert_colour_close(colours[0][0], RED, &format!("{renderer_preference:?}"));
    }
}

#[test]
fn blend_modes_mix_a_clip_with_the_track_below() {
    let directory = tempfile::tempdir().unwrap();
    let red = solid_colour_video(
        directory.path(),
        "red.mp4",
        (CANVAS_WIDTH, CANVAS_HEIGHT),
        RED,
    );
    let grey = solid_colour_video(
        directory.path(),
        "grey.mp4",
        (CANVAS_WIDTH, CANVAS_HEIGHT),
        GREY,
    );
    let mut edited = EditedProject::new();
    let background_track = edited.add_track();
    edited.add_video(background_track, &red, 0);
    let top_track = edited.add_track();
    let grey_clip = edited.add_video(top_track, &grey, 0);
    for (blend_mode, expected) in [
        (BlendMode::Multiply, [128, 0, 0]),
        (BlendMode::Screen, [255, 128, 128]),
        (BlendMode::Difference, [127, 128, 128]),
    ] {
        edited
            .session
            .execute(SetClipBlendMode::new(grey_clip, blend_mode))
            .unwrap();
        for renderer_preference in RENDERERS {
            let colours =
                edited.export_and_read(directory.path(), renderer_preference, &[500], &[MIDDLE]);
            assert_colour_close(
                colours[0][0],
                expected,
                &format!("{blend_mode}, {renderer_preference:?}"),
            );
        }
    }
}

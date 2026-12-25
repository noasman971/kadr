//! The GPU renderer must draw the same pictures as the CPU reference renderer.
//!
//! Without a usable GPU these tests are skipped, unless the environment variable
//! `KADR_REQUIRE_GPU` is `1` (as in continuous integration, which uses a software
//! adapter), in which case a missing GPU is a failure.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use image::{Rgba, RgbaImage};
use kadr_core::clip::{CropInsets, TextStyle};
use kadr_core::color::Color;
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::effect::{ChromaKey, ColorAdjustment, Sharpen, Vignette};
use kadr_core::media_asset::PictureSize;
use kadr_core::text_animation::{TextAnimationMoment, TextAnimationStyle};
use kadr_core::transition::{EdgePhase, SlideDirection, TransitionStyle, ZoomDirection};
use kadr_media::{VideoFrame, YuvColorSpace, YuvMatrix, YuvPicture, YuvRange};
use kadr_render::{
    BackgroundFillPicture, CanvasDescription, ColorLookupTable, CombinedMoment, CoveringWindow,
    CpuRenderer, FrameRenderer, GpuRenderer, LayerColorLut, LayerMotion, LayerPlacement,
    LayerSizing, LayerTransition, LookupTableShape, PictureEffects, PictureFlip, SourceCorrection,
    TextRasterizer, TransitionRole, VisualLayer, background_fill_layer, text_animation_frame,
    transition_motion,
};

/// Makes the tests of this file render one at a time: the calling test waits for
/// its turn, and keeps it until its thread ends.
///
/// Software GPUs (WARP on Windows, lavapipe on Linux) crash now and then when
/// several tests render at once (an access violation on the owner's computers,
/// a segmentation fault on CI's Linux, more often as tests were added). Real
/// GPUs never did, but taking turns costs them next to nothing.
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

/// The GPU renderer, or `None` (test skipped) when there is no GPU and it is not required.
fn gpu_renderer() -> Option<GpuRenderer> {
    wait_for_a_turn_on_the_gpu();
    match GpuRenderer::new() {
        Ok(renderer) => Some(renderer),
        Err(error) if std::env::var("KADR_REQUIRE_GPU").is_ok_and(|value| value == "1") => {
            panic!("a GPU is required but none works: {error}")
        }
        Err(error) => {
            eprintln!("skipped: {error}");
            None
        }
    }
}

fn canvas(width_in_pixels: u32, height_in_pixels: u32) -> CanvasDescription {
    CanvasDescription {
        size: PictureSize {
            width_in_pixels,
            height_in_pixels,
        },
        background: Color::from_rgb(20, 40, 60),
    }
}

/// A video-like picture: smooth colour gradients plus a sharp white square.
fn gradient_video_picture(width: u32, height: u32, color_space: YuvColorSpace) -> Arc<VideoFrame> {
    let image = RgbaImage::from_fn(width, height, |x, y| {
        let inside_square =
            (width / 3..width / 2).contains(&x) && (height / 3..height / 2).contains(&y);
        if inside_square {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([(x * 255 / width) as u8, (y * 255 / height) as u8, 128, 255])
        }
    });
    Arc::new(VideoFrame::Yuv420(YuvPicture::from_rgba(
        &image,
        color_space,
    )))
}

/// A semi-transparent logo-like picture: an orange disc on a transparent background.
fn transparent_logo(size: u32) -> Arc<VideoFrame> {
    let center = size as f32 / 2.0;
    Arc::new(VideoFrame::Rgba(RgbaImage::from_fn(size, size, |x, y| {
        let distance =
            ((x as f32 + 0.5 - center).powi(2) + (y as f32 + 0.5 - center).powi(2)).sqrt();
        if distance < center * 0.8 {
            Rgba([255, 140, 0, 220])
        } else {
            Rgba([0, 0, 0, 0])
        }
    })))
}

/// Differences between two YUV pictures, plane by plane.
struct PlaneDifference {
    mean: f64,
    share_above_ten: f64,
}

fn compare_planes(first: &[u8], second: &[u8]) -> PlaneDifference {
    assert_eq!(first.len(), second.len());
    let differences: Vec<u8> = first
        .iter()
        .zip(second)
        .map(|(a, b)| a.abs_diff(*b))
        .collect();
    let total: u64 = differences
        .iter()
        .map(|&difference| u64::from(difference))
        .sum();
    let above_ten = differences
        .iter()
        .filter(|&&difference| difference > 10)
        .count();
    PlaneDifference {
        mean: total as f64 / differences.len() as f64,
        share_above_ten: above_ten as f64 / differences.len() as f64,
    }
}

/// Renders the same scene on both renderers and checks they agree.
///
/// Small differences are expected: the GPU interpolates the colour planes of
/// YUV pictures smoothly where the CPU reuses each 2×2 block's colour, and the
/// edges of rotated layers may round differently.
fn assert_gpu_matches_cpu(
    scene_name: &str,
    canvas: &CanvasDescription,
    layers: &[VisualLayer<'_>],
) {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    assert_renderers_agree(&mut gpu_renderer, scene_name, canvas, layers);
}

/// [`assert_gpu_matches_cpu`] with a renderer already made: several scenes
/// in one test compile the shaders once.
fn assert_renderers_agree(
    gpu_renderer: &mut GpuRenderer,
    scene_name: &str,
    canvas: &CanvasDescription,
    layers: &[VisualLayer<'_>],
) {
    assert_renderers_agree_on_transitions(gpu_renderer, scene_name, canvas, layers, &[]);
}

/// [`assert_renderers_agree`], some of the layers being combined by
/// `transitions`.
fn assert_renderers_agree_on_transitions(
    gpu_renderer: &mut GpuRenderer,
    scene_name: &str,
    canvas: &CanvasDescription,
    layers: &[VisualLayer<'_>],
    transitions: &[LayerTransition],
) {
    let cpu_frame = CpuRenderer
        .render_frame_with_transitions(canvas, layers, transitions)
        .unwrap();
    let gpu_frame = gpu_renderer
        .render_frame_with_transitions(canvas, layers, transitions)
        .unwrap();
    let (VideoFrame::Yuv420(cpu_picture), VideoFrame::Yuv420(gpu_picture)) =
        (&cpu_frame, &gpu_frame)
    else {
        panic!("both renderers must return YUV");
    };
    assert_eq!(gpu_picture.color_space(), YuvColorSpace::BT709_LIMITED);
    for (plane_name, cpu_plane, gpu_plane) in [
        ("Y", cpu_picture.y_plane(), gpu_picture.y_plane()),
        ("U", cpu_picture.u_plane(), gpu_picture.u_plane()),
        ("V", cpu_picture.v_plane(), gpu_picture.v_plane()),
    ] {
        let difference = compare_planes(cpu_plane, gpu_plane);
        assert!(
            difference.mean < 1.5 && difference.share_above_ten < 0.02,
            "{scene_name}, plane {plane_name} ({}): mean difference {:.2}, {:.2} % of values off by more than 10",
            gpu_renderer.description(),
            difference.mean,
            difference.share_above_ten * 100.0
        );
    }
}

#[test]
fn a_scaled_video_matches() {
    let video = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let layers = [VisualLayer {
        picture: &video,
        placement: LayerPlacement::FITTED,
        color_adjustments: &[],
        picture_effects: PictureEffects::NONE,
        covered_by: None,
        color_lut: None,
    }];
    assert_gpu_matches_cpu("scaled video", &canvas(640, 360), &layers);
}

#[test]
fn a_standard_definition_full_range_video_matches() {
    let full_range_bt601 = YuvColorSpace {
        matrix: YuvMatrix::Bt601,
        range: YuvRange::Full,
    };
    let video = gradient_video_picture(240, 180, full_range_bt601);
    let layers = [VisualLayer {
        picture: &video,
        placement: LayerPlacement::FITTED,
        color_adjustments: &[],
        picture_effects: PictureEffects::NONE,
        covered_by: None,
        color_lut: None,
    }];
    assert_gpu_matches_cpu("BT.601 full range video", &canvas(320, 240), &layers);
}

#[test]
fn a_rotated_cropped_semi_transparent_stack_matches() {
    let video = gradient_video_picture(320, 240, YuvColorSpace::BT709_LIMITED);
    let logo = transparent_logo(64);
    let layers = [
        VisualLayer {
            picture: &video,
            placement: LayerPlacement {
                crop: CropInsets {
                    left_fraction: 0.1,
                    top_fraction: 0.05,
                    right_fraction: 0.2,
                    bottom_fraction: 0.0,
                },
                rotation_in_degrees: 12.0,
                scale_factor: 0.9,
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
        VisualLayer {
            picture: &logo,
            placement: LayerPlacement {
                scale_factor: 0.3,
                offset_x_in_pixels: 90.0,
                offset_y_in_pixels: -60.0,
                rotation_in_degrees: -30.0,
                opacity: 0.7,
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
    ];
    assert_gpu_matches_cpu("rotated stack", &canvas(400, 300), &layers);
}

#[test]
fn mirrored_layers_match() {
    let video = gradient_video_picture(320, 240, YuvColorSpace::BT709_LIMITED);
    let canvas_sized_video = gradient_video_picture(400, 300, YuvColorSpace::BT709_LIMITED);
    let logo = transparent_logo(64);
    let flip = |horizontally, vertically| PictureFlip {
        horizontally,
        vertically,
    };
    let layers = [
        // Canvas-sized and mirrored: never copied as it is.
        VisualLayer {
            picture: &canvas_sized_video,
            placement: LayerPlacement {
                flip: flip(true, false),
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            color_lut: None,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
        },
        VisualLayer {
            picture: &video,
            placement: LayerPlacement {
                crop: CropInsets {
                    left_fraction: 0.3,
                    top_fraction: 0.05,
                    right_fraction: 0.0,
                    bottom_fraction: 0.1,
                },
                rotation_in_degrees: 12.0,
                scale_factor: 0.6,
                offset_x_in_pixels: -40.0,
                flip: flip(true, true),
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            color_lut: None,
            picture_effects: PictureEffects {
                sharpen: Some(Sharpen { amount: 0.5 }),
                vignette: Some(Vignette {
                    amount: 0.6,
                    softness: 0.5,
                }),
                ..PictureEffects::NONE
            },
            covered_by: None,
        },
        VisualLayer {
            picture: &logo,
            placement: LayerPlacement {
                scale_factor: 0.3,
                offset_x_in_pixels: 90.0,
                offset_y_in_pixels: -60.0,
                rotation_in_degrees: -30.0,
                flip: flip(false, true),
                opacity: 0.7,
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            color_lut: None,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
        },
    ];
    assert_gpu_matches_cpu("mirrored stack", &canvas(400, 300), &layers);

    // And the GPU really mirrors: the white square, in the left half of the
    // picture, is drawn in the right half.
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let mirrored_alone = [layers[0]];
    let VideoFrame::Yuv420(picture) = gpu_renderer
        .render_frame(&canvas(400, 300), &mirrored_alone)
        .unwrap()
    else {
        panic!("expected YUV");
    };
    let luma_at = |x: usize, y: usize| picture.y_plane()[y * picture.width() as usize + x];
    // The square covers columns 133–199 of the picture: 200–266 once mirrored.
    assert!(luma_at(233, 120) > 200, "{}", luma_at(233, 120));
    assert!(luma_at(166, 120) < 200, "{}", luma_at(166, 120));
}

#[test]
fn an_empty_canvas_is_the_background_colour() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let frame = gpu_renderer.render_frame(&canvas(64, 32), &[]).unwrap();
    let expected = YuvPicture::from_rgba(
        &RgbaImage::from_pixel(64, 32, Rgba([20, 40, 60, 255])),
        YuvColorSpace::BT709_LIMITED,
    );
    let VideoFrame::Yuv420(picture) = frame else {
        panic!("expected YUV");
    };
    for (rendered, reference) in [
        (picture.y_plane(), expected.y_plane()),
        (picture.u_plane(), expected.u_plane()),
        (picture.v_plane(), expected.v_plane()),
    ] {
        assert!(
            rendered
                .iter()
                .zip(reference)
                .all(|(a, b)| a.abs_diff(*b) <= 1)
        );
    }
}

#[test]
fn colour_adjusted_layers_match() {
    let video = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let logo = transparent_logo(64);
    let warm_and_punchy = [ColorAdjustment {
        exposure_in_stops: 0.4,
        contrast_multiplier: 1.3,
        saturation_multiplier: 1.5,
        temperature_shift: 0.4,
        ..ColorAdjustment::NEUTRAL
    }];
    let black_and_white = [
        ColorAdjustment {
            saturation_multiplier: 0.0,
            ..ColorAdjustment::NEUTRAL
        },
        ColorAdjustment {
            exposure_in_stops: -0.5,
            ..ColorAdjustment::NEUTRAL
        },
    ];
    let layers = [
        VisualLayer {
            picture: &video,
            placement: LayerPlacement::FITTED,
            color_adjustments: &warm_and_punchy,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
        VisualLayer {
            picture: &logo,
            placement: LayerPlacement {
                scale_factor: 0.4,
                ..LayerPlacement::FITTED
            },
            color_adjustments: &black_and_white,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
    ];
    assert_gpu_matches_cpu("colour adjustments", &canvas(320, 180), &layers);
}

/// A moderate 3D look of `size`: warmer highlights, cooler shadows, a little
/// more contrast. Moderate on purpose: a steep LUT would magnify the known
/// chroma differences between the renderers (see `assert_gpu_matches_cpu`).
fn warm_look(size: usize) -> ColorLookupTable {
    let last = (size - 1) as f32;
    let entries = (0..size * size * size)
        .map(|index| {
            let red = (index % size) as f32 / last;
            let green = (index / size % size) as f32 / last;
            let blue = (index / (size * size)) as f32 / last;
            let brightness = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
            let contrast = |channel: f32| (channel - 0.5) * 1.15 + 0.5;
            [
                contrast(red) + 0.06 * brightness,
                contrast(green),
                contrast(blue) + 0.06 * (1.0 - brightness) - 0.03,
            ]
        })
        .collect();
    ColorLookupTable::from_entries(LookupTableShape::ThreeDimensional, size, entries).unwrap()
}

/// A 1D look: a soft S-curve on every channel.
fn s_curve(size: usize) -> ColorLookupTable {
    let entries = (0..size)
        .map(|index| {
            let value = index as f32 / (size - 1) as f32;
            let curved = value * value * (3.0 - 2.0 * value);
            [0.5 * value + 0.5 * curved; 3]
        })
        .collect();
    ColorLookupTable::from_entries(LookupTableShape::OneDimensional, size, entries).unwrap()
}

#[test]
fn colour_lut_layers_match() {
    let video = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let logo = transparent_logo(64);
    let look = warm_look(17);
    let curve = s_curve(300);
    let adjustment = [ColorAdjustment {
        exposure_in_stops: 0.2,
        ..ColorAdjustment::NEUTRAL
    }];
    let layers = [
        VisualLayer {
            picture: &video,
            placement: LayerPlacement::FITTED,
            color_adjustments: &adjustment,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: Some(LayerColorLut {
                table: &look,
                strength_fraction: 0.7,
            }),
        },
        VisualLayer {
            picture: &logo,
            placement: LayerPlacement {
                scale_factor: 0.4,
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: Some(LayerColorLut {
                table: &curve,
                strength_fraction: 1.0,
            }),
        },
    ];
    assert_gpu_matches_cpu("colour LUTs", &canvas(640, 360), &layers);
}

/// A small RGBA picture whose colours change smoothly in every direction.
fn small_rgba_gradient() -> Arc<VideoFrame> {
    Arc::new(VideoFrame::Rgba(RgbaImage::from_fn(64, 32, |x, y| {
        Rgba([(x * 4) as u8, (y * 8) as u8, (255 - x * 4) as u8, 255])
    })))
}

/// A 3D LUT swapping red and blue: an axis mix-up would show at once.
fn red_and_blue_swapped() -> ColorLookupTable {
    let size = 9;
    let last = (size - 1) as f32;
    let entries = (0..size * size * size)
        .map(|index| {
            let red = (index % size) as f32 / last;
            let green = (index / size % size) as f32 / last;
            let blue = (index / (size * size)) as f32 / last;
            [blue, green * 0.9, red]
        })
        .collect();
    ColorLookupTable::from_entries(LookupTableShape::ThreeDimensional, size, entries).unwrap()
}

/// The largest difference between the renderers' Y, U and V values for the
/// same scene.
fn largest_difference_between_renderers(
    gpu_renderer: &mut GpuRenderer,
    canvas: &CanvasDescription,
    layers: &[VisualLayer<'_>],
) -> u8 {
    let cpu_frame = CpuRenderer.render_frame(canvas, layers).unwrap();
    let gpu_frame = gpu_renderer.render_frame(canvas, layers).unwrap();
    let (VideoFrame::Yuv420(cpu_picture), VideoFrame::Yuv420(gpu_picture)) =
        (&cpu_frame, &gpu_frame)
    else {
        panic!("both renderers must return YUV");
    };
    cpu_picture
        .y_plane()
        .iter()
        .zip(gpu_picture.y_plane())
        .chain(cpu_picture.u_plane().iter().zip(gpu_picture.u_plane()))
        .chain(cpu_picture.v_plane().iter().zip(gpu_picture.v_plane()))
        .map(|(cpu, gpu)| cpu.abs_diff(*gpu))
        .max()
        .unwrap()
}

/// An RGBA picture of the canvas size is read texel for texel by both
/// renderers, so their colours only differ by rounding: this checks the
/// shader's interpolation and the order of the table's axes closely.
#[test]
fn a_colour_lut_gives_the_same_colours_on_both_renderers() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let gradient = small_rgba_gradient();
    for (name, table) in [("3D", &red_and_blue_swapped()), ("1D", &s_curve(40))] {
        let layers = [VisualLayer {
            picture: &gradient,
            placement: LayerPlacement::FITTED,
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: Some(LayerColorLut {
                table,
                strength_fraction: 0.8,
            }),
        }];
        let largest_difference =
            largest_difference_between_renderers(&mut gpu_renderer, &canvas(64, 32), &layers);
        assert!(
            largest_difference <= 2,
            "{name} LUT: values differ by up to {largest_difference}"
        );
    }
}

/// The GPU keeps uploaded tables between frames: a different table on the same
/// layer must not reuse the previous one.
#[test]
fn a_new_colour_lut_on_the_next_frame_replaces_the_previous_one() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let video = gradient_video_picture(160, 90, YuvColorSpace::BT709_LIMITED);
    let (first_look, second_look) = (warm_look(5), s_curve(16));
    let canvas = canvas(320, 180);
    for look in [&first_look, &second_look, &first_look] {
        let layers = [VisualLayer {
            picture: &video,
            placement: LayerPlacement::FITTED,
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: Some(LayerColorLut {
                table: look,
                strength_fraction: 1.0,
            }),
        }];
        let cpu_frame = CpuRenderer.render_frame(&canvas, &layers).unwrap();
        let gpu_frame = gpu_renderer.render_frame(&canvas, &layers).unwrap();
        let (VideoFrame::Yuv420(cpu_picture), VideoFrame::Yuv420(gpu_picture)) =
            (&cpu_frame, &gpu_frame)
        else {
            panic!("both renderers must return YUV");
        };
        let difference = compare_planes(cpu_picture.y_plane(), gpu_picture.y_plane());
        assert!(
            difference.mean < 1.5,
            "mean difference {:.2}",
            difference.mean
        );
    }
}

/// The GPU keeps a picture shown by several frames in a row: each frame must be
/// the one of a renderer that has drawn nothing yet, to the byte.
#[test]
fn a_picture_kept_from_the_frame_before_changes_nothing() {
    let Some(mut renderer) = gpu_renderer() else {
        return;
    };
    let video = gradient_video_picture(160, 90, YuvColorSpace::BT709_LIMITED);
    let next_video = checkerboard_video_picture(160, 90);
    let logo = transparent_logo(60);
    let canvas = canvas(320, 180);
    let mut previous_frame = None;
    let stacks: [&[&Arc<VideoFrame>]; 7] = [
        &[&video, &logo],
        &[&video, &logo],
        &[&next_video, &logo],
        &[&logo, &next_video],
        &[&next_video],
        &[],
        &[&next_video, &logo],
    ];
    for (frame_index, pictures) in stacks.into_iter().enumerate() {
        // The layers move while their pictures stay.
        let placement = LayerPlacement {
            offset_x_in_pixels: 12.5 * frame_index as f32,
            ..LayerPlacement::FITTED
        };
        let layers: Vec<_> = pictures
            .iter()
            .map(|picture| VisualLayer {
                picture,
                placement,
                color_adjustments: &[],
                color_lut: None,
                picture_effects: PictureEffects::NONE,
                covered_by: None,
            })
            .collect();
        let frame = renderer.render_frame(&canvas, &layers).unwrap();
        let expected = GpuRenderer::new()
            .unwrap()
            .render_frame(&canvas, &layers)
            .unwrap();
        assert!(frame == expected, "frame {frame_index}");
        assert!(previous_frame.as_ref() != Some(&frame));
        previous_frame = Some(frame);
    }
}

/// Frames started before the ones before them are finished, on canvases of
/// several sizes, some of them never finished: each must be the one of a renderer
/// that draws nothing else, to the byte.
#[test]
fn several_frames_on_their_way_do_not_mix() {
    let Some(mut renderer) = gpu_renderer() else {
        return;
    };
    let videos = [
        gradient_video_picture(160, 90, YuvColorSpace::BT709_LIMITED),
        checkerboard_video_picture(160, 90),
        checkerboard_video_picture(320, 180),
    ];
    let logo = transparent_logo(60);
    let mut on_their_way = Vec::new();
    for frame_index in 0..18 {
        let canvas = if frame_index % 7 < 5 {
            canvas(320, 180)
        } else {
            canvas(180, 320)
        };
        let layer = |picture, offset_x_in_pixels| VisualLayer {
            picture,
            placement: LayerPlacement {
                offset_x_in_pixels,
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            color_lut: None,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
        };
        let layers = [
            layer(&videos[frame_index % 3], 0.0),
            layer(&logo, 5.0 * frame_index as f32),
        ];
        let expected = GpuRenderer::new()
            .unwrap()
            .render_frame(&canvas, &layers)
            .unwrap();
        let started = renderer.start_frame(&canvas, &layers, &[]).unwrap();
        on_their_way.push((frame_index, started, expected));
        if on_their_way.len() == 3 {
            let (index, started, expected) = on_their_way.remove(0);
            if index % 4 == 3 {
                drop(started);
            } else {
                assert!(started.finish().unwrap() == expected, "frame {index}");
            }
        }
    }
}

/// A second, different video picture: a checkerboard of a light warm colour and
/// a dark cool one.
///
/// Its edges are sharp in brightness, which both renderers compare at full
/// resolution, so a misplaced picture shows. They are milder in colour on
/// purpose: at a sharp edge between two very different colours (red and green
/// differ by about 130 in V), the renderers' different sampling of the
/// half-size colour planes (see [`assert_gpu_matches_cpu`]) puts 13 % of the V
/// values more than 10 apart, with the picture simply drawn scaled, no
/// transition at all.
fn checkerboard_video_picture(width: u32, height: u32) -> Arc<VideoFrame> {
    let image = RgbaImage::from_fn(width, height, |x, y| {
        if (x / 20 + y / 20) % 2 == 0 {
            Rgba([226, 212, 194, 255])
        } else {
            Rgba([44, 55, 72, 255])
        }
    });
    Arc::new(VideoFrame::Yuv420(YuvPicture::from_rgba(
        &image,
        YuvColorSpace::BT709_LIMITED,
    )))
}

/// The two layers of a transition from `outgoing` to `incoming`, `progress` of
/// the way through `incoming`'s entry.
fn transition_layers<'picture>(
    outgoing: &'picture Arc<VideoFrame>,
    incoming: &'picture Arc<VideoFrame>,
    style: TransitionStyle,
    progress: f32,
    canvas_size: PictureSize,
) -> [VisualLayer<'picture>; 2] {
    let phase = EdgePhase::Entering { progress };
    let placement_for =
        |role| LayerPlacement::FITTED.moved_by(transition_motion(style, phase, role, canvas_size));
    [
        VisualLayer {
            picture: outgoing,
            placement: placement_for(TransitionRole::TouchingClip),
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
        VisualLayer {
            picture: incoming,
            placement: placement_for(TransitionRole::TransitioningClip),
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
    ]
}

#[test]
fn transitions_between_two_videos_match() {
    let scene_canvas = canvas(320, 180);
    let outgoing = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let incoming = checkerboard_video_picture(256, 144);
    let scenes = [
        ("dissolve", TransitionStyle::Fade, 0.4),
        (
            "push to the left",
            TransitionStyle::Slide {
                direction: SlideDirection::Left,
            },
            0.35,
        ),
        (
            "push upwards",
            TransitionStyle::Slide {
                direction: SlideDirection::Up,
            },
            0.6,
        ),
        (
            "zoom in",
            TransitionStyle::Zoom {
                direction: ZoomDirection::In,
            },
            0.5,
        ),
        (
            "zoom out",
            TransitionStyle::Zoom {
                direction: ZoomDirection::Out,
            },
            0.3,
        ),
    ];
    for (scene_name, style, progress) in scenes {
        let layers = transition_layers(&outgoing, &incoming, style, progress, scene_canvas.size);
        assert_gpu_matches_cpu(scene_name, &scene_canvas, &layers);
    }
}

/// Every style that combines the two pictures: at seven moments in its default
/// direction, at two in the others, which only turn it.
#[test]
fn every_combining_transition_matches() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let scene_canvas = canvas(320, 180);
    let outgoing = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let incoming = checkerboard_video_picture(320, 180);
    let mut compared_count = 0;
    for style in TransitionStyle::all() {
        let is_default = TransitionStyle::with_direction(style.kind(), None) == Some(style);
        let moments: &[f32] = if is_default {
            &[0.0, 0.13, 0.31, 0.5, 0.68, 0.87, 1.0]
        } else {
            &[0.37, 0.71]
        };
        for &progress in moments {
            let Some(moment) = CombinedMoment::new(style, progress) else {
                continue;
            };
            compared_count += 1;
            let layers =
                transition_layers(&outgoing, &incoming, style, progress, scene_canvas.size);
            assert_renderers_agree_on_transitions(
                &mut gpu_renderer,
                &format!("{style:?} at {progress}"),
                &scene_canvas,
                &layers,
                &[LayerTransition {
                    leaving_layers: 0..1,
                    arriving_layers: 1..2,
                    moment,
                    blend_mode: BlendMode::Normal,
                }],
            );
        }
    }
    assert!(compared_count >= 30 * 7);
}

/// Transitions among other layers: over a video, with a semi-transparent
/// turned picture on one side and nothing, or two layers, on the other, in a
/// blend mode, on a tall canvas.
#[test]
fn transitions_among_other_layers_match() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let scene_canvas = canvas(180, 320);
    let below = gradient_video_picture(180, 320, YuvColorSpace::BT709_LIMITED);
    let incoming = checkerboard_video_picture(256, 144);
    let logo = transparent_logo(120);
    let turned = LayerPlacement {
        rotation_in_degrees: 20.0,
        opacity: 0.8,
        ..LayerPlacement::FITTED
    };
    let layers = [
        plain_layer(&below, LayerPlacement::FITTED),
        plain_layer(&logo, turned),
        plain_layer(&incoming, LayerPlacement::FITTED),
        plain_layer(&logo, LayerPlacement::FITTED),
        plain_layer(&logo, turned),
    ];
    let styles = [
        TransitionStyle::DipToBlack,
        TransitionStyle::WhipPan {
            direction: SlideDirection::Down,
        },
        TransitionStyle::Cover {
            direction: SlideDirection::Right,
        },
        TransitionStyle::Shrink,
        TransitionStyle::Glitch,
        TransitionStyle::BlurDissolve,
    ];
    for style in styles {
        for blend_mode in [BlendMode::Normal, BlendMode::Screen, BlendMode::Multiply] {
            for (leaving_layers, arriving_layers) in [(1..2, 2..4), (1..1, 1..3), (2..4, 4..4)] {
                assert_renderers_agree_on_transitions(
                    &mut gpu_renderer,
                    &format!("{style:?}, {blend_mode:?}, {leaving_layers:?}, {arriving_layers:?}"),
                    &scene_canvas,
                    &layers,
                    &[LayerTransition {
                        leaving_layers,
                        arriving_layers,
                        moment: CombinedMoment::new(style, 0.4).unwrap(),
                        blend_mode,
                    }],
                );
            }
        }
    }
    // Two transitions in one frame do not share what they draw.
    let transition = |first_layer: usize, style, blend_mode| LayerTransition {
        leaving_layers: first_layer..first_layer + 1,
        arriving_layers: first_layer + 1..first_layer + 2,
        moment: CombinedMoment::new(style, 0.5).unwrap(),
        blend_mode,
    };
    assert_renderers_agree_on_transitions(
        &mut gpu_renderer,
        "two transitions",
        &scene_canvas,
        &layers,
        &[
            transition(0, TransitionStyle::CircleOpen, BlendMode::Normal),
            transition(2, TransitionStyle::BlurDissolve, BlendMode::Overlay),
        ],
    );
}

/// A title with every effect, partly transparent, scaled and turned: the
/// picture is made on the CPU, and both renderers place it the same way.
#[test]
fn a_styled_title_matches() {
    use kadr_core::text_style::{LetterCase, TextBackground, TextGlow, TextOutline, TextShadow};

    let scene_canvas = canvas(320, 180);
    let background = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let style = TextStyle {
        font_size_in_pixels: 36.0,
        color: Color::from_hex("#FFE14DF0").unwrap(),
        is_bold: true,
        is_italic: true,
        is_underlined: true,
        letter_case: LetterCase::Uppercase,
        letter_spacing_in_pixels: 2.0,
        outline: Some(TextOutline {
            color: Color::from_rgb(26, 26, 26),
            width_in_pixels: 2.5,
        }),
        shadow: Some(TextShadow {
            color: Color::from_hex("#00000099").unwrap(),
            offset_x_in_pixels: 3.0,
            offset_y_in_pixels: 4.0,
            softness_in_pixels: 6.0,
        }),
        glow: Some(TextGlow {
            color: Color::from_rgb(0, 217, 255),
            radius_in_pixels: 10.0,
            strength: 0.7,
        }),
        background: Some(TextBackground {
            color: Color::from_hex("#1E1E1EB3").unwrap(),
            padding_in_pixels: 8.0,
            corner_radius_in_pixels: 6.0,
        }),
        ..TextStyle::default()
    };
    let text_picture = Arc::new(VideoFrame::Rgba(
        TextRasterizer::new().rasterize("Hello Kadr", &style),
    ));
    let layers = [
        VisualLayer {
            picture: &background,
            placement: LayerPlacement::FITTED,
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
        VisualLayer {
            picture: &text_picture,
            placement: LayerPlacement {
                sizing: LayerSizing::NativePixels,
                scale_factor: 1.2,
                rotation_in_degrees: -6.0,
                offset_x_in_pixels: 10.0,
                offset_y_in_pixels: -8.0,
                ..LayerPlacement::FITTED
            },
            color_adjustments: &[],
            picture_effects: PictureEffects::NONE,
            covered_by: None,
            color_lut: None,
        },
    ];
    assert_gpu_matches_cpu("styled title", &scene_canvas, &layers);
}

#[test]
fn an_animated_text_matches() {
    let scene_canvas = canvas(320, 180);
    let background = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let style = TextStyle {
        font_size_in_pixels: 40.0,
        ..TextStyle::default()
    };
    let mut rasterizer = TextRasterizer::new();
    let mut layers_at = |animation, progress| {
        let moment = TextAnimationMoment::Edge {
            style: animation,
            phase: EdgePhase::Entering { progress },
        };
        let (motion, pose) = text_animation_frame(moment, style.font_size_in_pixels);
        let text_picture = Arc::new(VideoFrame::Rgba(rasterizer.rasterize_posed(
            "Hello Kadr",
            &style,
            pose,
        )));
        let placement = LayerPlacement {
            sizing: LayerSizing::NativePixels,
            ..LayerPlacement::FITTED
        }
        .moved_by(motion);
        (text_picture, placement)
    };
    for (scene_name, animation, progress) in [
        ("typed-on text", TextAnimationStyle::TypeOn, 0.55),
        ("popping text", TextAnimationStyle::Pop, 0.7),
        ("spinning text", TextAnimationStyle::SpinIn, 0.4),
        ("rising letters", TextAnimationStyle::RiseByLetter, 0.5),
        (
            "sliding text",
            TextAnimationStyle::Slide {
                direction: SlideDirection::Up,
            },
            0.5,
        ),
    ] {
        let (text_picture, placement) = layers_at(animation, progress);
        let layers = [
            VisualLayer {
                picture: &background,
                placement: LayerPlacement::FITTED,
                color_adjustments: &[],
                picture_effects: PictureEffects::NONE,
                covered_by: None,
                color_lut: None,
            },
            VisualLayer {
                picture: &text_picture,
                placement,
                color_adjustments: &[],
                picture_effects: PictureEffects::NONE,
                covered_by: None,
                color_lut: None,
            },
        ];
        assert_gpu_matches_cpu(scene_name, &scene_canvas, &layers);
    }
}

/// A stabilisation's correction: a shift, a slight turn and an enlargement
/// large enough to keep the picture's edges outside a canvas-sized window.
const SHAKE_CORRECTION: SourceCorrection = SourceCorrection {
    shift_x_in_pixels: 7.3,
    shift_y_in_pixels: -4.1,
    rotation_in_degrees: 0.8,
    scale_factor: 1.06,
};

/// A stabilised video of the canvas size: without the correction it would be
/// passed through, with it both renderers warp it the same way.
#[test]
fn stabilized_video() {
    let video = checkerboard_video_picture(1920, 1080);
    let layers = [VisualLayer {
        picture: &video,
        placement: LayerPlacement {
            source_correction: SHAKE_CORRECTION,
            ..LayerPlacement::FITTED
        },
        color_adjustments: &[],
        picture_effects: PictureEffects::NONE,
        covered_by: None,
        color_lut: None,
    }];
    assert_gpu_matches_cpu("stabilized video", &canvas(1920, 1080), &layers);
}

/// The correction moves the picture inside a cropped, scaled, turned and moved
/// window, far enough to show pixels beyond the crop and to repeat the
/// picture's edge pixels.
#[test]
fn stabilized_cropped_scaled_and_rotated_video() {
    let video = gradient_video_picture(320, 240, YuvColorSpace::BT709_LIMITED);
    let layers = [VisualLayer {
        picture: &video,
        placement: LayerPlacement {
            crop: CropInsets {
                left_fraction: 0.1,
                top_fraction: 0.05,
                right_fraction: 0.2,
                bottom_fraction: 0.0,
            },
            rotation_in_degrees: 12.0,
            scale_factor: 0.9,
            offset_x_in_pixels: 15.0,
            offset_y_in_pixels: -10.0,
            source_correction: SourceCorrection {
                shift_x_in_pixels: -12.5,
                shift_y_in_pixels: 18.0,
                rotation_in_degrees: -2.5,
                scale_factor: 1.04,
            },
            ..LayerPlacement::FITTED
        },
        color_adjustments: &[],
        picture_effects: PictureEffects::NONE,
        covered_by: None,
        color_lut: None,
    }];
    assert_gpu_matches_cpu(
        "stabilized, cropped and turned video",
        &canvas(400, 300),
        &layers,
    );
}

/// A smooth gradient of the canvas size, steadied and graded with a LUT: both
/// renderers interpolate it, so their colours still only differ by rounding.
/// A renderer warping the picture differently from the other (another sign,
/// centre or direction) moves the gradient by several values.
#[test]
fn stabilized_gradient_with_a_lut_matches_strictly() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let gradient = small_rgba_gradient();
    let swapped = red_and_blue_swapped();
    let layers = [VisualLayer {
        picture: &gradient,
        placement: LayerPlacement {
            source_correction: SourceCorrection {
                shift_x_in_pixels: 3.3,
                shift_y_in_pixels: -2.1,
                rotation_in_degrees: 2.0,
                scale_factor: 1.15,
            },
            ..LayerPlacement::FITTED
        },
        color_adjustments: &[],
        picture_effects: PictureEffects::NONE,
        covered_by: None,
        color_lut: Some(LayerColorLut {
            table: &swapped,
            strength_fraction: 0.8,
        }),
    }];
    let largest_difference =
        largest_difference_between_renderers(&mut gpu_renderer, &canvas(64, 32), &layers);
    assert!(
        largest_difference <= 2,
        "values differ by up to {largest_difference}"
    );
}

#[test]
fn subtitles_with_an_outline_or_a_box_match() {
    use kadr_core::subtitle::{SubtitleBackdrop, SubtitleStyle};

    let canvas_size = PictureSize {
        width_in_pixels: 360,
        height_in_pixels: 640,
    };
    let scene_canvas = canvas(360, 640);
    let background = gradient_video_picture(360, 640, YuvColorSpace::BT709_LIMITED);
    let mut rasterizer = TextRasterizer::new();
    for (scene_name, backdrop) in [
        (
            "outlined subtitle",
            SubtitleBackdrop::Outline {
                color: Color::BLACK,
                width_in_pixels: 2.5,
            },
        ),
        (
            "boxed subtitle",
            SubtitleBackdrop::Box {
                color: Color::from_hex("#000000B3").unwrap(),
            },
        ),
    ] {
        let style = SubtitleStyle {
            backdrop,
            is_italic: scene_name == "boxed subtitle",
            letter_spacing_in_pixels: 1.5,
            shadow: Some(kadr_core::text_style::TextShadow::default_for_font_size(
                22.0,
            )),
            glow: (scene_name == "outlined subtitle").then(|| {
                kadr_core::text_style::TextGlow::default_for_font_size(
                    22.0,
                    Color::from_rgb(255, 120, 0),
                )
            }),
            ..SubtitleStyle::for_canvas(canvas_size)
        };
        let drawn = rasterizer.rasterize_subtitle(
            "<i>Hello</i> there,\nthis is <b>Kadr</b>",
            &style,
            canvas_size,
        );
        let subtitle_picture = Arc::new(VideoFrame::Rgba(drawn.picture));
        let layers = [
            VisualLayer {
                picture: &background,
                placement: LayerPlacement::FITTED,
                color_adjustments: &[],
                picture_effects: PictureEffects::NONE,
                covered_by: None,
                color_lut: None,
            },
            VisualLayer {
                picture: &subtitle_picture,
                placement: drawn.placement,
                color_adjustments: &[],
                picture_effects: PictureEffects::NONE,
                covered_by: None,
                color_lut: None,
            },
        ];
        assert_gpu_matches_cpu(scene_name, &scene_canvas, &layers);
    }
}

// ----- Phase 8o: blend modes, chroma key, picture effects, background fill -----

/// A plain layer of `picture` at `placement`, with no colour change.
fn plain_layer<'picture>(
    picture: &'picture Arc<VideoFrame>,
    placement: LayerPlacement,
) -> VisualLayer<'picture> {
    VisualLayer {
        picture,
        placement,
        color_adjustments: &[],
        picture_effects: PictureEffects::NONE,
        covered_by: None,
        color_lut: None,
    }
}

#[test]
fn every_blend_mode_matches() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let backdrop = gradient_video_picture(160, 90, YuvColorSpace::BT709_LIMITED);
    let logo = transparent_logo(48);
    let overlay = checkerboard_video_picture(96, 54);
    for blend_mode in BlendMode::ALL {
        // A blended layer between two normal ones: the renderer must start a
        // new pass for it and go on drawing normally after it.
        let layers = [
            plain_layer(&backdrop, LayerPlacement::FITTED),
            plain_layer(
                &overlay,
                LayerPlacement {
                    scale_factor: 0.7,
                    rotation_in_degrees: 8.0,
                    opacity: 0.8,
                    blend_mode,
                    ..LayerPlacement::FITTED
                },
            ),
            plain_layer(
                &logo,
                LayerPlacement {
                    scale_factor: 0.3,
                    offset_x_in_pixels: 40.0,
                    blend_mode,
                    ..LayerPlacement::FITTED
                },
            ),
            plain_layer(
                &logo,
                LayerPlacement {
                    scale_factor: 0.25,
                    offset_x_in_pixels: -45.0,
                    ..LayerPlacement::FITTED
                },
            ),
        ];
        assert_renderers_agree(
            &mut gpu_renderer,
            &format!("blend mode {blend_mode}"),
            &canvas(160, 90),
            &layers,
        );
    }
}

/// A green screen with a person-like subject: a soft-edged warm-grey disc
/// whose brightness varies, so the edges are soft in colour.
fn green_screen_picture(width: u32, height: u32) -> Arc<VideoFrame> {
    let center_x = width as f32 * 0.5;
    let center_y = height as f32 * 0.55;
    let radius = height as f32 * 0.3;
    let image = RgbaImage::from_fn(width, height, |x, y| {
        let distance = ((x as f32 - center_x).powi(2) + (y as f32 - center_y).powi(2)).sqrt();
        let subject = ((radius - distance) / 6.0).clamp(0.0, 1.0);
        let shade = 120.0 + 80.0 * (y as f32 / height as f32);
        let green = [20.0, 170.0, 70.0];
        let skin = [shade + 30.0, shade, shade - 25.0];
        let mix =
            |channel: usize| (green[channel] * (1.0 - subject) + skin[channel] * subject) as u8;
        Rgba([mix(0), mix(1), mix(2), 255])
    });
    Arc::new(VideoFrame::Yuv420(YuvPicture::from_rgba(
        &image,
        YuvColorSpace::BT709_LIMITED,
    )))
}

#[test]
fn a_chroma_key_matches() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let backdrop = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let screen = green_screen_picture(320, 180);
    for (scene_name, chroma_key) in [
        (
            "chroma key",
            ChromaKey::for_color(Color::from_rgb(20, 170, 70)),
        ),
        (
            "soft chroma key, strong spill removal",
            ChromaKey {
                similarity: 0.15,
                softness: 0.3,
                spill_suppression: 1.0,
                ..ChromaKey::for_color(Color::from_rgb(20, 170, 70))
            },
        ),
    ] {
        let layers = [
            plain_layer(&backdrop, LayerPlacement::FITTED),
            VisualLayer {
                picture_effects: PictureEffects {
                    chroma_key: Some(chroma_key),
                    ..PictureEffects::NONE
                },
                ..plain_layer(
                    &screen,
                    LayerPlacement {
                        scale_factor: 0.9,
                        opacity: 0.9,
                        ..LayerPlacement::FITTED
                    },
                )
            },
        ];
        assert_renderers_agree(&mut gpu_renderer, scene_name, &canvas(320, 180), &layers);
    }
}

#[test]
fn sharpening_and_a_vignette_match() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let video = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let logo = transparent_logo(64);
    let effects = PictureEffects {
        chroma_key: None,
        sharpen: Some(Sharpen { amount: 0.6 }),
        vignette: Some(Vignette {
            amount: 0.7,
            softness: 0.4,
        }),
    };
    for (scene_name, placement) in [
        ("sharpened, vignetted, one to one", LayerPlacement::FITTED),
        (
            "sharpened, vignetted, scaled, rotated and cropped",
            LayerPlacement {
                scale_factor: 0.7,
                rotation_in_degrees: -12.0,
                crop: CropInsets {
                    left_fraction: 0.1,
                    top_fraction: 0.05,
                    right_fraction: 0.2,
                    bottom_fraction: 0.0,
                },
                ..LayerPlacement::FITTED
            },
        ),
    ] {
        let layers = [
            VisualLayer {
                picture_effects: effects,
                ..plain_layer(&video, placement)
            },
            VisualLayer {
                picture_effects: effects,
                ..plain_layer(
                    &logo,
                    LayerPlacement {
                        scale_factor: 0.35,
                        offset_x_in_pixels: 90.0,
                        ..LayerPlacement::FITTED
                    },
                )
            },
        ];
        assert_renderers_agree(&mut gpu_renderer, scene_name, &canvas(320, 180), &layers);
    }
}

#[test]
fn tint_hue_highlights_and_shadows_match() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let video = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let logo = transparent_logo(64);
    let settings = [
        (
            "tint and hue",
            ColorAdjustment {
                tint_shift: 0.5,
                hue_shift_in_degrees: 70.0,
                ..ColorAdjustment::NEUTRAL
            },
        ),
        (
            "highlights and shadows",
            ColorAdjustment {
                highlights_shift: -0.6,
                shadows_shift: 0.5,
                ..ColorAdjustment::NEUTRAL
            },
        ),
        (
            "every colour setting",
            ColorAdjustment {
                exposure_in_stops: 0.3,
                contrast_multiplier: 1.2,
                saturation_multiplier: 1.3,
                temperature_shift: -0.3,
                tint_shift: -0.4,
                hue_shift_in_degrees: -120.0,
                highlights_shift: 0.4,
                shadows_shift: -0.3,
            },
        ),
    ];
    for (scene_name, adjustment) in settings {
        let adjustments = [adjustment];
        let layers = [
            VisualLayer {
                color_adjustments: &adjustments,
                ..plain_layer(&video, LayerPlacement::FITTED)
            },
            VisualLayer {
                color_adjustments: &adjustments,
                ..plain_layer(
                    &logo,
                    LayerPlacement {
                        scale_factor: 0.4,
                        ..LayerPlacement::FITTED
                    },
                )
            },
        ];
        assert_renderers_agree(&mut gpu_renderer, scene_name, &canvas(320, 180), &layers);
    }
}

/// The fill layer of `fill` under a clip showing `picture` at `placement` on
/// a canvas of `canvas_size`, moved by `motion`.
fn fill_picture_and_placement(
    fill: &BackgroundFill,
    picture: &VideoFrame,
    placement: &LayerPlacement,
    motion: LayerMotion,
    canvas: &CanvasDescription,
) -> (Option<Arc<VideoFrame>>, LayerPlacement) {
    let layer = background_fill_layer(fill, picture, placement, motion, canvas.size).unwrap();
    let made = match layer.picture {
        BackgroundFillPicture::ClipPicture => None,
        BackgroundFillPicture::Made(made) => Some(made),
    };
    (made.map(Arc::new), layer.placement)
}

#[test]
fn background_fills_match() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    // A landscape video in a vertical canvas.
    let canvas = canvas(90, 160);
    let video = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    let clip_placement = LayerPlacement {
        crop: CropInsets {
            left_fraction: 0.05,
            ..CropInsets::default()
        },
        ..LayerPlacement::FITTED
    };
    let fills = [
        (
            "blurred copy",
            BackgroundFill::BlurredCopy { blur_strength: 0.5 },
        ),
        (
            "strongest blurred copy",
            BackgroundFill::BlurredCopy { blur_strength: 1.0 },
        ),
        (
            "enlarged copy",
            BackgroundFill::BlurredCopy { blur_strength: 0.0 },
        ),
        (
            "colour",
            BackgroundFill::Color {
                color: Color::from_rgb(200, 120, 60),
            },
        ),
    ];
    // A mirrored clip's blurred copy is mirrored too.
    let mirrored_placement = LayerPlacement {
        flip: PictureFlip {
            horizontally: true,
            vertically: false,
        },
        ..clip_placement
    };
    let scenes = fills
        .into_iter()
        .map(|(scene_name, fill)| (scene_name, fill, clip_placement))
        .chain([(
            "blurred copy of a mirrored clip",
            BackgroundFill::BlurredCopy { blur_strength: 0.5 },
            mirrored_placement,
        )]);
    for (scene_name, fill, placement) in scenes {
        let (made, fill_placement) =
            fill_picture_and_placement(&fill, &video, &placement, LayerMotion::NONE, &canvas);
        let fill_picture = made.as_ref().unwrap_or(&video);
        let layers = [
            plain_layer(fill_picture, fill_placement),
            plain_layer(&video, placement),
        ];
        assert_renderers_agree(&mut gpu_renderer, scene_name, &canvas, &layers);
    }
}

#[test]
fn a_fill_hidden_under_its_clip_matches_through_a_dissolve() {
    let Some(mut gpu_renderer) = gpu_renderer() else {
        return;
    };
    let canvas = canvas(90, 160);
    let outgoing = checkerboard_video_picture(90, 160);
    let video = gradient_video_picture(320, 180, YuvColorSpace::BT709_LIMITED);
    // Half-way through a dissolve: the clip and its fill fade in together over
    // the outgoing clip; the fill is not drawn under the clip's window, or the
    // clip would show its fill through itself.
    let motion = LayerMotion {
        opacity_multiplier: 0.5,
        ..LayerMotion::NONE
    };
    // Unmirrored, then mirrored (its corners go round the other way).
    for (scene_name, horizontally) in [
        ("dissolving clip and fill", false),
        ("dissolving mirrored clip and fill", true),
    ] {
        let clip_placement = LayerPlacement {
            opacity: 0.5,
            rotation_in_degrees: 3.0,
            flip: PictureFlip {
                horizontally,
                vertically: false,
            },
            ..LayerPlacement::FITTED
        };
        let (made, fill_placement) = fill_picture_and_placement(
            &BackgroundFill::BlurredCopy { blur_strength: 0.4 },
            &video,
            &clip_placement,
            motion,
            &canvas,
        );
        let fill_picture = made.expect("a blurred copy");
        let layers = [
            plain_layer(&outgoing, LayerPlacement::FITTED),
            VisualLayer {
                covered_by: Some(CoveringWindow {
                    placement: clip_placement,
                    picture_width: 320,
                    picture_height: 180,
                }),
                ..plain_layer(&fill_picture, fill_placement)
            },
            plain_layer(&video, clip_placement),
        ];
        assert_renderers_agree(&mut gpu_renderer, scene_name, &canvas, &layers);
    }
}

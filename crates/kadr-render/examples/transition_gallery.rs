//! Draws every transition style on one contact sheet, and measures how long
//! each takes to draw.
//!
//! ```powershell
//! cargo run --release -p kadr-render --example transition_gallery -- sheet transitions.png
//! cargo run --release -p kadr-render --example transition_gallery -- times
//! ```
//!
//! `sheet` draws, for each style, six moments between two made-up pictures (a
//! warm sunset and a cool city), with the CPU renderer. `times` prints the
//! milliseconds a frame takes at 1280 × 720 and 1920 × 1080 on the CPU and on
//! the GPU, the upload of both pictures and the reading of the result included.

// A tool for developers: it stops with the error on failure.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Instant;

use image::{Rgba, RgbaImage, imageops};
use kadr_core::clip::TextStyle;
use kadr_core::color::Color;
use kadr_core::compositing::BlendMode;
use kadr_core::media_asset::PictureSize;
use kadr_core::transition::{EdgePhase, TransitionKind, TransitionStyle};
use kadr_media::{VideoFrame, YuvColorSpace, YuvPicture};
use kadr_render::{
    CanvasDescription, CombinedMoment, CpuRenderer, FrameRenderer, GpuRenderer, LayerPlacement,
    LayerTransition, PictureEffects, TextRasterizer, TransitionRole, VisualLayer,
    transition_motion,
};

/// Size of a picture on the sheet, and the space around it.
const TILE_WIDTH: u32 = 224;
const TILE_HEIGHT: u32 = 126;
const TILE_GAP: u32 = 4;
const LABEL_HEIGHT: u32 = 26;
/// How many styles are side by side.
const COLUMN_COUNT: u32 = 2;
/// The moments shown.
const SHOWN_PROGRESS: [f32; 6] = [0.12, 0.28, 0.42, 0.56, 0.72, 0.88];

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["sheet", path] => draw_sheet().save(path).unwrap(),
        ["times"] => print_times(),
        _ => eprintln!("usage: transition_gallery sheet FILE.png | transition_gallery times"),
    }
}

fn canvas(width_in_pixels: u32, height_in_pixels: u32) -> CanvasDescription {
    CanvasDescription {
        size: PictureSize {
            width_in_pixels,
            height_in_pixels,
        },
        background: Color::BLACK,
    }
}

fn mixed(from: [f32; 3], to: [f32; 3], fraction: f32) -> [f32; 3] {
    let fraction = fraction.clamp(0.0, 1.0);
    [0, 1, 2].map(|channel| from[channel] + (to[channel] - from[channel]) * fraction)
}

fn opaque(color: [f32; 3]) -> Rgba<u8> {
    let [red, green, blue] = color.map(|channel| channel.clamp(0.0, 255.0) as u8);
    Rgba([red, green, blue, 255])
}

/// A sun setting behind three lines of hills.
fn sunset(width: u32, height: u32) -> Arc<VideoFrame> {
    let image = RgbaImage::from_fn(width, height, |column, row| {
        let x = column as f32 / height as f32;
        let y = row as f32 / height as f32;
        let mut color = mixed([92.0, 38.0, 96.0], [255.0, 158.0, 74.0], y * 1.5);
        let to_sun = ((x - 1.15).powi(2) + (y - 0.42).powi(2)).sqrt();
        color = mixed(color, [255.0, 236.0, 178.0], (0.32 - to_sun) * 2.0);
        color = mixed(color, [255.0, 250.0, 226.0], (0.115 - to_sun) * 200.0);
        for (hill, level, shade) in [
            (3.1, 0.62, [150.0, 62.0, 72.0]),
            (4.7, 0.74, [96.0, 36.0, 62.0]),
            (7.3, 0.87, [40.0, 18.0, 40.0]),
        ] {
            let top = level + 0.06 * (x * hill).sin() + 0.02 * (x * hill * 3.3).cos();
            color = mixed(color, shade, (y - top) * height as f32);
        }
        opaque(color)
    });
    let picture = YuvPicture::from_rgba(&image, YuvColorSpace::BT709_LIMITED);
    Arc::new(VideoFrame::Yuv420(picture))
}

/// Towers with lit windows under a clear blue sky.
fn city(width: u32, height: u32) -> Arc<VideoFrame> {
    let image = RgbaImage::from_fn(width, height, |column, row| {
        let x = column as f32 / height as f32;
        let y = row as f32 / height as f32;
        let mut color = mixed([44.0, 122.0, 190.0], [206.0, 238.0, 244.0], y * 1.2);
        let tower = (x * 7.0).floor();
        let inside = (x * 7.0).fract();
        let top = 0.32 + 0.33 * (tower * 2.7).sin().abs();
        if y > top && inside > 0.06 && inside < 0.94 {
            let tone = 0.5 + 0.5 * (tower * 1.9).sin();
            color = mixed([22.0, 58.0, 84.0], [40.0, 112.0, 128.0], tone);
            let window = ((inside * 5.0).fract(), ((y - top) * 22.0).fract());
            let is_window = (0.3..0.75).contains(&window.0) && (0.25..0.7).contains(&window.1);
            if is_window {
                let lamp = ((inside * 5.0).floor() * 3.1 + ((y - top) * 22.0).floor() * 1.7).sin();
                color = if lamp > 0.1 {
                    [250.0, 232.0, 160.0]
                } else {
                    [86.0, 150.0, 170.0]
                };
            }
        }
        opaque(color)
    });
    let picture = YuvPicture::from_rgba(&image, YuvColorSpace::BT709_LIMITED);
    Arc::new(VideoFrame::Yuv420(picture))
}

/// `style` at `progress` between two pictures, as the engine hands it to the
/// renderer.
fn draw_moment(
    renderer: &mut dyn FrameRenderer,
    canvas: &CanvasDescription,
    pictures: [&Arc<VideoFrame>; 2],
    style: TransitionStyle,
    progress: f32,
) -> VideoFrame {
    let phase = EdgePhase::Entering { progress };
    let layer = |picture, role| VisualLayer {
        picture,
        placement: LayerPlacement::FITTED.moved_by(transition_motion(
            style,
            phase,
            role,
            canvas.size,
        )),
        color_adjustments: &[],
        picture_effects: PictureEffects::NONE,
        covered_by: None,
        color_lut: None,
    };
    let layers = [
        layer(pictures[0], TransitionRole::TouchingClip),
        layer(pictures[1], TransitionRole::TransitioningClip),
    ];
    let transition = CombinedMoment::new(style, progress).map(|moment| LayerTransition {
        leaving_layers: 0..1,
        arriving_layers: 1..2,
        moment,
        blend_mode: BlendMode::Normal,
    });
    renderer
        .render_frame_with_transitions(canvas, &layers, transition.as_slice())
        .unwrap()
}

/// Every style in its first direction.
fn shown_styles() -> Vec<TransitionStyle> {
    TransitionKind::ALL
        .iter()
        .map(|&kind| TransitionStyle::of_kind(kind, None))
        .collect()
}

fn draw_sheet() -> RgbaImage {
    // Drawn three times larger, then reduced: what the sheet shows is close to a
    // real frame.
    let scale = 3;
    let tile_canvas = canvas(TILE_WIDTH * scale, TILE_HEIGHT * scale);
    let pictures = [
        sunset(TILE_WIDTH * scale, TILE_HEIGHT * scale),
        city(TILE_WIDTH * scale, TILE_HEIGHT * scale),
    ];
    let styles = shown_styles();
    let block_width = SHOWN_PROGRESS.len() as u32 * (TILE_WIDTH + TILE_GAP) + 5 * TILE_GAP;
    let block_height = LABEL_HEIGHT + TILE_HEIGHT + 2 * TILE_GAP;
    let row_count = (styles.len() as u32).div_ceil(COLUMN_COUNT);
    let mut sheet = RgbaImage::from_pixel(
        block_width * COLUMN_COUNT,
        block_height * row_count,
        Rgba([24, 24, 28, 255]),
    );
    let mut rasterizer = TextRasterizer::new();
    let label_style = TextStyle {
        font_size_in_pixels: 18.0,
        ..TextStyle::default()
    };
    for (index, style) in styles.into_iter().enumerate() {
        let block_x = i64::from(index as u32 / row_count * block_width + TILE_GAP);
        let block_y = i64::from(index as u32 % row_count * block_height);
        let label = rasterizer.rasterize(style.display_name(), &label_style);
        imageops::overlay(&mut sheet, &label, block_x, block_y + 2);
        for (position, progress) in SHOWN_PROGRESS.into_iter().enumerate() {
            let frame = draw_moment(
                &mut CpuRenderer,
                &tile_canvas,
                [&pictures[0], &pictures[1]],
                style,
                progress,
            );
            let tile = imageops::resize(
                frame.to_rgba().as_ref(),
                TILE_WIDTH,
                TILE_HEIGHT,
                imageops::FilterType::Triangle,
            );
            let tile_x = block_x + position as i64 * i64::from(TILE_WIDTH + TILE_GAP);
            imageops::overlay(&mut sheet, &tile, tile_x, block_y + i64::from(LABEL_HEIGHT));
        }
    }
    sheet
}

/// The time of the fastest of fifteen frames halfway through the transition, where
/// the blurs are the longest. The fastest, because the others also measure what
/// else the computer is doing.
fn milliseconds_per_frame(
    renderer: &mut dyn FrameRenderer,
    canvas: &CanvasDescription,
    pictures: [&Arc<VideoFrame>; 2],
    style: TransitionStyle,
) -> f64 {
    // A first frame makes the programs and textures.
    draw_moment(renderer, canvas, pictures, style, 0.5);
    (0..15)
        .map(|_| {
            let start = Instant::now();
            draw_moment(renderer, canvas, pictures, style, 0.5);
            start.elapsed().as_secs_f64() * 1_000.0
        })
        .fold(f64::INFINITY, f64::min)
}

fn print_times() {
    let mut gpu_renderer = GpuRenderer::new()
        .map_err(|error| eprintln!("no GPU times: {error}"))
        .ok();
    if let Some(renderer) = &gpu_renderer {
        println!("GPU: {}", renderer.description());
    }
    let sizes = [(1280, 720), (1920, 1080)];
    let pictures = sizes.map(|(width, height)| [sunset(width, height), city(width, height)]);
    println!("| Style | CPU 720p | CPU 1080p | GPU 720p | GPU 1080p |\n|---|---|---|---|---|");
    for style in shown_styles() {
        let mut cells = Vec::new();
        for on_gpu in [false, true] {
            for ((width, height), [leaving, arriving]) in sizes.into_iter().zip(&pictures) {
                let renderer: &mut dyn FrameRenderer = match &mut gpu_renderer {
                    Some(gpu_renderer) if on_gpu => gpu_renderer,
                    None if on_gpu => {
                        cells.push("–".to_string());
                        continue;
                    }
                    _ => &mut CpuRenderer,
                };
                let milliseconds = milliseconds_per_frame(
                    renderer,
                    &canvas(width, height),
                    [leaving, arriving],
                    style,
                );
                cells.push(format!("{milliseconds:.1} ms"));
            }
        }
        println!("| {} | {} |", style.display_name(), cells.join(" | "));
    }
}

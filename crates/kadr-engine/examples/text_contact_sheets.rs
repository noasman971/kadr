//! Draws everything Kadr's title tools offer on contact sheets, to look at it
//! after a change, and times it.
//!
//! ```powershell
//! cargo run --release -p kadr-engine --example text_contact_sheets -- <folder>
//! cargo run --release -p kadr-engine --example text_contact_sheets -- <folder> --times
//! ```
//!
//! Writes PNG files into the folder: each entry animation and each loop at five
//! moments, each lettering and each font once, and each template on a phone's
//! canvas, at its size and place. With `--times`, prints instead how long
//! titles take to draw, on one thread (docs/rendering.md, "Text").

// An example fails with the error, like a test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use image::{Rgba, RgbaImage, imageops};
use kadr_core::clip::{TextContent, TextStyle};
use kadr_core::color::Color;
use kadr_core::media_asset::PictureSize;
use kadr_core::text_animation::{
    TextAnimation, TextAnimationSet, TextAnimationStyle, TextLoopAnimation, TextLoopStyle,
};
use kadr_core::text_style::built_in_title_style_presets;
use kadr_core::time::TimeSpan;
use kadr_engine::fonts::bundled_fonts;
use kadr_engine::text_templates::text_templates;
use kadr_engine::text_tiles::TextTile;
use kadr_render::{TextRasterizer, draw_text_tile, text_animation_frame};

const WORDS: &str = "Été à Lisbonne";
const MOMENTS_PER_ANIMATION: u32 = 5;
const ONE_SECOND: TimeSpan = TimeSpan::from_milliseconds(1000);
const PHONE: PictureSize = size(1080, 1920);

const fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
    PictureSize {
        width_in_pixels,
        height_in_pixels,
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(folder) = arguments.first() else {
        eprintln!("usage: text_contact_sheets <folder> [--times]");
        std::process::exit(2);
    };
    if arguments.iter().any(|argument| argument == "--times") {
        print_times();
        return;
    }
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder).unwrap();
    let (first_half, second_half) = TextAnimationStyle::ALL.split_at(14);
    entry_sheet(first_half)
        .save(folder.join("entries-1.png"))
        .unwrap();
    entry_sheet(second_half)
        .save(folder.join("entries-2.png"))
        .unwrap();
    loop_sheet().save(folder.join("loops.png")).unwrap();
    lettering_sheet()
        .save(folder.join("letterings.png"))
        .unwrap();
    font_sheet().save(folder.join("fonts.png")).unwrap();
    template_sheet().save(folder.join("templates.png")).unwrap();
}

// ----- The sheets -----

/// A ground with light, dark, cold and warm places, as a video has.
fn ground(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let (across, down) = (x as f32 / width as f32, y as f32 / height as f32);
        let mix = |from: f32, to: f32, share: f32| from + (to - from) * share;
        let light = 0.75 + 0.25 * (across * 7.0 + down * 5.0).sin();
        Rgba([
            (mix(24.0, 146.0, down) * light) as u8,
            (mix(58.0, 98.0, across) * light) as u8,
            (mix(92.0, 70.0, down) * light) as u8,
            255,
        ])
    })
}

/// Puts cells side by side, `columns` in a row, each on its own ground.
fn sheet_of(cells: &[RgbaImage], columns: u32) -> RgbaImage {
    const GAP: u32 = 6;
    let (width, height) = cells[0].dimensions();
    let rows = (cells.len() as u32).div_ceil(columns);
    let mut sheet = RgbaImage::from_pixel(
        columns * (width + GAP) + GAP,
        rows * (height + GAP) + GAP,
        Rgba([12, 12, 14, 255]),
    );
    for (index, cell) in (0_u32..).zip(cells) {
        let x = GAP + index % columns * (width + GAP);
        let y = GAP + index / columns * (height + GAP);
        let mut shown = ground(width, height);
        imageops::overlay(&mut shown, cell, 0, 0);
        imageops::replace(&mut sheet, &shown, i64::from(x), i64::from(y));
    }
    sheet
}

/// `name` in small letters at the bottom of `cell`.
fn with_caption(mut cell: RgbaImage, name: &str) -> RgbaImage {
    const CAPTION_HEIGHT: u32 = 20;
    let look = TextStyle {
        font_size_in_pixels: 13.0,
        ..TextStyle::default()
    };
    let still = TextContent::new(name, ONE_SECOND, look.clone()).animation_at(TimeSpan::ZERO);
    let caption = draw_text_tile(
        &mut TextRasterizer::new(),
        name,
        &look,
        still,
        size(cell.width(), CAPTION_HEIGHT),
    );
    let top = i64::from(cell.height() - CAPTION_HEIGHT);
    imageops::overlay(&mut cell, &caption, 0, top);
    cell
}

fn plain_look() -> TextStyle {
    TextStyle::written_in("Inter", Color::WHITE, 100.0).in_bold()
}

const ANIMATION_CELL: PictureSize = size(250, 104);

/// Five moments of a tile, the first one named.
fn moments_of(animations: &TextAnimationSet, lasts: TimeSpan, name: &str) -> Vec<RgbaImage> {
    let tile = TextTile::new(WORDS, &plain_look(), animations, ANIMATION_CELL);
    (0..MOMENTS_PER_ANIMATION)
        .map(|index| {
            let share = (f64::from(index) + 0.5) / f64::from(MOMENTS_PER_ANIMATION);
            let time = TimeSpan::from_seconds(lasts.as_seconds() * share).unwrap();
            let cell = tile.draw_at(time);
            if index == 0 {
                with_caption(cell, name)
            } else {
                cell
            }
        })
        .collect()
}

fn entry_sheet(styles: &[TextAnimationStyle]) -> RgbaImage {
    let cells: Vec<RgbaImage> = styles
        .iter()
        .flat_map(|style| {
            let animations = TextAnimationSet {
                entry: Some(TextAnimation {
                    style: *style,
                    duration: ONE_SECOND,
                }),
                ..TextAnimationSet::default()
            };
            moments_of(&animations, ONE_SECOND, style.id())
        })
        .collect();
    sheet_of(&cells, MOMENTS_PER_ANIMATION)
}

fn loop_sheet() -> RgbaImage {
    let cells: Vec<RgbaImage> = TextLoopStyle::ALL
        .into_iter()
        .flat_map(|style| {
            let period = style.default_period();
            let animations = TextAnimationSet {
                looping: Some(TextLoopAnimation { style, period }),
                ..TextAnimationSet::default()
            };
            moments_of(&animations, period, style.id())
        })
        .collect();
    sheet_of(&cells, MOMENTS_PER_ANIMATION)
}

fn lettering_sheet() -> RgbaImage {
    let cells: Vec<RgbaImage> = built_in_title_style_presets()
        .iter()
        .map(|preset| {
            let still = TextAnimationSet::default();
            let tile = TextTile::new("Lisbonne", &preset.style, &still, size(330, 170));
            with_caption(tile.draw_at(TimeSpan::ZERO), &preset.name)
        })
        .collect();
    sheet_of(&cells, 5)
}

fn font_sheet() -> RgbaImage {
    let cells: Vec<RgbaImage> = bundled_fonts()
        .map(|font| {
            let look = TextStyle::written_in(font.family, Color::WHITE, 100.0);
            let still = TextAnimationSet::default();
            let tile = TextTile::new("Été à Noël 0123", &look, &still, size(330, 110));
            with_caption(tile.draw_at(TimeSpan::ZERO), font.family)
        })
        .collect();
    sheet_of(&cells, 5)
}

/// Each template on a phone's canvas, a quarter of its size.
fn template_sheet() -> RgbaImage {
    const SHRINK: u32 = 4;
    let shown = size(
        PHONE.width_in_pixels / SHRINK,
        PHONE.height_in_pixels / SHRINK,
    );
    let mut rasterizer = TextRasterizer::new();
    let cells: Vec<RgbaImage> = text_templates()
        .iter()
        .map(|template| {
            let look = template
                .style_for(WORDS, PHONE)
                .scaled_by(1.0 / SHRINK as f32);
            let mut content = TextContent::new(WORDS, TimeSpan::from_whole_seconds(5), look);
            content.entry_animation = template.animations.entry;
            content.loop_animation = template.animations.looping;
            let moment = content.animation_at(TimeSpan::from_whole_seconds(2));
            let title = draw_text_tile(&mut rasterizer, WORDS, &content.style, moment, shown);
            let mut cell = RgbaImage::new(shown.width_in_pixels, shown.height_in_pixels);
            let place = template.place_on(PHONE) / SHRINK as f32;
            imageops::overlay(&mut cell, &title, 0, place.round() as i64);
            with_caption(cell, template.id)
        })
        .collect();
    sheet_of(&cells, 11)
}

// ----- The times -----

/// The middle time of drawing the pictures `draw` makes, one after another.
fn middle_time(count: u32, mut draw: impl FnMut(u32)) -> Duration {
    let mut times: Vec<Duration> = (0..count)
        .map(|index| {
            let start = Instant::now();
            draw(index);
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    times[times.len() / 2]
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn print_times() {
    const TWO_LINES: &str = "Une journée\nà Lisbonne";
    let start = Instant::now();
    let mut rasterizer = TextRasterizer::new();
    println!(
        "making a rasteriser: {:.2} ms",
        milliseconds(start.elapsed())
    );
    let title = TextStyle::written_in("Inter", Color::WHITE, 150.0)
        .in_bold()
        .with_outline(Color::BLACK, 8.0)
        .with_shadow(Color::BLACK, (0.0, 8.0), 18.0);
    let start = Instant::now();
    let picture = rasterizer.rasterize(TWO_LINES, &title);
    println!(
        "first title ({} × {} pixels, fonts read): {:.2} ms",
        picture.width(),
        picture.height(),
        milliseconds(start.elapsed())
    );
    let start = Instant::now();
    let anton = TextStyle {
        font_family: "Anton".to_string(),
        ..title.clone()
    };
    rasterizer.rasterize(TWO_LINES, &anton);
    println!(
        "first title in another font: {:.2} ms",
        milliseconds(start.elapsed())
    );

    println!("a frame of a two-line title at 1080 × 1920, outline and shadow:");
    let mut print_frame_time = |name: &str, content: &TextContent, from: TimeSpan| {
        let time = middle_time(60, |index| {
            let step = TimeSpan::from_milliseconds(u64::from(index) * 16);
            let (_, pose) = text_animation_frame(
                content.animation_at(from + step),
                content.style.font_size_in_pixels,
            );
            std::hint::black_box(rasterizer.rasterize_posed(&content.text, &content.style, pose));
        });
        println!("  {name}: {:.2} ms", milliseconds(time));
    };
    for style in TextAnimationStyle::ALL {
        let mut content =
            TextContent::new(TWO_LINES, TimeSpan::from_whole_seconds(5), title.clone());
        content.entry_animation = Some(TextAnimation {
            style,
            duration: ONE_SECOND,
        });
        print_frame_time(style.id(), &content, TimeSpan::ZERO);
    }
    for style in TextLoopStyle::ALL {
        let mut content =
            TextContent::new(TWO_LINES, TimeSpan::from_whole_seconds(5), title.clone());
        content.loop_animation = Some(TextLoopAnimation {
            style,
            period: style.default_period(),
        });
        print_frame_time(&format!("loop {}", style.id()), &content, ONE_SECOND);
    }

    println!("twelve template tiles of 320 × 180, all drawn again:");
    for (name, first) in [("first time", 0), ("next moments", 1)] {
        let time = middle_time(if first == 0 { 1 } else { 30 }, |index| {
            for template in text_templates().iter().take(12) {
                let look = template.style_for("Sample", PHONE);
                let tile = TextTile::new("Sample", &look, &template.animations, size(320, 180));
                let time = TimeSpan::from_milliseconds(200 + u64::from(index + first) * 33);
                std::hint::black_box(tile.draw_at(time));
            }
        });
        println!("  {name}: {:.2} ms", milliseconds(time));
    }
}

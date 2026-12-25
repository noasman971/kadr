//! Draws Kadr's own looks on pictures, to judge them after a change.
//!
//! ```powershell
//! cargo run --release -p kadr-engine --example look_contact_sheet -- <sheet.png> <picture>... [--full]
//! ```
//!
//! One row per look, the untouched pictures first, at the strength each look
//! starts with, or fully with `--full`. Give it real pictures: a few faces of
//! different skin tones, a landscape, a scene at night, a bright room. A look is
//! right when skin is still skin, a sky has no bands, and nobody would say
//! "filter".

// An example fails with the error, like a test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use image::{Rgba, RgbaImage, imageops};
use kadr_engine::built_in_looks::ReadyLook;
use kadr_render::LayerColorLut;

/// The height of a row, and the gap after each picture.
const ROW_HEIGHT: u32 = 180;
const GAP: u32 = 4;

fn main() {
    let (options, arguments): (Vec<String>, Vec<String>) = std::env::args()
        .skip(1)
        .partition(|argument| argument.starts_with("--"));
    let Some((sheet_path, picture_paths)) = arguments.split_first() else {
        eprintln!("usage: look_contact_sheet <sheet.png> <picture>... [--full]");
        std::process::exit(2);
    };
    let is_full = options.iter().any(|option| option == "--full");
    let pictures: Vec<RgbaImage> = picture_paths
        .iter()
        .map(|path| at_row_height(&image::open(path).unwrap().to_rgba8()))
        .collect();

    let width = pictures.iter().map(|picture| picture.width() + GAP).sum();
    let row_count = ReadyLook::ALL.len() as u32 + 1;
    let ground = Rgba([28, 28, 28, 255]);
    let mut sheet = RgbaImage::from_pixel(width, (ROW_HEIGHT + GAP) * row_count, ground);
    let rows = std::iter::once(None).chain(ReadyLook::ALL.map(Some));
    for (row, look) in rows.enumerate() {
        let mut left = 0;
        for picture in &pictures {
            let shown = look.map_or_else(
                || picture.clone(),
                |look| {
                    let strength = if is_full {
                        1.0
                    } else {
                        look.default_strength()
                    };
                    with_look(picture, look, strength)
                },
            );
            let top = row as u32 * (ROW_HEIGHT + GAP);
            imageops::replace(&mut sheet, &shown, i64::from(left), i64::from(top));
            left += picture.width() + GAP;
        }
        println!(
            "row {}: {}",
            row + 1,
            look.map_or("untouched", ReadyLook::id)
        );
    }
    sheet.save(sheet_path).unwrap();
}

fn at_row_height(picture: &RgbaImage) -> RgbaImage {
    let width = (picture.width() * ROW_HEIGHT / picture.height()).max(1);
    imageops::resize(picture, width, ROW_HEIGHT, imageops::FilterType::Triangle)
}

fn with_look(picture: &RgbaImage, look: ReadyLook, strength_fraction: f32) -> RgbaImage {
    let table = look.table().unwrap();
    let color_lut = LayerColorLut {
        table: &table,
        strength_fraction,
    };
    let mut shown = picture.clone();
    for Rgba([red, green, blue, _]) in shown.pixels_mut() {
        let rgb = [*red, *green, *blue].map(|level| f32::from(level) / 255.0);
        [*red, *green, *blue] = color_lut
            .apply(rgb)
            .map(|level| (level * 255.0).round() as u8);
    }
    shown
}

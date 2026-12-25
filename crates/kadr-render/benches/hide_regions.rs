//! How long hiding a face takes: a blur, a pixelation or a fill over a region
//! of a 1080p or 4K picture, softened at its edges as the tracked blur is.
//!
//! ```powershell
//! cargo bench -p kadr-render --bench hide_regions
//! ```
//!
//! `whole_picture` is the copy of the picture alone (a region outside it), which
//! every frame with a blur pays for too.

// Benchmark helpers panic with the error on failure.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::hint::black_box;
use std::time::Duration;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use image::{Rgba, RgbaImage};
use kadr_core::color::Color;
use kadr_core::effect::{BlurShape, BlurStyle, PixelRegion};
use kadr_media::{VideoFrame, YuvColorSpace, YuvPicture};
use kadr_render::{HiddenRegion, hide_regions};

fn video_picture(width: u32, height: u32) -> VideoFrame {
    let image = RgbaImage::from_fn(width, height, |x, y| {
        Rgba([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8, 255])
    });
    VideoFrame::Yuv420(YuvPicture::from_rgba(&image, YuvColorSpace::BT709_LIMITED))
}

/// A face taking a third of the picture's height, at its centre.
fn face_region(picture: &VideoFrame, style: BlurStyle) -> HiddenRegion {
    let (width, height) = (picture.width() as f32, picture.height() as f32);
    let side = height / 3.0;
    HiddenRegion {
        area: PixelRegion {
            left_in_pixels: (width - side) / 2.0,
            top_in_pixels: (height - side) / 2.0,
            width_in_pixels: side,
            height_in_pixels: side,
        },
        style,
        shape: BlurShape::Ellipse,
        edge_softness_in_pixels: side / 10.0,
    }
}

fn hide_a_face(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("hide_regions");
    group
        .sample_size(20)
        .measurement_time(Duration::from_secs(3));
    for (name, width, height) in [("1080p", 1920, 1080), ("4k", 3840, 2160)] {
        let picture = video_picture(width, height);
        let styles = [
            (
                "gaussian_blur",
                BlurStyle::GaussianBlur {
                    radius_in_pixels: height as f32 / 30.0,
                },
            ),
            (
                "pixelate",
                BlurStyle::Pixelate {
                    block_size_in_pixels: height / 45,
                },
            ),
            (
                "solid_fill",
                BlurStyle::SolidFill {
                    color: Color::BLACK,
                },
            ),
        ];
        for (style_name, style) in styles {
            let regions = [face_region(&picture, style)];
            group.bench_function(BenchmarkId::new(style_name, name), |bencher| {
                bencher.iter(|| hide_regions(black_box(&picture), black_box(&regions)));
            });
        }
        let mut outside = face_region(&picture, styles[2].1);
        outside.area.left_in_pixels = 2.0 * width as f32;
        group.bench_function(BenchmarkId::new("whole_picture", name), |bencher| {
            bencher.iter(|| hide_regions(black_box(&picture), black_box(&[outside])));
        });
    }
    group.finish();
}

criterion_group!(benches, hide_a_face);
criterion_main!(benches);

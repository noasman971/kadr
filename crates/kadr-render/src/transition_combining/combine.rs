//! `combine`: one pixel of a transition from its two sides, for every style.
//!
//! This is the reference. `gpu/transitions.wgsl` has the same functions, with
//! the same names and constants, in the same order: change both together, then
//! run `tests/gpu_matches_cpu.rs`.
//!
//! Words used below: a *place* goes from 0 to 1 across the canvas; the *shorter
//! side* of the canvas is the unit of lengths that must look the same in a wide
//! and in a tall video; `along` is how far a place is on the way of a style's
//! direction, from 0 (the side the movement comes from) to 1.

use image::RgbaImage;
use rayon::prelude::*;

use kadr_core::compositing::BlendMode;

use super::CombineSettings;
use super::sides::SidePicture;
use super::small_vectors::{Vec2, Vec4, vec2};
use crate::blend_modes::blend_channel;

// The styles' numbers, the same in `transitions.wgsl`.
pub(crate) const DIP_TO_BLACK: u32 = 0;
pub(crate) const DIP_TO_WHITE: u32 = 1;
pub(crate) const WHITE_FLASH: u32 = 2;
pub(crate) const LIGHT_FADE: u32 = 3;
pub(crate) const BLUR_DISSOLVE: u32 = 4;
pub(crate) const ZOOM_BLUR: u32 = 5;
pub(crate) const COVER: u32 = 6;
pub(crate) const REVEAL: u32 = 7;
pub(crate) const WIPE: u32 = 8;
pub(crate) const DIAGONAL_WIPE: u32 = 9;
pub(crate) const WHIP_PAN: u32 = 10;
pub(crate) const STRETCH: u32 = 11;
pub(crate) const SPIN: u32 = 12;
pub(crate) const CIRCLE_OPEN: u32 = 13;
pub(crate) const CIRCLE_CLOSE: u32 = 14;
pub(crate) const DIAMOND: u32 = 15;
pub(crate) const CLOCK_WIPE: u32 = 16;
pub(crate) const BLINDS: u32 = 17;
pub(crate) const SPLIT_DOORS: u32 = 18;
pub(crate) const SLICES: u32 = 19;
pub(crate) const BLINK: u32 = 20;
pub(crate) const PIXELATE: u32 = 21;
pub(crate) const GLITCH: u32 = 22;
pub(crate) const NOISE_DISSOLVE: u32 = 23;
pub(crate) const VAPOUR_WIPE: u32 = 24;
pub(crate) const WAVE: u32 = 25;
pub(crate) const HEAT_HAZE: u32 = 26;
pub(crate) const FILM_BURN: u32 = 27;
pub(crate) const SHRINK: u32 = 28;
pub(crate) const SHAKE: u32 = 29;

/// Largest 8-bit channel value.
const FULL_CHANNEL: f32 = 255.0;
/// Bytes in one RGBA pixel.
const BYTES_PER_PIXEL: usize = 4;

const PI: f32 = std::f32::consts::PI;
const TURN: f32 = 2.0 * PI;
/// Contribution of red, green and blue to brightness (BT.709).
const BRIGHTNESS_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Points read by a disc-shaped blur, and by a blur along a line or an arc.
const DISC_POINTS: u32 = 12;
const LINE_POINTS: u32 = 14;
/// Cosine and sine of the golden angle, between two points of the disc.
const GOLDEN_TURN: (f32, f32) = (-0.737_368_9, 0.675_490_3);
/// How dark the shadow under a moving picture is, and how far it reaches.
const SHADOW_STRENGTH: f32 = 0.45;
const SHADOW_REACH: f32 = 0.05;
/// How many slats, strips, bands and time steps the cut-up styles use.
const SLAT_COUNT: f32 = 8.0;
const STRIP_COUNT: f32 = 6.0;
const GLITCH_BAND_COUNT: f32 = 22.0;
const GLITCH_STEP_COUNT: f32 = 10.0;

// ----- Curves -----

fn mix(from: f32, to: f32, fraction: f32) -> f32 {
    from + (to - from) * fraction
}

fn mix_colors(from: Vec4, to: Vec4, fraction: f32) -> Vec4 {
    from * (1.0 - fraction) + to * fraction
}

/// 0 below `low`, 1 above `high`, smooth between them.
fn soft_step(low: f32, high: f32, value: f32) -> f32 {
    let fraction = ((value - low) / (high - low)).clamp(0.0, 1.0);
    fraction * fraction * (3.0 - 2.0 * fraction)
}

/// Starts and ends gently.
fn ease(progress: f32) -> f32 {
    progress * progress * (3.0 - 2.0 * progress)
}

/// Starts and ends more gently, and goes faster in the middle.
fn ease_strongly(progress: f32) -> f32 {
    progress * progress * progress * (progress * (progress * 6.0 - 15.0) + 10.0)
}

/// 0 at both ends, 1 in the middle.
fn bell(progress: f32) -> f32 {
    (progress * PI).sin().max(0.0)
}

/// 0 at both ends, 1 soon after the start and until soon before the end: what
/// only decorates a transition appears and leaves with it.
fn decoration(progress: f32) -> f32 {
    soft_step(0.0, 0.14, progress) * (1.0 - soft_step(0.86, 1.0, progress))
}

// ----- Noise -----

/// A number from 0 to 1 (excluded) that looks random, for whole coordinates.
/// Integers only, so that every processor gives the same.
fn hash(x: i32, y: i32, seed: i32) -> f32 {
    let mut bits = (x as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
        .wrapping_add((seed as u32).wrapping_mul(0xC2B2_AE3D));
    bits ^= bits >> 15;
    bits = bits.wrapping_mul(0x2C1B_3C6D);
    bits ^= bits >> 12;
    bits = bits.wrapping_mul(0x297A_2D39);
    bits ^= bits >> 15;
    (bits >> 8) as f32 / 16_777_216.0
}

/// Smooth noise from 0 to 1, one bump per unit.
fn smooth_noise(position: Vec2, seed: i32) -> f32 {
    let cell = position.map(f32::floor);
    let inside = (position - cell).map(ease);
    let (column, row) = (cell.x as i32, cell.y as i32);
    let top = mix(
        hash(column, row, seed),
        hash(column + 1, row, seed),
        inside.x,
    );
    let bottom = mix(
        hash(column, row + 1, seed),
        hash(column + 1, row + 1, seed),
        inside.x,
    );
    mix(top, bottom, inside.y)
}

/// Clouds from 0 to 1: three sizes of smooth noise together.
fn clouds(position: Vec2, seed: i32) -> f32 {
    let together = 0.55 * smooth_noise(position, seed)
        + 0.3 * smooth_noise(position * 2.1 + vec2(3.7, 1.3), seed + 1)
        + 0.15 * smooth_noise(position * 4.3 + vec2(7.1, 5.9), seed + 2);
    ((together - 0.5) * 1.6 + 0.5).clamp(0.0, 1.0)
}

/// Gentle waves from -0.5 to 0.5: two sizes of smooth noise together.
fn ripple(position: Vec2, seed: i32) -> f32 {
    0.8 * smooth_noise(position, seed)
        + 0.2 * smooth_noise(position * 2.3 + vec2(3.7, 1.3), seed + 1)
        - 0.5
}

// ----- Colours -----

fn brightness(color: Vec4) -> f32 {
    let [red, green, blue, _] = color.0;
    red * BRIGHTNESS_WEIGHTS[0] + green * BRIGHTNESS_WEIGHTS[1] + blue * BRIGHTNESS_WEIGHTS[2]
}

/// The `part` of a pixel that `top` covers laid over `bottom`. A side covers
/// what is under it even where it has no picture (nothing before the cut, black
/// bars left out): what is below the whole transition shows there, not the
/// other side.
fn laid_over(top: Vec4, bottom: Vec4, part: f32) -> Vec4 {
    mix_colors(bottom, top, part)
}

/// `color` darkened by `amount` (0 to 1).
fn darkened(color: Vec4, amount: f32) -> Vec4 {
    color.map_rgb(|channel| channel * (1.0 - amount))
}

/// Light of the colour `light` added to `color`, never past white; where there
/// is no picture, the light itself shows.
fn lit(color: Vec4, light: [f32; 3]) -> Vec4 {
    let light_alpha = light[0].max(light[1]).max(light[2]);
    let [red, green, blue, alpha] = color.0;
    let screened = |below: f32, above: f32| 1.0 - (1.0 - below) * (1.0 - above);
    Vec4([
        screened(red, light[0]),
        screened(green, light[1]),
        screened(blue, light[2]),
        screened(alpha, light_alpha),
    ])
}

// ----- Places -----

/// `place` folded back into the picture, as if mirrors surrounded it.
fn mirrored(place: Vec2) -> Vec2 {
    place.map(|value| {
        let wrapped = value - 2.0 * (value * 0.5).floor();
        1.0 - (1.0 - wrapped).abs()
    })
}

/// How far `place` is on the way of `step`: 0 to 1 across the canvas.
fn along(place: Vec2, step: Vec2) -> f32 {
    (place - Vec2::both(0.5)).dot(step) + 0.5
}

/// Everything `combine` reads, and what it computes once per frame.
pub(crate) struct Combiner<'side> {
    style: u32,
    progress: f32,
    step: Vec2,
    /// The canvas in pixels.
    size: Vec2,
    /// Its shorter side in pixels.
    shorter_side: f32,
    leaving: &'side SidePicture<'side>,
    arriving: &'side SidePicture<'side>,
}

impl<'side> Combiner<'side> {
    pub(crate) fn new(
        settings: &CombineSettings,
        leaving: &'side SidePicture<'side>,
        arriving: &'side SidePicture<'side>,
    ) -> Self {
        let size = vec2(settings.canvas_size.0, settings.canvas_size.1);
        Self {
            style: settings.shader_index,
            progress: settings.progress,
            step: vec2(settings.step.0, settings.step.1),
            size,
            shorter_side: size.x.min(size.y),
            leaving,
            arriving,
        }
    }

    /// How much of a pixel at `place` a picture covers, whose pixels are
    /// `scale` canvas pixels large: 1 inside it, 0 outside, smooth over the one
    /// pixel of its edge.
    fn coverage(&self, place: Vec2, scale: f32) -> f32 {
        let to_edge =
            vec2(place.x.min(1.0 - place.x), place.y.min(1.0 - place.y)).times(self.size) * scale;
        (to_edge.x + 0.5).clamp(0.0, 1.0) * (to_edge.y + 0.5).clamp(0.0, 1.0)
    }

    /// The level whose pixels are about `spacing` canvas pixels large.
    fn level_for(spacing: f32) -> f32 {
        spacing.max(1.0).log2()
    }

    /// The mean of a side over a disc of `radius` (in shorter sides) around
    /// `place`.
    fn blurred(&self, side: &SidePicture<'_>, place: Vec2, radius: f32) -> Vec4 {
        let radius_in_pixels = radius * self.shorter_side;
        let level = Self::level_for(radius_in_pixels * 0.35);
        let reach = Vec2::both(radius_in_pixels).over(self.size);
        let mut direction = vec2(1.0, 0.0);
        let mut total = Vec4::TRANSPARENT;
        for index in 0..DISC_POINTS {
            let distance = ((index as f32 + 0.5) / DISC_POINTS as f32).sqrt();
            total = total + side.sample(place + direction.times(reach) * distance, level);
            direction = direction.turned(GOLDEN_TURN.0, GOLDEN_TURN.1);
        }
        total * (1.0 / DISC_POINTS as f32)
    }

    /// Both sides at `leaving_place` and `arriving_place`, dissolved: only what
    /// shows is read.
    fn dissolved(
        &self,
        leaving_place: Vec2,
        arriving_place: Vec2,
        level: f32,
        fraction: f32,
    ) -> Vec4 {
        if fraction <= 0.0 {
            return self.leaving.sample(leaving_place, level);
        }
        if fraction >= 1.0 {
            return self.arriving.sample(arriving_place, level);
        }
        mix_colors(
            self.leaving.sample(leaving_place, level),
            self.arriving.sample(arriving_place, level),
            fraction,
        )
    }

    /// The combined colour of the pixel at `column`, `row`, premultiplied.
    pub(crate) fn combine(&self, column: u32, row: u32) -> Vec4 {
        let place = vec2(column as f32 + 0.5, row as f32 + 0.5).over(self.size);
        let color = match self.style {
            DIP_TO_BLACK => self.dip(column, row, Vec4::BLACK),
            DIP_TO_WHITE => self.dip(column, row, Vec4::WHITE),
            WHITE_FLASH => self.white_flash(column, row),
            LIGHT_FADE => self.light_fade(column, row, place),
            BLUR_DISSOLVE => self.blur_dissolve(place),
            ZOOM_BLUR => self.zoom_blur(place),
            COVER => self.cover(column, row, place),
            REVEAL => self.reveal(column, row, place),
            WHIP_PAN => self.whip_pan(place),
            STRETCH => self.stretch(place),
            SPIN => self.spin(place),
            BLINDS => self.blinds(column, row, place),
            SPLIT_DOORS => self.split_doors(place),
            SLICES => self.slices(place),
            BLINK => self.blink(place),
            PIXELATE => self.pixelate(place),
            GLITCH => self.glitch(place),
            VAPOUR_WIPE => self.vapour_wipe(column, row, place),
            WAVE => self.wave(place),
            HEAT_HAZE => self.heat_haze(place),
            FILM_BURN => self.film_burn(column, row, place),
            SHRINK => self.shrink(place),
            SHAKE => self.shake(place),
            _ => {
                let arrived = self.arrived_part(place);
                mix_colors(
                    self.leaving.pixel(column, row),
                    self.arriving.pixel(column, row),
                    arrived,
                )
            }
        };
        Vec4(color.0.map(|channel| channel.clamp(0.0, 1.0)))
    }

    /// `place` from the canvas's centre, in shorter sides.
    fn offset_from_centre(&self, place: Vec2) -> Vec2 {
        (place - Vec2::both(0.5)).times(self.size) * (1.0 / self.shorter_side)
    }

    // ----- Shapes: a mask between two still pictures -----

    /// How much of the arriving picture shows at `place`.
    fn arrived_part(&self, place: Vec2) -> f32 {
        let eased = ease(self.progress);
        let centred = self.offset_from_centre(place);
        let half = self.size * (0.5 / self.shorter_side);
        // Behind an edge going from 0 to `end`, `softness` wide on each side.
        let behind_edge = |distance: f32, end: f32, softness: f32| {
            let edge = mix(-softness, end + softness, eased);
            1.0 - soft_step(edge - softness, edge + softness, distance)
        };
        match self.style {
            WIPE => behind_edge(along(place, self.step), 1.0, 0.06),
            DIAGONAL_WIPE => {
                let step = vec2(self.step.x - self.step.y, self.step.x + self.step.y) * 0.5;
                behind_edge(along(place, step), 1.0, 0.05)
            }
            CIRCLE_OPEN => behind_edge(centred.length(), half.length(), 0.02),
            CIRCLE_CLOSE => {
                let edge = mix(half.length() + 0.02, -0.02, eased);
                soft_step(edge - 0.02, edge + 0.02, centred.length())
            }
            DIAMOND => behind_edge(centred.x.abs() + centred.y.abs(), half.x + half.y, 0.025),
            CLOCK_WIPE => {
                let angle = centred.x.atan2(-centred.y);
                let clockwise = if angle < 0.0 { angle + TURN } else { angle };
                behind_edge(clockwise / TURN, 1.0, 0.012)
            }
            // NOISE_DISSOLVE
            _ => behind_edge(clouds(centred * 5.0, 11), 1.0, 0.12),
        }
    }

    // ----- Basic and light -----

    /// Through a plain colour.
    fn dip(&self, column: u32, row: u32, middle: Vec4) -> Vec4 {
        if self.progress < 0.5 {
            mix_colors(
                self.leaving.pixel(column, row),
                middle,
                ease(self.progress * 2.0),
            )
        } else {
            mix_colors(
                middle,
                self.arriving.pixel(column, row),
                ease(self.progress * 2.0 - 1.0),
            )
        }
    }

    fn white_flash(&self, column: u32, row: u32) -> Vec4 {
        const PEAK: f32 = 0.35;
        let (color, light) = if self.progress < PEAK {
            let rising = soft_step(0.0, PEAK, self.progress);
            (self.leaving.pixel(column, row), rising * rising)
        } else {
            let falling = 1.0 - soft_step(PEAK, 1.0, self.progress);
            (self.arriving.pixel(column, row), falling * falling)
        };
        let alpha = color.alpha();
        let brightened = color.map_rgb(|channel| (channel * (1.0 + 1.6 * light)).min(alpha));
        mix_colors(brightened, Vec4::WHITE, light)
    }

    fn light_fade(&self, column: u32, row: u32, place: Vec2) -> Vec4 {
        let glow = bell(self.progress);
        let leaving_halo = self.blurred(self.leaving, place, 0.09);
        let arriving_halo = self.blurred(self.arriving, place, 0.09);
        // Bright parts of the arriving picture come first.
        let fraction =
            ease((self.progress * 1.6 - 0.6 * (1.0 - brightness(arriving_halo))).clamp(0.0, 1.0));
        let color = mix_colors(
            self.leaving.pixel(column, row),
            self.arriving.pixel(column, row),
            fraction,
        );
        let halo = mix_colors(leaving_halo, arriving_halo, fraction);
        let strength = glow * (0.25 + 0.9 * soft_step(0.3, 0.85, brightness(halo) + 0.2 * glow));
        let [red, green, blue, _] = halo.0;
        lit(
            color,
            [
                red * strength,
                green * strength * 0.97,
                blue * strength * 0.9,
            ],
        )
    }

    fn film_burn(&self, column: u32, row: u32, place: Vec2) -> Vec4 {
        let progress = self.progress;
        let drift = vec2(progress * 1.4, -progress * 0.6);
        let ragged = clouds(self.offset_from_centre(place) * 2.4 + drift, 41) - 0.5;
        let front = mix(-0.5, 1.5, progress);
        let position = place.x + ragged * 0.6;
        let heat = decoration(progress) * (1.0 - ((position - front).abs() / 0.6).clamp(0.0, 1.0));
        let flicker = 0.9 + 0.1 * hash((progress * 24.0).floor() as i32, 0, 43);
        let color = mix_colors(
            self.leaving.pixel(column, row),
            self.arriving.pixel(column, row),
            soft_step(-0.12, 0.12, front - position),
        );
        // Lit through a warm filter, or the light would turn pink over blue.
        let warmth = soft_step(0.0, 0.5, heat);
        let [red, green, blue, alpha] = color.0;
        let warmed = Vec4([
            red,
            green * (1.0 - 0.3 * warmth),
            blue * (1.0 - 0.8 * warmth),
            alpha,
        ]);
        lit(
            warmed,
            [
                flicker * warmth,
                flicker * 0.88 * soft_step(0.2, 0.85, heat),
                flicker * 0.68 * soft_step(0.5, 1.0, heat),
            ],
        )
    }

    // ----- Blur -----

    fn blur_dissolve(&self, place: Vec2) -> Vec4 {
        let radius = 0.055 * bell(self.progress);
        let fraction = soft_step(0.25, 0.75, self.progress);
        if fraction <= 0.0 {
            return self.blurred(self.leaving, place, radius);
        }
        if fraction >= 1.0 {
            return self.blurred(self.arriving, place, radius);
        }
        mix_colors(
            self.blurred(self.leaving, place, radius),
            self.blurred(self.arriving, place, radius),
            fraction,
        )
    }

    fn zoom_blur(&self, place: Vec2) -> Vec4 {
        // How much larger the leaving picture gets; the arriving one starts
        // smaller by as much.
        const GROWTH: f32 = 2.6;
        let travelled = ease_strongly(self.progress);
        let leaving_zoom = GROWTH.powf(self.step.x * travelled);
        let arriving_zoom = GROWTH.powf(self.step.x * (travelled - 1.0));
        let fraction = soft_step(0.38, 0.62, self.progress);
        let spread = 0.42 * bell(self.progress);
        let from_centre = place - Vec2::both(0.5);
        let spacing = from_centre.times(self.size).length() * spread / LINE_POINTS as f32;
        let level = Self::level_for(spacing / 1.6);
        let mut total = Vec4::TRANSPARENT;
        for index in 0..LINE_POINTS {
            let nearer = 1.0 + spread * ((index as f32 + 0.5) / LINE_POINTS as f32 - 0.5);
            let leaving_place = Vec2::both(0.5) + from_centre * (nearer / leaving_zoom);
            let arriving_place = Vec2::both(0.5) + from_centre * (nearer / arriving_zoom);
            total = total
                + self.dissolved(
                    mirrored(leaving_place),
                    mirrored(arriving_place),
                    level,
                    fraction,
                );
        }
        total * (1.0 / LINE_POINTS as f32)
    }

    fn whip_pan(&self, place: Vec2) -> Vec4 {
        let progress = self.progress;
        let travelled = ease_strongly(progress);
        // The speed, 1 at its highest.
        let speed = 16.0 * progress * progress * (1.0 - progress) * (1.0 - progress);
        let spread = 0.34 * speed;
        let way = self.step.times(self.size).length();
        let level = Self::level_for(spread * way / (LINE_POINTS as f32 * 1.6));
        let mut total = Vec4::TRANSPARENT;
        for index in 0..LINE_POINTS {
            let shift = travelled + spread * ((index as f32 + 0.5) / LINE_POINTS as f32 - 0.5);
            let moved = place - self.step * shift;
            // The arriving picture follows the leaving one on the same strip.
            total = total
                + if along(moved, self.step) >= 0.0 {
                    self.leaving.sample(mirrored(moved), level)
                } else {
                    self.arriving.sample(mirrored(moved + self.step), level)
                };
        }
        total * (1.0 / LINE_POINTS as f32)
    }

    // ----- Movement -----

    fn cover(&self, column: u32, row: u32, place: Vec2) -> Vec4 {
        let eased = ease_strongly(self.progress);
        let moved = place + self.step * (1.0 - eased);
        let arriving = self.arriving.sample(moved, 0.0);
        let ahead = (along(moved, self.step) - 1.0).max(0.0);
        let shadow = SHADOW_STRENGTH
            * (-ahead / SHADOW_REACH).exp()
            * soft_step(0.0, 0.12, self.progress)
            * arriving.alpha();
        let below = darkened(self.leaving.pixel(column, row), shadow.max(0.3 * eased));
        laid_over(arriving, below, self.coverage(moved, 1.0))
    }

    fn reveal(&self, column: u32, row: u32, place: Vec2) -> Vec4 {
        let eased = ease_strongly(self.progress);
        let moved = place - self.step * eased;
        let leaving = self.leaving.sample(moved, 0.0);
        let behind = (-along(moved, self.step)).max(0.0);
        let shadow = SHADOW_STRENGTH
            * (-behind / SHADOW_REACH).exp()
            * (1.0 - soft_step(0.88, 1.0, self.progress))
            * leaving.alpha();
        let below = darkened(
            self.arriving.pixel(column, row),
            shadow.max(0.3 * (1.0 - eased)),
        );
        laid_over(leaving, below, self.coverage(moved, 1.0))
    }

    fn stretch(&self, place: Vec2) -> Vec4 {
        const LONGEST: f32 = 7.0;
        let away_from_middle = (2.0 * self.progress - 1.0).abs();
        let pull = ease(1.0 - away_from_middle);
        let length = 1.0 + (LONGEST - 1.0) * pull * pull;
        let position = along(place, self.step);
        // The leaving picture is held by the side it comes from, the arriving
        // one by the side it goes to.
        let leaving_position = position / length;
        let arriving_position = 1.0 - (1.0 - position) / length;
        self.dissolved(
            place + self.step * (leaving_position - position),
            place + self.step * (arriving_position - position),
            0.0,
            soft_step(0.4, 0.6, self.progress),
        )
    }

    fn spin(&self, place: Vec2) -> Vec4 {
        const ANGLE: f32 = 1.9;
        let travelled = ease_strongly(self.progress);
        let middle = bell(self.progress);
        let spread = 0.4 * middle * middle;
        let fraction = soft_step(0.42, 0.58, self.progress);
        let from_centre = self.offset_from_centre(place) * (1.0 / (1.0 + 0.35 * middle));
        let spacing = from_centre.length() * self.shorter_side * spread / LINE_POINTS as f32;
        let level = Self::level_for(spacing / 1.6);
        let small_turn = spread / LINE_POINTS as f32;
        let (small_sine, small_cosine) = small_turn.sin_cos();
        // The picture turns clockwise: each point is read turned back.
        let first_angle = -ANGLE * travelled - spread * 0.5 + small_turn * 0.5;
        let (sine, cosine) = first_angle.sin_cos();
        let (whole_sine, whole_cosine) = ANGLE.sin_cos();
        let mut turned = from_centre.turned(cosine, sine);
        let to_place = Vec2::both(self.shorter_side).over(self.size);
        let mut total = Vec4::TRANSPARENT;
        for _ in 0..LINE_POINTS {
            let arriving = turned.turned(whole_cosine, whole_sine);
            total = total
                + self.dissolved(
                    mirrored(Vec2::both(0.5) + turned.times(to_place)),
                    mirrored(Vec2::both(0.5) + arriving.times(to_place)),
                    level,
                    fraction,
                );
            turned = turned.turned(small_cosine, small_sine);
        }
        total * (1.0 / LINE_POINTS as f32)
    }

    fn shrink(&self, place: Vec2) -> Vec4 {
        let eased = ease(self.progress);
        let scale = (1.0 - eased).max(0.001);
        let fading = 1.0 - soft_step(0.85, 1.0, self.progress);
        let from_centre = place - Vec2::both(0.5);
        let leaving_place = Vec2::both(0.5) + from_centre * (1.0 / scale);
        let leaving = self
            .leaving
            .sample(leaving_place, Self::level_for(1.0 / scale));
        // The shadow of the shrinking picture, a little below it.
        let half = self.size * (0.5 * scale / self.shorter_side);
        let centred = self.offset_from_centre(place) - vec2(0.0, 0.02);
        let outside = vec2(centred.x.abs(), centred.y.abs()) - half;
        let distance = outside.map(|value| value.max(0.0)).length();
        let shadow = 0.55
            * (-distance / 0.07).exp()
            * soft_step(0.0, 0.1, self.progress)
            * fading
            * leaving.alpha();
        let behind_place = Vec2::both(0.5) + from_centre * (1.0 / (1.12 - 0.12 * eased));
        let below = darkened(
            self.arriving.sample(behind_place, 0.0),
            1.0 - (1.0 - shadow) * (1.0 - 0.4 * (1.0 - eased)),
        );
        laid_over(leaving, below, self.coverage(leaving_place, scale) * fading)
    }

    // ----- Pieces -----

    fn blinds(&self, column: u32, row: u32, place: Vec2) -> Vec4 {
        // Horizontal slats follow one another down the picture, vertical ones
        // across it.
        let across_canvas = if self.step.x > 0.5 { place.y } else { place.x };
        let across = across_canvas * SLAT_COUNT;
        let slat = across.floor().min(SLAT_COUNT - 1.0);
        let inside = across - slat;
        let own_progress = (self.progress * 1.4 - 0.4 * slat / (SLAT_COUNT - 1.0)).clamp(0.0, 1.0);
        let softness = 0.05;
        let edge = mix(-softness, 1.0 + softness, ease(own_progress));
        let arrived = 1.0 - soft_step(edge - softness, edge + softness, inside);
        let shadow = 0.5 * bell(own_progress) * (-(inside - edge).abs() / 0.16).exp();
        darkened(
            mix_colors(
                self.leaving.pixel(column, row),
                self.arriving.pixel(column, row),
                arrived,
            ),
            shadow,
        )
    }

    fn split_doors(&self, place: Vec2) -> Vec4 {
        let eased = ease_strongly(self.progress);
        let from_middle = (place - Vec2::both(0.5)).dot(self.step);
        let door_side = if from_middle < 0.0 { -1.0 } else { 1.0 };
        let opening = eased * 0.5;
        let leaving = self
            .leaving
            .sample(place - self.step * (door_side * opening), 0.0);
        let length = self.size.dot(self.step);
        let door = ((from_middle.abs() - opening) * length + 1.0 - 0.5 * eased).clamp(0.0, 1.0);
        let into_gap = (opening - from_middle.abs()).max(0.0);
        let shadow = SHADOW_STRENGTH
            * (-into_gap / SHADOW_REACH).exp()
            * (1.0 - soft_step(0.8, 1.0, self.progress))
            * leaving.alpha();
        let zoom = 1.1 - 0.1 * eased;
        let behind = Vec2::both(0.5) + (place - Vec2::both(0.5)) * (1.0 / zoom);
        let below = darkened(
            self.arriving.sample(behind, 0.0),
            shadow.max(0.35 * (1.0 - eased)),
        );
        laid_over(leaving, below, door)
    }

    fn slices(&self, place: Vec2) -> Vec4 {
        let across = place.x * STRIP_COUNT;
        let strip = across.floor().min(STRIP_COUNT - 1.0);
        let way = if (strip * 0.5).fract() < 0.25 {
            1.0
        } else {
            -1.0
        };
        let own_progress =
            (self.progress * 1.4 - 0.4 * strip / (STRIP_COUNT - 1.0)).clamp(0.0, 1.0);
        let travelled = ease_strongly(own_progress);
        let leaving_row = place.y - way * travelled;
        let arriving_row = leaving_row + way;
        let leaving_part = (leaving_row.min(1.0 - leaving_row) * self.size.y + 0.5).clamp(0.0, 1.0);
        let color = if leaving_part >= 1.0 {
            self.leaving.sample(vec2(place.x, leaving_row), 0.0)
        } else {
            mix_colors(
                self.arriving.sample(vec2(place.x, arriving_row), 0.0),
                self.leaving.sample(vec2(place.x, leaving_row), 0.0),
                leaving_part,
            )
        };
        let to_seam = (across - strip).min(1.0 - (across - strip));
        darkened(color, 0.35 * bell(own_progress) * (-to_seam / 0.06).exp())
    }

    fn blink(&self, place: Vec2) -> Vec4 {
        let openness = ease((2.0 * self.progress - 1.0).abs());
        let centred = (place - Vec2::both(0.5)) * 2.0;
        let lid = mix(-0.14, 1.95, openness) * (1.0 - 0.36 * centred.x * centred.x);
        let seen = 1.0 - soft_step(lid - 0.12, lid + 0.12, centred.y.abs());
        let radius = 0.02 * (1.0 - openness);
        let side = if self.progress < 0.5 {
            self.leaving
        } else {
            self.arriving
        };
        mix_colors(Vec4::BLACK, self.blurred(side, place, radius), seen)
    }

    // ----- Effects -----

    fn pixelate(&self, place: Vec2) -> Vec4 {
        const LARGEST_SQUARE: f32 = 0.085;
        // The squares grow in steps, so that they do not crawl.
        let steps = (ease(1.0 - (2.0 * self.progress - 1.0).abs()) * 10.0).floor();
        let fraction = soft_step(0.4, 0.6, self.progress);
        let square = (LARGEST_SQUARE * steps * 0.1 * self.shorter_side).max(1.0);
        if steps < 1.0 {
            return self.dissolved(place, place, 0.0, fraction);
        }
        let cell = ((place - Vec2::both(0.5)).times(self.size) * (1.0 / square)).map(f32::floor);
        let middle = Vec2::both(0.5) + ((cell + Vec2::both(0.5)) * square).over(self.size);
        self.dissolved(middle, middle, Self::level_for(square * 0.7), fraction)
    }

    fn glitch(&self, place: Vec2) -> Vec4 {
        let power = bell(self.progress);
        let tick = (self.progress * GLITCH_STEP_COUNT).floor() as i32;
        // Two sizes of bands, moved at each step.
        let large_band = (place.y * GLITCH_BAND_COUNT * 0.3 + hash(tick, 0, 5)).floor() as i32;
        let small_band = (place.y * GLITCH_BAND_COUNT + hash(tick, 1, 5)).floor() as i32;
        let jumps = |band: i32, seed: i32, share: f32, reach: f32| {
            if hash(band, tick, seed) < share * power {
                (hash(band, tick, seed + 1) - 0.5) * reach * power
            } else {
                0.0
            }
        };
        let jump = jumps(large_band, 51, 0.6, 0.16) + jumps(small_band, 61, 0.45, 0.3);
        let split = 0.022 * power * (0.4 + hash(tick, 2, 5)) + jump * 0.12;
        // Each band switches to the arriving picture on its own.
        let switch_after = soft_step(0.25, 0.75, self.progress);
        let side = if hash(large_band, small_band, 71) < switch_after {
            self.arriving
        } else {
            self.leaving
        };
        let read = |shift: f32| side.sample(mirrored(place + vec2(shift, 0.0)), 0.0);
        let (left, middle, right) = (read(jump - split), read(jump), read(jump + split));
        let alpha = left.alpha().max(middle.alpha()).max(right.alpha());
        Vec4([right.0[0], middle.0[1], left.0[2], alpha])
    }

    fn vapour_wipe(&self, column: u32, row: u32, place: Vec2) -> Vec4 {
        const SOFTNESS: f32 = 0.2;
        const RAGGEDNESS: f32 = 0.6;
        let drift = self.step * (-1.1 * self.progress);
        let mist = clouds(self.offset_from_centre(place) * 3.4 + drift, 23) - 0.5;
        let reach = RAGGEDNESS * 0.5 + SOFTNESS;
        // No easing: the mist is thin at first and at the end.
        let edge = mix(-reach, 1.0 + reach, self.progress);
        let position = along(place, self.step) + mist * RAGGEDNESS;
        let arrived = 1.0 - soft_step(edge - SOFTNESS, edge + SOFTNESS, position);
        let color = mix_colors(
            self.leaving.pixel(column, row),
            self.arriving.pixel(column, row),
            arrived,
        );
        let thickness = 4.0 * arrived * (1.0 - arrived);
        let light = 0.34 * thickness * (0.7 + mist);
        lit(color, [light * 0.96, light * 0.98, light])
    }

    fn wave(&self, place: Vec2) -> Vec4 {
        const SOFTNESS: f32 = 0.008;
        const HEIGHT: f32 = 0.055;
        let across = (place - Vec2::both(0.5)).dot(vec2(-self.step.y, self.step.x));
        let ripple = HEIGHT
            * (0.62 * (across * TURN * 2.2 + self.progress * 9.0).sin()
                + 0.38 * (across * TURN * 4.7 - self.progress * 7.0).sin());
        let reach = HEIGHT + SOFTNESS;
        let edge = mix(-reach, 1.0 + reach, ease(self.progress));
        let distance = along(place, self.step) + ripple - edge;
        let shown = decoration(self.progress);
        // Near the edge, the picture is seen through the water.
        let near = (-(distance / 0.09) * (distance / 0.09)).exp();
        let bend = 0.018 * shown * near * (distance * 70.0).sin();
        let bent = place + self.step * bend;
        let color = self.dissolved(
            bent,
            bent,
            0.0,
            1.0 - soft_step(-SOFTNESS, SOFTNESS, distance),
        );
        let gleam = 0.4 * shown * (-(distance / 0.014) * (distance / 0.014)).exp();
        lit(color, [gleam * 0.9, gleam * 0.97, gleam])
    }

    fn heat_haze(&self, place: Vec2) -> Vec4 {
        let power = bell(self.progress);
        let centred = self.offset_from_centre(place);
        let rising = vec2(0.0, self.progress * 5.0);
        let grain = centred.times(vec2(9.0, 5.0)) + rising;
        let bend = vec2(ripple(grain, 31), ripple(grain, 37)) * (0.07 * power * self.shorter_side);
        let bent = mirrored(place + bend.over(self.size));
        let level = Self::level_for(1.0 + 0.004 * power * self.shorter_side);
        self.dissolved(bent, bent, level, soft_step(0.25, 0.75, self.progress))
    }

    fn shake(&self, place: Vec2) -> Vec4 {
        const POINTS: u32 = 6;
        let progress = self.progress;
        let power = bell(progress);
        let shift = vec2(
            (progress * 40.0).sin() * 0.055,
            (progress * 33.0 + 1.0).cos() * 0.045,
        ) * power;
        let speed = vec2(
            (progress * 40.0).cos() * 0.05,
            -(progress * 33.0 + 1.0).sin() * 0.04,
        ) * power;
        let (sine, cosine) = ((progress * 27.0).sin() * 0.06 * power).sin_cos();
        let zoom = 1.0 + 0.2 * power;
        let turned = self.offset_from_centre(place).turned(cosine, sine) * (1.0 / zoom);
        let to_place = Vec2::both(self.shorter_side).over(self.size);
        let level = Self::level_for(speed.length() * self.shorter_side / (POINTS as f32 * 1.6));
        let fraction = soft_step(0.42, 0.58, progress);
        let mut total = Vec4::TRANSPARENT;
        for index in 0..POINTS {
            let instant = (index as f32 + 0.5) / POINTS as f32 - 0.5;
            let moved = turned + shift + speed * instant;
            let read = mirrored(Vec2::both(0.5) + moved.times(to_place));
            total = total + self.dissolved(read, read, level, fraction);
        }
        total * (1.0 / POINTS as f32)
    }
}

/// Lays the transition over the canvas (opaque RGBA), in `blend_mode`.
pub(crate) fn draw_combined(
    canvas_pixels: &mut RgbaImage,
    settings: &CombineSettings,
    leaving: &SidePicture<'_>,
    arriving: &SidePicture<'_>,
    blend_mode: BlendMode,
) {
    let combiner = Combiner::new(settings, leaving, arriving);
    let row_length = canvas_pixels.width() as usize * BYTES_PER_PIXEL;
    canvas_pixels
        .as_mut()
        .par_chunks_exact_mut(row_length)
        .enumerate()
        .for_each(|(row, row_bytes)| {
            let (pixels, _) = row_bytes.as_chunks_mut::<BYTES_PER_PIXEL>();
            for (column, pixel) in pixels.iter_mut().enumerate() {
                let color = combiner.combine(column as u32, row as u32);
                lay_over_pixel(pixel, color, blend_mode);
            }
        });
}

/// Lays a premultiplied colour over an opaque canvas pixel.
fn lay_over_pixel(pixel: &mut [u8; BYTES_PER_PIXEL], color: Vec4, blend_mode: BlendMode) {
    let alpha = color.alpha();
    if alpha <= 0.0 {
        return;
    }
    for (channel, value) in pixel.iter_mut().take(3).enumerate() {
        let backdrop = f32::from(*value) / FULL_CHANNEL;
        let laid = match blend_mode {
            BlendMode::Normal => color.0[channel],
            _ => {
                let straight = (color.0[channel] / alpha).clamp(0.0, 1.0);
                blend_channel(blend_mode, backdrop, straight) * alpha
            }
        };
        *value = ((laid + backdrop * (1.0 - alpha)) * FULL_CHANNEL)
            .round()
            .clamp(0.0, FULL_CHANNEL) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::super::CombinedMoment;
    use super::*;
    use image::Rgba;
    use kadr_core::media_asset::PictureSize;
    use kadr_core::transition::TransitionStyle;

    const WIDTH: u32 = 64;
    const HEIGHT: u32 = 36;

    fn leaving_picture() -> RgbaImage {
        RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
            Rgba([200, (x * 3) as u8, (y * 5) as u8, 255])
        })
    }

    fn arriving_picture() -> RgbaImage {
        RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
            Rgba([(y * 4) as u8, 60, (255 - x * 3) as u8, 255])
        })
    }

    /// `style` at `progress` between the two pictures, over a green canvas.
    fn drawn(
        style: TransitionStyle,
        progress: f32,
        leaving: &RgbaImage,
        arriving: &RgbaImage,
    ) -> RgbaImage {
        let settings = CombinedMoment::new(style, progress)
            .unwrap()
            .settings(PictureSize {
                width_in_pixels: WIDTH,
                height_in_pixels: HEIGHT,
            });
        let mut canvas = RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([0, 255, 0, 255]));
        draw_combined(
            &mut canvas,
            &settings,
            &SidePicture::new(leaving, 6),
            &SidePicture::new(arriving, 6),
            BlendMode::Normal,
        );
        canvas
    }

    fn largest_difference(found: &RgbaImage, expected: &RgbaImage) -> u8 {
        found
            .as_raw()
            .iter()
            .zip(expected.as_raw())
            .map(|(found, expected)| found.abs_diff(*expected))
            .max()
            .unwrap()
    }

    fn combined_styles() -> impl Iterator<Item = TransitionStyle> {
        TransitionStyle::all().filter(|&style| CombinedMoment::new(style, 0.0).is_some())
    }

    #[test]
    fn every_style_starts_on_one_picture_and_ends_on_the_other() {
        let (leaving, arriving) = (leaving_picture(), arriving_picture());
        for style in combined_styles() {
            let first = drawn(style, 0.0, &leaving, &arriving);
            assert!(
                largest_difference(&first, &leaving) <= 1,
                "{style:?} does not start on the leaving picture"
            );
            let last = drawn(style, 1.0, &leaving, &arriving);
            assert!(
                largest_difference(&last, &arriving) <= 1,
                "{style:?} does not end on the arriving picture"
            );
        }
    }

    #[test]
    fn every_style_changes_the_picture_on_the_way() {
        let (leaving, arriving) = (leaving_picture(), arriving_picture());
        for style in combined_styles() {
            let halfway = drawn(style, 0.5, &leaving, &arriving);
            assert!(largest_difference(&halfway, &leaving) > 40, "{style:?}");
            assert!(largest_difference(&halfway, &arriving) > 20, "{style:?}");
        }
    }

    #[test]
    fn a_picture_alone_appears_over_what_is_below_and_leaves_it() {
        // Nothing before the clip: the canvas (green) shows at first, whole.
        let nothing = RgbaImage::new(WIDTH, HEIGHT);
        let arriving = arriving_picture();
        let green = RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([0, 255, 0, 255]));
        for style in combined_styles() {
            let first = drawn(style, 0.0, &nothing, &arriving);
            assert!(largest_difference(&first, &green) <= 1, "{style:?}");
            let last = drawn(style, 1.0, &nothing, &arriving);
            assert!(largest_difference(&last, &arriving) <= 1, "{style:?}");
            let gone = drawn(style, 1.0, &arriving, &nothing);
            assert!(largest_difference(&gone, &green) <= 1, "{style:?}");
        }
    }

    #[test]
    fn a_dip_to_black_is_black_halfway() {
        let (leaving, arriving) = (leaving_picture(), arriving_picture());
        let halfway = drawn(TransitionStyle::DipToBlack, 0.5, &leaving, &arriving);
        assert!(halfway.pixels().all(|pixel| pixel.0 == [0, 0, 0, 255]));
    }

    #[test]
    fn noise_is_the_same_everywhere_and_covers_its_range() {
        // Checked by hand once against the shader: a change here must be made
        // there too.
        assert_eq!(hash(0, 0, 0), 0.0);
        let values: Vec<f32> = (0..500).map(|index| hash(index, -index, 3)).collect();
        assert!(values.iter().all(|value| (0.0..1.0).contains(value)));
        assert!(values.iter().any(|value| *value < 0.05));
        assert!(values.iter().any(|value| *value > 0.95));
    }
}

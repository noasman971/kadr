//! The moving tiles of an interface's text lists: a few words in a template, a
//! look, an animation or a font, playing again and again (decision record 0155).
//!
//! A tile plays like the title itself would, on a short clip: it appears, stays
//! a moment (its loop playing), disappears, and after a pause starts again
//! ([`TextTile::cycle`]). Its letters fill the tile whatever the template's
//! size on a canvas.

use std::sync::{Mutex, PoisonError};

use image::RgbaImage;
use kadr_core::clip::{TextContent, TextStyle};
use kadr_core::media_asset::PictureSize;
use kadr_core::text_animation::{TextAnimation, TextAnimationSet};
use kadr_core::time::TimeSpan;

use crate::fonts::with_shared_rasterizer;

/// The most of a tile its words (and their box) take, sideways and upwards.
const WIDEST_WORDS: f32 = 0.86;
const TALLEST_WORDS: f32 = 0.7;
/// The largest letters, as a fraction of the tile's height.
const LARGEST_LETTERS: f32 = 0.46;
/// How long the words stay before they leave.
const STAY: TimeSpan = TimeSpan::from_milliseconds(1000);
/// The shortest stay of a text with a loop, for the loop to be seen.
const STAY_WITH_A_LOOP: TimeSpan = TimeSpan::from_milliseconds(2200);
/// How long the tile stays empty once the words have left.
const PAUSE: TimeSpan = TimeSpan::from_milliseconds(250);
/// The font size words are measured at.
const MEASURED_FONT_SIZE: f32 = 100.0;
/// How many fitted looks are kept: those of a long list.
const KEPT_FITS: usize = 64;

/// How long a tile's animation takes to start again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileCycle {
    /// The time from one start to the next.
    pub duration: TimeSpan,
    /// A moment when all the words show: the one to draw for a still tile.
    pub whole_at: TimeSpan,
}

/// A few words to draw on a tile.
#[derive(Debug, Clone, PartialEq)]
pub struct TextTile {
    content: TextContent,
    size: PictureSize,
}

impl TextTile {
    /// A tile of `size` showing `text` in `look` (whose size does not matter:
    /// the words fill the tile), moving as `animations` say.
    pub fn new(
        text: &str,
        look: &TextStyle,
        animations: &TextAnimationSet,
        size: PictureSize,
    ) -> Self {
        let mut content = TextContent::new(text, TimeSpan::ZERO, fitted_look(text, look, size));
        content.entry_animation = animations.entry;
        content.loop_animation = animations.looping;
        content.exit_animation = animations.exit;
        content.duration = played_duration(animations);
        Self { content, size }
    }

    /// How long the tile takes to start again; `None` when nothing moves.
    pub fn cycle(&self) -> Option<TileCycle> {
        cycle_of(&self.content.animations())
    }

    /// The tile at `time`, on a transparent ground. The animation starts again
    /// at the end of each cycle: `time` may just grow.
    pub fn draw_at(&self, time: TimeSpan) -> RgbaImage {
        let moment = match self.cycle() {
            Some(cycle) => {
                let time_in_cycle =
                    TimeSpan::from_ticks(time.ticks() % cycle.duration.ticks().max(1));
                if self.has_an_edge() && time_in_cycle >= self.content.duration {
                    return RgbaImage::new(self.size.width_in_pixels, self.size.height_in_pixels);
                }
                self.content.animation_at(time_in_cycle)
            }
            None => self.content.animation_at(TimeSpan::ZERO),
        };
        with_shared_rasterizer(|rasterizer| {
            kadr_render::draw_text_tile(
                rasterizer,
                &self.content.text,
                &self.content.style,
                moment,
                self.size,
            )
        })
    }

    fn has_an_edge(&self) -> bool {
        self.content.entry_animation.is_some() || self.content.exit_animation.is_some()
    }
}

/// How long a tile playing `animations` takes to start again; `None` when
/// nothing moves.
pub fn cycle_of(animations: &TextAnimationSet) -> Option<TileCycle> {
    if animations.is_empty() {
        return None;
    }
    if let (None, Some(looping), None) = (animations.entry, animations.looping, animations.exit) {
        // A loop alone never stops: it ends where it starts.
        return Some(TileCycle {
            duration: looping.period,
            whole_at: TimeSpan::ZERO,
        });
    }
    let pause = if animations.exit.is_some() {
        PAUSE
    } else {
        TimeSpan::ZERO
    };
    Some(TileCycle {
        duration: played_duration(animations) + pause,
        whole_at: duration_of(animations.entry),
    })
}

/// How long the clip a tile plays would be.
fn played_duration(animations: &TextAnimationSet) -> TimeSpan {
    let stay = match animations.looping {
        // Long enough for a loop alone to never end.
        Some(looping) if animations.entry.is_none() && animations.exit.is_none() => {
            looping.period + looping.period
        }
        Some(_) => STAY_WITH_A_LOOP,
        None => STAY,
    };
    duration_of(animations.entry) + stay + duration_of(animations.exit)
}

fn duration_of(edge: Option<TextAnimation>) -> TimeSpan {
    edge.map_or(TimeSpan::ZERO, |animation| animation.duration)
}

/// `look` at the size where `text`, with its box, fills a tile.
fn fitted_look(text: &str, look: &TextStyle, tile_size: PictureSize) -> TextStyle {
    static LAST_FITS: Mutex<Vec<(String, TextStyle, PictureSize, TextStyle)>> =
        Mutex::new(Vec::new());
    let mut fits = LAST_FITS.lock().unwrap_or_else(PoisonError::into_inner);
    let known = fits
        .iter()
        .find(|(words, style, size, _)| words == text && style == look && *size == tile_size);
    if let Some((_, _, _, fitted)) = known {
        return fitted.clone();
    }
    let measured = look.scaled_by(MEASURED_FONT_SIZE / look.font_size_in_pixels.max(1.0));
    let (width, height) =
        with_shared_rasterizer(|rasterizer| rasterizer.size_of_lines(text, &measured));
    let around = measured.background.map_or(0.0, |background| {
        2.0 * background.padding_in_pixels.max(0.0)
    }) + measured
        .outline
        .map_or(0.0, |outline| 2.0 * outline.width_in_pixels.max(0.0));
    let (tile_width, tile_height) = (
        tile_size.width_in_pixels as f32,
        tile_size.height_in_pixels as f32,
    );
    let factor = (tile_width * WIDEST_WORDS / (width + around).max(1.0))
        .min(tile_height * TALLEST_WORDS / (height + around).max(1.0))
        .min(tile_height * LARGEST_LETTERS / MEASURED_FONT_SIZE);
    let fitted = measured.scaled_by(factor);
    if fits.len() >= KEPT_FITS {
        fits.remove(0);
    }
    fits.push((text.to_string(), look.clone(), tile_size, fitted.clone()));
    fitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_templates::text_templates;
    use kadr_core::text_animation::{TextLoopAnimation, TextLoopStyle};

    const TILE: PictureSize = PictureSize {
        width_in_pixels: 300,
        height_in_pixels: 160,
    };

    fn has_ink(picture: &RgbaImage) -> bool {
        picture.pixels().any(|pixel| pixel[3] > 100)
    }

    #[test]
    fn every_template_shows_whole_words_that_come_and_go() {
        for template in text_templates() {
            let canvas = PictureSize {
                width_in_pixels: 1080,
                height_in_pixels: 1920,
            };
            let look = template.style_for("Sample", canvas);
            let tile = TextTile::new("Sample", &look, &template.animations, TILE);
            let cycle = tile.cycle().unwrap();
            assert!(cycle.whole_at < cycle.duration);
            let whole = tile.draw_at(cycle.whole_at);
            assert_eq!(whole.dimensions(), (300, 160));
            assert!(has_ink(&whole), "{} shows nothing", template.id);
            let last_moment = TimeSpan::from_ticks(cycle.duration.ticks() - 1);
            assert!(!has_ink(&tile.draw_at(last_moment)), "{}", template.id);
            // The next cycle plays the same pictures.
            assert_eq!(tile.draw_at(cycle.duration + cycle.whole_at), whole);
        }
    }

    #[test]
    fn a_loop_alone_ends_where_it_starts() {
        let looping = TextLoopAnimation {
            style: TextLoopStyle::Float,
            period: TimeSpan::from_whole_seconds(2),
        };
        let animations = TextAnimationSet {
            looping: Some(looping),
            ..TextAnimationSet::default()
        };
        let tile = TextTile::new("Loop", &TextStyle::default(), &animations, TILE);
        assert_eq!(tile.cycle().unwrap().duration, looping.period);
        let start = tile.draw_at(TimeSpan::ZERO);
        assert_eq!(tile.draw_at(looping.period), start);
        assert_ne!(tile.draw_at(TimeSpan::from_milliseconds(500)), start);
    }

    #[test]
    fn a_still_look_fills_its_tile_and_does_not_move() {
        let look = TextStyle::default();
        let tile = TextTile::new(
            "Un titre plus long",
            &look,
            &TextAnimationSet::default(),
            TILE,
        );
        assert_eq!(tile.cycle(), None);
        let picture = tile.draw_at(TimeSpan::from_whole_seconds(5));
        let columns: Vec<u32> = picture
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[3] > 100)
            .map(|(column, _, _)| column)
            .collect();
        let (left, right) = (columns.iter().min().unwrap(), columns.iter().max().unwrap());
        let width = (right - left) as f32;
        assert!((0.8..=0.9).contains(&(width / 300.0)), "{width}");
    }
}

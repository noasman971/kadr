//! Turning the words of a text clip into a picture.
//!
//! Text is laid out and rasterised by `cosmic-text` (shaping with HarfBuzz rules,
//! anti-aliased glyphs), into a transparent RGBA picture just large enough for
//! the text and its effects. The picture is then drawn like any other layer, at
//! its native size (one picture pixel per canvas pixel, before the clip's own
//! scale), its centre on the text's centre whatever effects surround it.
//!
//! Kadr brings its own fonts (`font_library.rs`), Inter first, so a title in
//! one of them looks the same everywhere. The system's fonts serve the other
//! families the user picks, and the characters the bundled fonts lack (emoji,
//! many scripts).
//!
//! The style's letter case changes only what is drawn. **Bold** and
//! **italic** use the font's own faces when it has them (Inter's weight axis
//! gives it a real bold); otherwise `cosmic-text` slants the letters for
//! italics, and the letters are thickened here for bold
//! ([`TextRasterizer::font_face_support`] tells which). The outline, shadow,
//! glow and background box are drawn under the letters.
//!
//! A text is laid out once and kept (`text_layout.rs`), then drawn in a
//! [`TextPose`] (`text_drawing.rs`): each letter, word or line moved, turned,
//! faded by its animation. A still text goes the same way, with nothing moved,
//! so an animation ends exactly on the still picture.

use std::sync::Arc;

use cosmic_text::{Buffer, Color as TextColor};
use image::{Rgba, RgbaImage};
use kadr_core::clip::TextStyle;

use crate::font_library::{self, FontFaceSupport, FontSet, Fonts};
use crate::text_drawing::{DrawingBuffers, draw_text};
use crate::text_layout::{self, TextLayout};
use crate::text_motion::TextPose;

/// Line height as a multiple of the font size.
pub(crate) const LINE_HEIGHT_RATIO: f32 = 1.2;
/// Empty space around the text, as a fraction of the font size, so glyphs that
/// overhang their advance (italics, accents) are not cut.
pub(crate) const MARGIN_RATIO: f32 = 0.15;
/// How many texts are kept laid out: those of a busy frame, or of the tiles an
/// interface shows.
const KEPT_LAYOUTS: usize = 24;

/// Lays out and rasterises texts. Keep one and reuse it: it remembers the texts
/// it laid out, which makes an animated title fast to draw.
pub struct TextRasterizer {
    pub(crate) fonts: Fonts,
    /// The texts laid out last, the most recent at the end.
    layouts: Vec<KeptLayout>,
    buffers: DrawingBuffers,
    /// Pretends that no font has a bold face (tests).
    #[cfg(test)]
    makes_every_bold: bool,
}

struct KeptLayout {
    text: String,
    style: TextStyle,
    layout: Arc<TextLayout>,
}

impl Default for TextRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for TextRasterizer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TextRasterizer")
    }
}

impl TextRasterizer {
    /// Makes a rasteriser with Kadr's own fonts. The system's fonts are looked
    /// for, once per program, when a text first needs one of them.
    pub fn new() -> Self {
        Self {
            fonts: Fonts::new(),
            layouts: Vec::new(),
            buffers: DrawingBuffers::default(),
            #[cfg(test)]
            makes_every_bold: false,
        }
    }

    /// Whether a font of this family is available (bundled or installed).
    pub fn has_font_family(&self, family: &str) -> bool {
        font_library::has_font_family(family)
    }

    /// Which faces `family` has: whether bold and italic are the font's own
    /// or made by Kadr. A family that is not installed is drawn in Inter,
    /// whose faces are used: nothing is made then.
    pub fn font_face_support(&self, family: &str) -> FontFaceSupport {
        font_library::font_face_support(family)
    }

    /// Draws `text` in `style` on a transparent picture just large enough for it
    /// and its effects (plus a small margin). Line breaks in `text` start new
    /// lines; lines are not wrapped.
    pub fn rasterize(&mut self, text: &str, style: &TextStyle) -> RgbaImage {
        self.rasterize_posed(text, style, TextPose::Still)
    }

    /// Like [`TextRasterizer::rasterize`], at one moment of an animation. The
    /// middle of the picture is the middle of the still text: the picture is
    /// larger, by as much on both sides, when letters fly outside it.
    pub fn rasterize_posed(&mut self, text: &str, style: &TextStyle, pose: TextPose) -> RgbaImage {
        let layout = self.layout_of(text, style);
        draw_text(&layout, style, pose, &mut self.buffers)
    }

    /// The size of the picture [`TextRasterizer::rasterize`] makes, without
    /// drawing it: width, then height.
    pub fn picture_size(&mut self, text: &str, style: &TextStyle) -> (u32, u32) {
        self.layout_of(text, style).picture_size()
    }

    /// The size of the lines of `text` in `style`, in canvas pixels: the
    /// widest line's width from its first letter to its last, and the height of
    /// them all, without the effects around them.
    pub fn size_of_lines(&mut self, text: &str, style: &TextStyle) -> (f32, f32) {
        let shown_text = style.letter_case.applied_to(text);
        let thickens_letters = style.is_bold && !self.has_bold_face(&style.font_family);
        let fonts = self.fonts.font_set_for(&shown_text, &style.font_family);
        text_layout::size_of_lines(fonts, &shown_text, style, thickens_letters)
    }

    /// The layout of `text` in `style`, made now or kept from before.
    fn layout_of(&mut self, text: &str, style: &TextStyle) -> Arc<TextLayout> {
        let known = self
            .layouts
            .iter()
            .position(|kept| kept.text == text && kept.style == *style);
        if let Some(index) = known {
            let kept = self.layouts.remove(index);
            let layout = kept.layout.clone();
            self.layouts.push(kept);
            return layout;
        }
        let shown_text = style.letter_case.applied_to(text);
        let thickens_letters = style.is_bold && !self.has_bold_face(&style.font_family);
        let fonts = self.fonts.font_set_for(&shown_text, &style.font_family);
        let layout = Arc::new(TextLayout::of(fonts, &shown_text, style, thickens_letters));
        if self.layouts.len() >= KEPT_LAYOUTS {
            self.layouts.remove(0);
        }
        self.layouts.push(KeptLayout {
            text: text.to_string(),
            style: style.clone(),
            layout: layout.clone(),
        });
        layout
    }

    fn has_bold_face(&self, family: &str) -> bool {
        #[cfg(test)]
        if self.makes_every_bold {
            return false;
        }
        self.font_face_support(family).has_bold_face
    }
}

impl FontSet {
    /// Draws one glyph in `color`, its alpha included (`cosmic-text` passes only
    /// the glyph's coverage), calling `plot` with each pixel relative to the
    /// glyph's position.
    pub(crate) fn draw_glyph(
        &mut self,
        cache_key: cosmic_text::CacheKey,
        color: TextColor,
        mut plot: impl FnMut(i32, i32, TextColor),
    ) {
        let alpha_factor = f32::from(color.a()) / 255.0;
        self.glyph_cache
            .with_pixels(&mut self.font_system, cache_key, color, |x, y, drawn| {
                let alpha = (f32::from(drawn.a()) * alpha_factor).round() as u8;
                plot(
                    x,
                    y,
                    TextColor::rgba(drawn.r(), drawn.g(), drawn.b(), alpha),
                );
            });
    }
}

/// Width of the widest line and total height of the laid-out text.
pub(crate) fn measure(buffer: &Buffer) -> (f32, f32) {
    buffer
        .layout_runs()
        .fold((0.0_f32, 0.0_f32), |(width, height), run| {
            (
                width.max(run.line_w),
                height.max(run.line_top + run.line_height),
            )
        })
}

/// Blends one glyph pixel (straight alpha) over the picture, ignoring pixels
/// outside it.
pub(crate) fn blend_glyph_pixel(picture: &mut RgbaImage, column: i32, row: i32, color: TextColor) {
    let (Ok(column), Ok(row)) = (u32::try_from(column), u32::try_from(row)) else {
        return;
    };
    if column >= picture.width() || row >= picture.height() || color.a() == 0 {
        return;
    }
    let destination = picture.get_pixel_mut(column, row);
    let source_alpha = f32::from(color.a()) / 255.0;
    let destination_alpha = f32::from(destination[3]) / 255.0;
    let result_alpha = source_alpha + destination_alpha * (1.0 - source_alpha);
    let blend_channel = |source: u8, destination: u8| {
        let mixed = f32::from(source) * source_alpha
            + f32::from(destination) * destination_alpha * (1.0 - source_alpha);
        (mixed / result_alpha).round().clamp(0.0, 255.0) as u8
    };
    *destination = Rgba([
        blend_channel(color.r(), destination[0]),
        blend_channel(color.g(), destination[1]),
        blend_channel(color.b(), destination[2]),
        (result_alpha * 255.0).round() as u8,
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font_library::BUNDLED_FONT_FAMILY;
    use kadr_core::clip::TextAlignment;
    use kadr_core::color::Color;
    use kadr_core::text_animation::{TextAnimationStyle, TextLoopStyle};

    fn appearing(style: TextAnimationStyle, shown_fraction: f32) -> TextPose {
        TextPose::Edge {
            style,
            shown_fraction,
        }
    }

    fn style(font_family: &str, alignment: TextAlignment) -> TextStyle {
        TextStyle {
            font_family: font_family.to_string(),
            font_size_in_pixels: 64.0,
            color: Color::WHITE,
            alignment,
            ..TextStyle::default()
        }
    }

    /// The columns and rows covered by visible pixels: (left, right, top, bottom).
    fn visible_bounds(
        picture: &RgbaImage,
        rows: std::ops::Range<u32>,
    ) -> Option<(u32, u32, u32, u32)> {
        let mut bounds: Option<(u32, u32, u32, u32)> = None;
        for (column, row, pixel) in picture.enumerate_pixels() {
            if pixel[3] > 128 && rows.contains(&row) {
                bounds = Some(match bounds {
                    None => (column, column, row, row),
                    Some((left, right, top, bottom)) => (
                        left.min(column),
                        right.max(column),
                        top.min(row),
                        bottom.max(row),
                    ),
                });
            }
        }
        bounds
    }

    #[test]
    fn text_is_drawn_opaque_on_a_transparent_picture() {
        let mut rasterizer = TextRasterizer::new();
        let picture =
            rasterizer.rasterize("Kadr", &style(BUNDLED_FONT_FAMILY, TextAlignment::Center));

        assert!(
            picture.width() > picture.height(),
            "{:?}",
            picture.dimensions()
        );
        assert!(picture.height() >= 64);
        assert_eq!(picture.get_pixel(0, 0)[3], 0, "the margin is transparent");
        let opaque_pixels = picture.pixels().filter(|pixel| pixel[3] == 255).count();
        assert!(opaque_pixels > 500, "{opaque_pixels} opaque pixels");
        assert!(
            picture
                .pixels()
                .filter(|pixel| pixel[3] > 0)
                .all(|pixel| pixel[0] == 255)
        );
    }

    #[test]
    fn a_typed_on_text_shows_its_first_letters_in_place() {
        let mut rasterizer = TextRasterizer::new();
        let text_style = style(BUNDLED_FONT_FAMILY, TextAlignment::Left);
        let whole = rasterizer.rasterize("AAAA", &text_style);
        let half = rasterizer.rasterize_posed(
            "AAAA",
            &text_style,
            appearing(TextAnimationStyle::TypeOn, 0.5),
        );
        let nothing = rasterizer.rasterize_posed(
            "AAAA",
            &text_style,
            appearing(TextAnimationStyle::TypeOn, 0.0),
        );
        assert_eq!(
            half.dimensions(),
            whole.dimensions(),
            "the layout never moves"
        );
        assert!(nothing.pixels().all(|pixel| pixel[3] == 0));
        // The two letters shown are exactly those of the whole text, on the left.
        let all_rows = 0..whole.height();
        let (_, whole_right, _, _) = visible_bounds(&whole, all_rows.clone()).unwrap();
        let (half_left, half_right, _, _) = visible_bounds(&half, all_rows.clone()).unwrap();
        assert_eq!(half_left, visible_bounds(&whole, all_rows).unwrap().0);
        assert!(
            half_right < whole_right * 6 / 10,
            "{half_right} vs {whole_right}"
        );
        for (shown, full) in half.pixels().zip(whole.pixels()) {
            assert!(shown[3] == 0 || shown == full);
        }
    }

    #[test]
    fn words_appear_one_after_another_across_lines() {
        let mut rasterizer = TextRasterizer::new();
        let text_style = style(BUNDLED_FONT_FAMILY, TextAlignment::Left);
        let visible_pixels = |shown_fraction| {
            rasterizer
                .rasterize_posed(
                    "one two
three four",
                    &text_style,
                    appearing(TextAnimationStyle::WordByWord, shown_fraction),
                )
                .pixels()
                .filter(|pixel| pixel[3] > 0)
                .count()
        };
        let counts = [0.0, 0.25, 0.5, 0.75, 1.0].map(visible_pixels);
        assert_eq!(counts[0], 0);
        assert!(
            counts.windows(2).all(|pair| pair[0] < pair[1]),
            "{counts:?}"
        );
        // Half the words: the first line only.
        let first_line_only = rasterizer.rasterize_posed(
            "one two
three four",
            &text_style,
            appearing(TextAnimationStyle::WordByWord, 0.5),
        );
        let line_height = (64.0 * LINE_HEIGHT_RATIO) as u32;
        assert!(visible_bounds(&first_line_only, line_height..first_line_only.height()).is_none());
    }

    #[test]
    fn the_same_text_always_gives_the_same_picture() {
        let mut rasterizer = TextRasterizer::new();
        let text_style = style(BUNDLED_FONT_FAMILY, TextAlignment::Left);
        assert_eq!(
            rasterizer.rasterize("Same", &text_style),
            rasterizer.rasterize("Same", &text_style)
        );
    }

    #[test]
    fn a_short_centred_line_sits_in_the_middle_of_a_long_one() {
        let mut rasterizer = TextRasterizer::new();
        let picture = rasterizer.rasterize(
            "A much longer first line\nshort",
            &style(BUNDLED_FONT_FAMILY, TextAlignment::Center),
        );
        let line_height = (64.0 * LINE_HEIGHT_RATIO) as u32;
        let second_line_rows = picture.height() - line_height..picture.height();
        let (left, right, _, _) = visible_bounds(&picture, second_line_rows).unwrap();
        let line_middle = (left + right) / 2;
        let picture_middle = picture.width() / 2;
        assert!(
            line_middle.abs_diff(picture_middle) < 10,
            "line middle {line_middle}, picture middle {picture_middle}"
        );
        assert!(left > 100, "the short line must not start at the left edge");
    }

    #[test]
    fn the_default_style_uses_the_bundled_inter_font() {
        let mut rasterizer = TextRasterizer::new();
        assert!(rasterizer.has_font_family(BUNDLED_FONT_FAMILY));
        assert!(rasterizer.has_font_family("inter"));
        assert!(!rasterizer.has_font_family("No Such Font Family"));
        // A family nobody has is drawn in Inter, on every computer.
        let inter = rasterizer.rasterize("Kadr", &style(BUNDLED_FONT_FAMILY, TextAlignment::Left));
        let unknown =
            rasterizer.rasterize("Kadr", &style("No Such Font Family", TextAlignment::Left));
        assert_eq!(inter, unknown);
    }

    fn styled(change: impl FnOnce(&mut TextStyle)) -> TextStyle {
        let mut text_style = style(BUNDLED_FONT_FAMILY, TextAlignment::Center);
        change(&mut text_style);
        text_style
    }

    /// The mean column and row of the pixels `wanted` picks.
    fn centroid(picture: &RgbaImage, wanted: impl Fn(&Rgba<u8>) -> bool) -> (f32, f32) {
        let (mut sum_x, mut sum_y, mut count) = (0.0, 0.0, 0.0);
        for (column, row, pixel) in picture.enumerate_pixels() {
            if wanted(pixel) {
                sum_x += column as f32;
                sum_y += row as f32;
                count += 1.0;
            }
        }
        (sum_x / count, sum_y / count)
    }

    fn is_white(pixel: &Rgba<u8>) -> bool {
        pixel[3] == 255 && pixel[0] > 240 && pixel[1] > 240
    }

    fn is_dark(pixel: &Rgba<u8>) -> bool {
        pixel[3] > 200 && pixel[0] < 40 && pixel[1] < 40 && pixel[2] < 40
    }

    #[test]
    fn effects_surround_the_letters_and_keep_them_centred() {
        use kadr_core::text_style::{TextBackground, TextGlow, TextOutline, TextShadow};
        let mut rasterizer = TextRasterizer::new();
        let plain = rasterizer.rasterize("Kadr", &styled(|_| {}));
        let everything = styled(|text_style| {
            text_style.outline = Some(TextOutline {
                color: Color::BLACK,
                width_in_pixels: 4.0,
            });
            text_style.shadow = Some(TextShadow {
                color: Color::from_rgb(0, 0, 0),
                offset_x_in_pixels: 12.0,
                offset_y_in_pixels: 12.0,
                softness_in_pixels: 0.0,
            });
            text_style.glow = Some(TextGlow {
                color: Color::from_rgb(0, 200, 255),
                radius_in_pixels: 20.0,
                strength: 1.0,
            });
            text_style.background = Some(TextBackground {
                color: Color::from_hex("#20202080").unwrap(),
                padding_in_pixels: 10.0,
                corner_radius_in_pixels: 12.0,
            });
        });
        let picture = rasterizer.rasterize("Kadr", &everything);
        assert!(picture.width() >= plain.width() + 2 * 20);
        // The white letters stay in the middle of the picture: the effects add
        // the same margin on both sides.
        let (plain_x, plain_y) = centroid(&plain, is_white);
        let (styled_x, styled_y) = centroid(&picture, is_white);
        let picture_middle = (picture.width() as f32 / 2.0, picture.height() as f32 / 2.0);
        let plain_middle = (plain.width() as f32 / 2.0, plain.height() as f32 / 2.0);
        assert!((styled_x - picture_middle.0 - (plain_x - plain_middle.0)).abs() < 1.0);
        assert!((styled_y - picture_middle.1 - (plain_y - plain_middle.1)).abs() < 1.0);
        // The glow's colour is there, fading: many levels of it.
        let glow_levels: std::collections::BTreeSet<u8> = picture
            .pixels()
            .filter(|pixel| u16::from(pixel[2]) > u16::from(pixel[0]) + 50)
            .map(|pixel| pixel[3])
            .collect();
        assert!(glow_levels.len() > 30, "{} levels", glow_levels.len());
        // The rounded box leaves the corners of the picture empty.
        assert_eq!(picture.get_pixel(0, 0)[3], 0);
    }

    #[test]
    fn a_hard_shadow_falls_where_its_offset_says() {
        use kadr_core::text_style::TextShadow;
        let mut rasterizer = TextRasterizer::new();
        let picture = rasterizer.rasterize(
            "Kadr",
            &styled(|text_style| {
                text_style.shadow = Some(TextShadow {
                    color: Color::BLACK,
                    offset_x_in_pixels: 10.0,
                    offset_y_in_pixels: -6.0,
                    softness_in_pixels: 0.0,
                });
            }),
        );
        let (letters_x, letters_y) = centroid(&picture, is_white);
        let shadow = centroid(&picture, |pixel| pixel[3] > 128 && pixel[0] < 100);
        // The visible shadow is the part the letters do not cover: its middle
        // is pushed further than the offset, in the same direction.
        assert!(shadow.0 > letters_x + 5.0, "{shadow:?} vs {letters_x}");
        assert!(shadow.1 < letters_y - 2.0, "{shadow:?} vs {letters_y}");
    }

    #[test]
    fn bold_italic_underline_and_case_change_the_letters() {
        let mut rasterizer = TextRasterizer::new();
        let ink = |picture: &RgbaImage| picture.pixels().filter(|pixel| pixel[3] > 128).count();
        let plain = rasterizer.rasterize("Kadr", &styled(|_| {}));
        let bold = rasterizer.rasterize("Kadr", &styled(|text_style| text_style.is_bold = true));
        let italic =
            rasterizer.rasterize("Kadr", &styled(|text_style| text_style.is_italic = true));
        assert!(
            ink(&bold) > ink(&plain) * 11 / 10,
            "{} vs {}",
            ink(&bold),
            ink(&plain)
        );
        assert_ne!(italic, plain);
        let support = rasterizer.font_face_support(BUNDLED_FONT_FAMILY);
        assert!(support.is_installed && support.has_bold_face && !support.has_italic_face);
        assert!(
            !rasterizer
                .font_face_support("No Such Font Family")
                .is_installed
        );

        let shouted = rasterizer.rasterize(
            "kadr",
            &styled(|text_style| {
                text_style.letter_case = kadr_core::text_style::LetterCase::Uppercase
            }),
        );
        assert_eq!(shouted, rasterizer.rasterize("KADR", &styled(|_| {})));

        let underlined = rasterizer.rasterize(
            "Kadr is here",
            &styled(|text_style| text_style.is_underlined = true),
        );
        // One row under the letters is inked across most of the text.
        let longest_run = (0..underlined.height())
            .map(|row| {
                (0..underlined.width())
                    .filter(|column| underlined.get_pixel(*column, row)[3] > 200)
                    .count()
            })
            .max()
            .unwrap();
        assert!(
            longest_run as u32 > underlined.width() * 6 / 10,
            "{longest_run}"
        );
    }

    #[test]
    fn a_font_without_a_bold_face_is_thickened() {
        let mut rasterizer = TextRasterizer::new();
        let bold_style = styled(|text_style| text_style.is_bold = true);
        let real_bold = rasterizer.rasterize("Kadr", &bold_style);
        // Pretend Inter has no bold face: its letters are then thickened too.
        let mut rasterizer = TextRasterizer::new();
        rasterizer.makes_every_bold = true;
        let thickened = rasterizer.rasterize("Kadr", &bold_style);
        let ink = |picture: &RgbaImage| picture.pixels().filter(|pixel| pixel[3] > 128).count();
        assert!(ink(&thickened) > ink(&real_bold));
        assert!(
            thickened.width() > real_bold.width(),
            "letters keep their space"
        );
    }

    #[test]
    fn spacing_moves_letters_and_lines_apart() {
        let mut rasterizer = TextRasterizer::new();
        let plain = rasterizer.rasterize("Kadr\nKadr", &styled(|_| {}));
        let spaced = rasterizer.rasterize(
            "Kadr\nKadr",
            &styled(|text_style| {
                text_style.letter_spacing_in_pixels = 20.0;
                text_style.line_spacing = 2.0;
            }),
        );
        // Three gaps between four letters, and twice the line height.
        assert_eq!(spaced.width(), plain.width() + 60);
        let extra_height = spaced.height() - plain.height();
        assert!(
            extra_height.abs_diff((2.0 * 64.0 * LINE_HEIGHT_RATIO) as u32) <= 2,
            "{extra_height}"
        );
        // Still centred: the room left and right of the ink differs only by
        // the letters' own side bearings, as without spacing.
        let lopsidedness = |picture: &RgbaImage| {
            let (left, right, _, _) = visible_bounds(picture, 0..picture.height()).unwrap();
            i64::from(left) - i64::from(picture.width() - 1 - right)
        };
        assert!(
            (lopsidedness(&spaced) - lopsidedness(&plain)).abs() <= 1,
            "{} vs {}",
            lopsidedness(&spaced),
            lopsidedness(&plain)
        );
    }

    #[test]
    fn a_partly_transparent_colour_stays_partly_transparent() {
        let mut rasterizer = TextRasterizer::new();
        let picture = rasterizer.rasterize(
            "Kadr",
            &styled(|text_style| text_style.color = Color::from_hex("#FFFFFF80").unwrap()),
        );
        let most_opaque = picture.pixels().map(|pixel| pixel[3]).max().unwrap();
        assert!((127..=129).contains(&most_opaque), "{most_opaque}");
    }

    #[test]
    fn a_typed_on_outlined_text_outlines_only_the_letters_shown() {
        use kadr_core::text_style::TextOutline;
        let mut rasterizer = TextRasterizer::new();
        let outlined = styled(|text_style| {
            text_style.alignment = TextAlignment::Left;
            text_style.outline = Some(TextOutline {
                color: Color::BLACK,
                width_in_pixels: 5.0,
            });
        });
        let half = rasterizer.rasterize_posed(
            "AAAA",
            &outlined,
            appearing(TextAnimationStyle::TypeOn, 0.5),
        );
        let right_half_has_ink = half
            .enumerate_pixels()
            .any(|(column, _, pixel)| column > half.width() * 7 / 10 && pixel[3] > 0);
        assert!(!right_half_has_ink);
        assert!(half.pixels().any(is_dark));
    }

    fn full_style() -> TextStyle {
        use kadr_core::text_style::{TextBackground, TextGlow, TextOutline, TextShadow};
        styled(|text_style| {
            text_style.outline = Some(TextOutline {
                color: Color::BLACK,
                width_in_pixels: 4.0,
            });
            text_style.shadow = Some(TextShadow {
                color: Color::from_rgb(0, 0, 0),
                offset_x_in_pixels: 5.0,
                offset_y_in_pixels: 7.5,
                softness_in_pixels: 12.0,
            });
            text_style.glow = Some(TextGlow {
                color: Color::from_rgb(0, 200, 255),
                radius_in_pixels: 24.0,
                strength: 0.8,
            });
            text_style.background = Some(TextBackground {
                color: Color::from_hex("#20202080").unwrap(),
                padding_in_pixels: 10.0,
                corner_radius_in_pixels: 12.0,
            });
            text_style.is_underlined = true;
        })
    }

    /// The rows of `inner`, centred on `outer`, side by side with its own.
    fn largest_difference_when_centred(inner: &RgbaImage, outer: &RgbaImage) -> u8 {
        let (extra_x, extra_y) = (
            outer.width() - inner.width(),
            outer.height() - inner.height(),
        );
        assert_eq!((extra_x % 2, extra_y % 2), (0, 0), "the middle never moves");
        inner
            .enumerate_pixels()
            .map(|(column, row, pixel)| {
                let other = outer.get_pixel(column + extra_x / 2, row + extra_y / 2);
                // An invisible pixel has no colour to compare.
                let is_seen = pixel[3] > 0 || other[3] > 0;
                (0..4)
                    .map(|channel| pixel[channel].abs_diff(other[channel]))
                    .filter(|_| is_seen)
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn every_entry_ends_on_the_still_picture_and_starts_from_nothing() {
        let mut rasterizer = TextRasterizer::new();
        for text_style in [styled(|_| {}), full_style()] {
            let still = rasterizer.rasterize("Two\nlines here", &text_style);
            for animation in TextAnimationStyle::ALL {
                let mut at = |shown| {
                    let moment = kadr_core::text_animation::TextAnimationMoment::Edge {
                        style: animation,
                        phase: kadr_core::transition::EdgePhase::Entering { progress: shown },
                    };
                    let (motion, pose) = crate::text_animation_frame(moment, 64.0);
                    let picture = rasterizer.rasterize_posed("Two\nlines here", &text_style, pose);
                    (motion, picture)
                };
                let (_, ended) = at(1.0);
                assert_eq!(
                    largest_difference_when_centred(&still, &ended),
                    0,
                    "{} does not end still",
                    animation.id()
                );
                let (motion, started) = at(0.0);
                // The cursor waits for the first letter.
                let has_cursor = animation == TextAnimationStyle::CursorTyping;
                assert!(
                    has_cursor
                        || motion.opacity_multiplier == 0.0
                        || started.pixels().all(|p| p[3] == 0),
                    "{} starts with something",
                    animation.id()
                );
                let (motion, halfway) = at(0.5);
                assert!(
                    motion.opacity_multiplier > 0.0 && halfway.pixels().any(|p| p[3] > 60),
                    "{} shows nothing halfway",
                    animation.id()
                );
            }
        }
    }

    #[test]
    fn letters_that_fly_in_are_never_cut() {
        let mut rasterizer = TextRasterizer::new();
        let poses = TextAnimationStyle::ALL
            .into_iter()
            .flat_map(|style| [0.1, 0.3, 0.5, 0.7].map(|shown| appearing(style, shown)))
            .chain(TextLoopStyle::ALL.into_iter().flat_map(|style| {
                [0.1, 0.35, 0.6, 0.85].map(|turns| TextPose::Loop {
                    style,
                    turns,
                    strength: 1.0,
                })
            }));
        for text_style in [styled(|_| {}), full_style()] {
            for pose in poses.clone() {
                let picture = rasterizer.rasterize_posed("Hop là", &text_style, pose);
                let (last_column, last_row) = (picture.width() - 1, picture.height() - 1);
                let edge_ink = picture
                    .enumerate_pixels()
                    .filter(|(column, row, _)| {
                        [0, last_column].contains(column) || [0, last_row].contains(row)
                    })
                    .map(|(_, _, pixel)| pixel[3])
                    .max();
                assert!(edge_ink <= Some(3), "{pose:?} is cut: {edge_ink:?}");
            }
        }
    }

    #[test]
    fn a_loop_moves_letters_and_rests_without_strength() {
        let mut rasterizer = TextRasterizer::new();
        let text_style = full_style();
        let still = rasterizer.rasterize("Loop", &text_style);
        for style in TextLoopStyle::ALL {
            let mut drawn = |strength| {
                let pose = TextPose::Loop {
                    style,
                    turns: 0.3,
                    strength,
                };
                rasterizer.rasterize_posed("Loop", &text_style, pose)
            };
            let resting = drawn(0.0);
            assert_eq!(largest_difference_when_centred(&still, &resting), 0);
        }
        let rainbow = rasterizer.rasterize_posed(
            "Loop",
            &styled(|_| {}),
            TextPose::Loop {
                style: TextLoopStyle::Rainbow,
                turns: 0.3,
                strength: 1.0,
            },
        );
        let is_vivid = |pixel: &Rgba<u8>| {
            let channels = [pixel[0], pixel[1], pixel[2]];
            pixel[3] == 255
                && channels.iter().max() > channels.iter().min().map(|low| low + 150).as_ref()
        };
        assert!(
            rainbow.pixels().any(is_vivid),
            "white letters take the colours"
        );
    }

    #[test]
    fn letters_without_a_colour_are_hollow() {
        use kadr_core::text_style::TextOutline;
        let mut rasterizer = TextRasterizer::new();
        let hollow = styled(|text_style| {
            text_style.color.alpha = 0;
            text_style.outline = Some(TextOutline {
                color: Color::from_rgb(255, 0, 0),
                width_in_pixels: 3.0,
            });
        });
        let filled = styled(|text_style| {
            text_style.outline = hollow.outline;
        });
        let opaque_pixels = |picture: &RgbaImage| {
            let pixels = picture.pixels();
            pixels.filter(|pixel| pixel.0[3] > 200).count()
        };
        let hollow = rasterizer.rasterize("H", &hollow);
        let filled = rasterizer.rasterize("H", &filled);
        assert_eq!(hollow.dimensions(), filled.dimensions());
        assert!(opaque_pixels(&hollow) > 0);
        assert!(opaque_pixels(&hollow) * 4 < opaque_pixels(&filled) * 3);
    }

    #[test]
    fn a_fading_outlined_letter_keeps_its_look() {
        use kadr_core::text_style::TextOutline;
        let mut rasterizer = TextRasterizer::new();
        let outlined = styled(|text_style| {
            text_style.outline = Some(TextOutline {
                color: Color::BLACK,
                width_in_pixels: 6.0,
            });
        });
        // Halfway through typing its only letter, the whole picture is the still
        // one at half its opacity: the outline does not show through the letter.
        let still = rasterizer.rasterize("H", &outlined);
        let half =
            rasterizer.rasterize_posed("H", &outlined, appearing(TextAnimationStyle::TypeOn, 0.5));
        for (whole, faded) in still.pixels().zip(half.pixels()) {
            assert!(
                faded[3].abs_diff(whole[3] / 2) <= 3,
                "{whole:?} became {faded:?}"
            );
            if whole[3] == 255 && whole[0] == 255 {
                assert!(faded[0] >= 250, "{whole:?} became {faded:?}");
            }
        }
    }

    #[test]
    fn letters_words_and_lines_are_counted_in_reading_order() {
        let mut rasterizer = TextRasterizer::new();
        let layout = rasterizer.layout_of(
            "Été à\nla mer",
            &styled(|text_style| text_style.is_underlined = true),
        );
        assert_eq!(layout.letters.len(), 9, "spaces are not letters");
        assert_eq!(layout.words.len(), 4);
        assert_eq!(layout.lines.len(), 2);
        let words: Vec<usize> = layout.letters.iter().map(|(_, word)| *word).collect();
        assert_eq!(words, [0, 0, 0, 1, 2, 2, 3, 3, 3]);
        assert_eq!(layout.cursor_stops.len(), 10);
        // The same text is not laid out twice.
        let again = rasterizer.layout_of(
            "Été à\nla mer",
            &styled(|text_style| text_style.is_underlined = true),
        );
        assert!(Arc::ptr_eq(&layout, &again));
    }

    #[test]
    fn emoji_keep_their_colours_in_a_moving_text() {
        let mut rasterizer = TextRasterizer::new();
        let mut colorful_pixels = |pose| {
            rasterizer
                .rasterize_posed("A 🎉", &styled(|_| {}), pose)
                .pixels()
                .filter(|pixel| pixel[3] > 200 && pixel[0].abs_diff(pixel[2]) > 60)
                .count()
        };
        let still = colorful_pixels(TextPose::Still);
        // A computer without a colour emoji font (CI's Linux) draws none.
        if still > 0 {
            for style in [TextAnimationStyle::RotateIn, TextAnimationStyle::BlurIn] {
                assert!(
                    colorful_pixels(appearing(style, 0.9)) > still / 2,
                    "{}",
                    style.id()
                );
            }
        }
    }

    #[test]
    fn a_text_is_measured_without_being_drawn() {
        let mut rasterizer = TextRasterizer::new();
        let text_style = full_style();
        let picture = rasterizer.rasterize("Two\nlines here", &text_style);
        assert_eq!(
            rasterizer.picture_size("Two\nlines here", &text_style),
            picture.dimensions()
        );
        let (width, height) = rasterizer.size_of_lines("Two\nlines here", &text_style);
        assert!(width > 200.0 && width < picture.width() as f32);
        assert!((height - 2.0 * 64.0 * LINE_HEIGHT_RATIO).abs() < 1.0);
    }

    #[test]
    fn an_unknown_font_falls_back_to_a_font_that_exists() {
        let mut rasterizer = TextRasterizer::new();
        let picture = rasterizer.rasterize(
            "Fallback",
            &style("No Such Font Family", TextAlignment::Left),
        );
        assert!(picture.pixels().any(|pixel| pixel[3] == 255));
    }
}

//! Drawing subtitle cues, and where they sit on the canvas.
//!
//! A cue is laid out by `cosmic-text` like a text clip, with three differences:
//!
//! - lines wider than the style's maximum width wrap between words, and every
//!   line is centred;
//! - `<i>` and `<b>` words are drawn italic (Inter has no italic face: the
//!   letters are slanted) and bold (Inter's weight axis; `<b>` in a bold style
//!   is black); an italic style slants every word;
//! - the style's backdrop is drawn behind the letters: a box behind each line,
//!   or an outline around every letter, computed from the letters' exact
//!   distance (an anti-aliased disc of the outline's width around each pixel of
//!   ink);
//! - the style's shadow and glow are those of titles (`text_effects.rs`), over
//!   the box and under the outline.
//!
//! The picture is made here, on the CPU, then drawn as a layer at one picture
//! pixel per canvas pixel and at a whole-pixel position, so the GPU and CPU
//! renderers show exactly the same subtitle.

use cosmic_text::{
    Align, Attrs, Buffer, Color as TextColor, Family, Metrics, Shaping, Style, Weight, Wrap,
};
use image::{Rgba, RgbaImage};
use kadr_core::clip::CropInsets;
use kadr_core::color::Color;
use kadr_core::compositing::BlendMode;
use kadr_core::media_asset::PictureSize;
use kadr_core::subtitle::{SubtitleBackdrop, SubtitlePlacement, SubtitleStyle, parse_cue_markup};

use crate::layers::{LayerPlacement, LayerSizing, PictureFlip, SourceCorrection};
use crate::text::{LINE_HEIGHT_RATIO, MARGIN_RATIO, TextRasterizer, blend_glyph_pixel, measure};
use crate::text_effects::{
    CoveragePlane, blurred, draw_picture_over, glow_coverage, outline_coverage, paint_over,
};

/// Space left of and right of each line inside its box, as a fraction of the
/// font size.
const BOX_HORIZONTAL_PADDING_RATIO: f32 = 0.3;

/// A cue drawn, and where it goes on the canvas.
#[derive(Debug, Clone)]
pub struct SubtitlePicture {
    /// The cue, on a transparent picture.
    pub picture: RgbaImage,
    /// Where to draw it: at its native size, centred horizontally, its lines
    /// `margin_in_pixels` from the bottom (or top) of the canvas.
    pub placement: LayerPlacement,
}

/// One laid-out line: its box in layout coordinates.
struct LaidOutLine {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl TextRasterizer {
    /// Draws a cue's text (line breaks, `<i>`, `<b>`) in `style`, for a canvas
    /// of `canvas_size`.
    pub fn rasterize_subtitle(
        &mut self,
        cue_text: &str,
        style: &SubtitleStyle,
        canvas_size: PictureSize,
    ) -> SubtitlePicture {
        let font_size = style.font_size_in_pixels.max(1.0);
        let maximum_width = style
            .maximum_line_width_in_pixels(canvas_size.width_in_pixels)
            .max(font_size);
        let fonts = self.fonts.font_set_for(cue_text, &style.font_family);
        let base_weight = if style.is_bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        };
        let strong_weight = if style.is_bold {
            Weight::BLACK
        } else {
            Weight::BOLD
        };
        // Weights the family has, close to those (see `ChosenFace`).
        let base_face = fonts.face_of_weight(&style.font_family, base_weight, style.is_italic);
        let strong_weight = fonts
            .face_of_weight(&style.font_family, strong_weight, style.is_italic)
            .weight;
        let mut buffer = Buffer::new(
            &mut fonts.font_system,
            Metrics::new(font_size, font_size * LINE_HEIGHT_RATIO),
        );
        buffer.set_wrap(Wrap::WordOrGlyph);
        let text_color = text_color_of(style.text_color);
        let mut base_attributes = Attrs::new()
            .family(Family::Name(&base_face.family))
            .weight(base_face.weight)
            .color(text_color);
        if style.is_italic {
            base_attributes = base_attributes.style(Style::Italic);
        }
        let letter_spacing = if style.letter_spacing_in_pixels.is_finite() {
            style.letter_spacing_in_pixels
        } else {
            0.0
        };
        if letter_spacing != 0.0 {
            base_attributes = base_attributes.letter_spacing(letter_spacing / font_size);
        }
        let mut runs = parse_cue_markup(cue_text);
        let mut previous_character = None;
        for run in &mut runs {
            let shown = style
                .letter_case
                .applied_after(&run.text, previous_character);
            previous_character = run.text.chars().last().or(previous_character);
            run.text = shown;
        }
        let spans: Vec<(&str, Attrs<'_>)> = runs
            .iter()
            .map(|run| {
                let mut attributes = base_attributes.clone();
                if run.is_italic {
                    attributes = attributes.style(Style::Italic);
                }
                if run.is_bold {
                    attributes = attributes.weight(strong_weight);
                }
                (run.text.as_str(), attributes)
            })
            .collect();

        // Wrap at the maximum width, then lay out again at the widest line's
        // width so the lines are centred on each other.
        buffer.set_size(Some(maximum_width), None);
        buffer.set_rich_text(
            spans
                .iter()
                .map(|(text, attributes)| (*text, attributes.clone())),
            &base_attributes,
            Shaping::Advanced,
            Some(Align::Center),
        );
        buffer.shape_until_scroll(&mut fonts.font_system, false);
        let (widest_line, _) = measure(&buffer);
        buffer.set_size(Some(widest_line.ceil() + 1.0), None);
        buffer.shape_until_scroll(&mut fonts.font_system, false);
        let (layout_width, layout_height) = measure(&buffer);

        let padding =
            (font_size * MARGIN_RATIO + subtitle_effect_reach(style, font_size)).ceil() as u32;
        let picture_width = layout_width.ceil().max(1.0) as u32 + 2 * padding;
        let picture_height = layout_height.ceil().max(1.0) as u32 + 2 * padding;

        let mut letters = RgbaImage::new(picture_width, picture_height);
        let needs_shape = matches!(style.backdrop, SubtitleBackdrop::Outline { .. })
            || style.shadow.is_some()
            || style.glow.is_some();
        let mut shape = needs_shape.then(|| CoveragePlane::empty(picture_width, picture_height));
        let mut lines = Vec::new();
        let offset = padding as i32;
        for run in buffer.layout_runs() {
            let glyph_extent = run.glyphs.iter().fold(None, |extent, glyph| {
                let (left, right) = extent.unwrap_or((f32::MAX, f32::MIN));
                Some((left.min(glyph.x), right.max(glyph.x + glyph.w)))
            });
            if let Some((left, right)) = glyph_extent {
                lines.push(LaidOutLine {
                    left,
                    right,
                    top: run.line_top,
                    bottom: run.line_top + run.line_height,
                });
            }
            for glyph in run.glyphs {
                let physical_glyph = glyph.physical((0.0, run.line_y), 1.0);
                let glyph_color = glyph.color_opt.unwrap_or(text_color);
                let (glyph_x, glyph_y) = (physical_glyph.x + offset, physical_glyph.y + offset);
                fonts.draw_glyph(physical_glyph.cache_key, glyph_color, |x, y, drawn| {
                    blend_glyph_pixel(&mut letters, glyph_x + x, glyph_y + y, drawn);
                });
                if let Some(shape) = &mut shape {
                    let opaque = TextColor::rgba(255, 255, 255, 255);
                    fonts.draw_glyph(physical_glyph.cache_key, opaque, |x, y, drawn| {
                        shape.add_at(glyph_x + x, glyph_y + y, f32::from(drawn.a()) / 255.0);
                    });
                }
            }
        }

        let mut picture = match style.backdrop {
            SubtitleBackdrop::Box { color } => line_boxes(
                &lines,
                picture_width,
                picture_height,
                padding as f32,
                font_size * BOX_HORIZONTAL_PADDING_RATIO,
                color,
            ),
            SubtitleBackdrop::None | SubtitleBackdrop::Outline { .. } => {
                RgbaImage::new(picture_width, picture_height)
            }
        };
        if let Some(shape) = shape {
            draw_subtitle_effects(&mut picture, style, &shape);
        }
        draw_picture_over(&mut picture, &letters);
        let placement =
            subtitle_placement(picture_width, picture_height, padding, style, canvas_size);
        SubtitlePicture { picture, placement }
    }
}

/// How far the backdrop, shadow and glow reach beyond the letters.
fn subtitle_effect_reach(style: &SubtitleStyle, font_size: f32) -> f32 {
    let finite = |value: f32| {
        if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        }
    };
    let (backdrop_reach, outline_width) = match style.backdrop {
        SubtitleBackdrop::None => (0.0, 0.0),
        SubtitleBackdrop::Outline {
            width_in_pixels, ..
        } => (finite(width_in_pixels), finite(width_in_pixels)),
        SubtitleBackdrop::Box { .. } => (font_size * BOX_HORIZONTAL_PADDING_RATIO, 0.0),
    };
    let shadow_reach = style.shadow.map_or(0.0, |shadow| {
        outline_width
            + finite(shadow.offset_x_in_pixels.abs()).max(finite(shadow.offset_y_in_pixels.abs()))
            + finite(shadow.softness_in_pixels)
    });
    let glow_reach = style
        .glow
        .map_or(0.0, |glow| outline_width + finite(glow.radius_in_pixels));
    backdrop_reach.max(shadow_reach).max(glow_reach)
}

/// Draws the shadow, the glow and the outline of the letters whose coverage is
/// `shape`, over the box (if any) and under the letters.
fn draw_subtitle_effects(picture: &mut RgbaImage, style: &SubtitleStyle, shape: &CoveragePlane) {
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    let body = match style.backdrop {
        SubtitleBackdrop::Outline {
            width_in_pixels, ..
        } => outline_coverage(shape, finite(width_in_pixels)),
        SubtitleBackdrop::None | SubtitleBackdrop::Box { .. } => shape.clone(),
    };
    if let Some(shadow) = style.shadow {
        let moved = body.shifted_by(
            finite(shadow.offset_x_in_pixels),
            finite(shadow.offset_y_in_pixels),
        );
        paint_over(
            picture,
            &blurred(&moved, finite(shadow.softness_in_pixels)),
            shadow.color,
        );
    }
    if let Some(glow) = style.glow {
        let light = blurred(&body, finite(glow.radius_in_pixels));
        paint_over(picture, &glow_coverage(&light, glow.strength), glow.color);
    }
    if let SubtitleBackdrop::Outline { color, .. } = style.backdrop {
        paint_over(picture, &body, color);
    }
}

fn text_color_of(color: Color) -> TextColor {
    TextColor::rgba(color.red, color.green, color.blue, color.alpha)
}

/// Where a cue's picture goes: centred horizontally, its lines (the picture
/// without its padding) `margin_in_pixels` from the chosen edge, at a whole
/// pixel so it is copied, not resampled.
fn subtitle_placement(
    picture_width: u32,
    picture_height: u32,
    padding: u32,
    style: &SubtitleStyle,
    canvas_size: PictureSize,
) -> LayerPlacement {
    let (canvas_width, canvas_height) = (
        canvas_size.width_in_pixels as f32,
        canvas_size.height_in_pixels as f32,
    );
    let (picture_width, picture_height, padding) =
        (picture_width as f32, picture_height as f32, padding as f32);
    let left = ((canvas_width - picture_width) / 2.0).round();
    let top = match style.placement {
        SubtitlePlacement::Bottom => {
            (canvas_height - style.margin_in_pixels - (picture_height - padding)).round()
        }
        SubtitlePlacement::Top => (style.margin_in_pixels - padding).round(),
    };
    LayerPlacement {
        offset_x_in_pixels: left + picture_width / 2.0 - canvas_width / 2.0,
        offset_y_in_pixels: top + picture_height / 2.0 - canvas_height / 2.0,
        sizing: LayerSizing::NativePixels,
        scale_factor: 1.0,
        rotation_in_degrees: 0.0,
        crop: CropInsets::default(),
        flip: PictureFlip::NONE,
        opacity: 1.0,
        blend_mode: BlendMode::Normal,
        source_correction: SourceCorrection::IDENTITY,
    }
}

/// A box of `color` behind each line, `horizontal_padding` wider on each side;
/// boxes of neighbouring lines touch.
fn line_boxes(
    lines: &[LaidOutLine],
    picture_width: u32,
    picture_height: u32,
    padding: f32,
    horizontal_padding: f32,
    color: Color,
) -> RgbaImage {
    let mut picture = RgbaImage::new(picture_width, picture_height);
    let fill = Rgba([color.red, color.green, color.blue, color.alpha]);
    let clamped = |value: f32, limit: u32| value.round().clamp(0.0, limit as f32) as u32;
    for line in lines {
        let left = clamped(padding + line.left - horizontal_padding, picture_width);
        let right = clamped(padding + line.right + horizontal_padding, picture_width);
        let top = clamped(padding + line.top, picture_height);
        let bottom = clamped(padding + line.bottom, picture_height);
        for row in top..bottom {
            for column in left..right {
                picture.put_pixel(column, row, fill);
            }
        }
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERTICAL: PictureSize = PictureSize {
        width_in_pixels: 1080,
        height_in_pixels: 1920,
    };

    fn style_with(backdrop: SubtitleBackdrop) -> SubtitleStyle {
        SubtitleStyle {
            backdrop,
            ..SubtitleStyle::for_canvas(VERTICAL)
        }
    }

    fn count_pixels(picture: &RgbaImage, wanted: impl Fn(&Rgba<u8>) -> bool) -> usize {
        picture.pixels().filter(|pixel| wanted(pixel)).count()
    }

    #[test]
    fn an_outline_surrounds_the_letters() {
        let mut rasterizer = TextRasterizer::new();
        let plain =
            rasterizer.rasterize_subtitle("Hello", &style_with(SubtitleBackdrop::None), VERTICAL);
        let outlined = rasterizer.rasterize_subtitle(
            "Hello",
            &style_with(SubtitleBackdrop::Outline {
                color: Color::BLACK,
                width_in_pixels: 5.0,
            }),
            VERTICAL,
        );
        let white = |pixel: &Rgba<u8>| pixel[3] == 255 && pixel[0] > 240;
        let black = |pixel: &Rgba<u8>| pixel[3] == 255 && pixel[0] < 15;
        assert!(count_pixels(&plain.picture, black) == 0);
        let white_count = count_pixels(&outlined.picture, white);
        let black_count = count_pixels(&outlined.picture, black);
        assert!(white_count > 1_000, "{white_count} white pixels");
        assert!(black_count > white_count / 2, "{black_count} black pixels");
        // Every opaque black pixel is within the outline's reach of a letter.
        assert_eq!(outlined.picture.get_pixel(0, 0)[3], 0);
    }

    #[test]
    fn a_box_sits_behind_each_line() {
        let mut rasterizer = TextRasterizer::new();
        let boxed = rasterizer.rasterize_subtitle(
            "A much longer first line\nshort",
            &style_with(SubtitleBackdrop::Box {
                color: Color::from_rgb(0, 0, 200),
            }),
            VERTICAL,
        );
        let picture = &boxed.picture;
        let blue = |pixel: &Rgba<u8>| pixel[2] == 200 && pixel[0] == 0 && pixel[3] == 255;
        // The first line's box is wider than the second's.
        let blue_columns_in_row = |row: u32| {
            (0..picture.width())
                .filter(|column| blue(picture.get_pixel(*column, row)))
                .count()
        };
        let padding = (60.0 * MARGIN_RATIO + 60.0 * BOX_HORIZONTAL_PADDING_RATIO).ceil() as u32;
        let first_line_row = padding + 4;
        let second_line_row = picture.height() - padding - 4;
        assert!(blue_columns_in_row(first_line_row) > 2 * blue_columns_in_row(second_line_row));
        assert!(blue_columns_in_row(second_line_row) > 0);
        assert_eq!(picture.get_pixel(0, 0)[3], 0, "the padding is transparent");
    }

    #[test]
    fn long_lines_wrap_and_tags_change_the_letters() {
        let mut rasterizer = TextRasterizer::new();
        let style = style_with(SubtitleBackdrop::None);
        let one_line = rasterizer.rasterize_subtitle("Short", &style, VERTICAL);
        let wrapped = rasterizer.rasterize_subtitle(
            "This sentence is much too long to fit on a single line of a vertical video",
            &style,
            VERTICAL,
        );
        assert!(wrapped.picture.width() as f32 <= 1080.0 * 0.8 + 100.0);
        assert!(wrapped.picture.height() > 2 * one_line.picture.height());
        let plain = rasterizer.rasterize_subtitle("Words", &style, VERTICAL);
        let italic = rasterizer.rasterize_subtitle("<i>Words</i>", &style, VERTICAL);
        let black = rasterizer.rasterize_subtitle("<b>Words</b>", &style, VERTICAL);
        assert_ne!(plain.picture, italic.picture);
        let ink = |picture: &RgbaImage| count_pixels(picture, |pixel| pixel[3] > 128);
        assert!(ink(&black.picture) > ink(&plain.picture));
    }

    #[test]
    fn subtitles_share_the_shadow_glow_italics_and_case_of_titles() {
        use kadr_core::text_style::{LetterCase, TextGlow, TextShadow};
        let mut rasterizer = TextRasterizer::new();
        let base = style_with(SubtitleBackdrop::None);
        let plain = rasterizer.rasterize_subtitle("Hello <i>the</i>re", &base, VERTICAL);
        let italic = rasterizer.rasterize_subtitle(
            "Hello <i>the</i>re",
            &SubtitleStyle {
                is_italic: true,
                ..base.clone()
            },
            VERTICAL,
        );
        assert_ne!(plain.picture, italic.picture);
        let title_case = rasterizer.rasterize_subtitle(
            "hello <i>the</i>re",
            &SubtitleStyle {
                letter_case: LetterCase::TitleCase,
                ..base.clone()
            },
            VERTICAL,
        );
        let typed = rasterizer.rasterize_subtitle("Hello <i>The</i>re", &base, VERTICAL);
        assert_eq!(title_case.picture, typed.picture);

        let effects = SubtitleStyle {
            shadow: Some(TextShadow {
                color: Color::BLACK,
                offset_x_in_pixels: 0.0,
                offset_y_in_pixels: 8.0,
                softness_in_pixels: 4.0,
            }),
            glow: Some(TextGlow {
                color: Color::from_rgb(0, 0, 255),
                radius_in_pixels: 12.0,
                strength: 0.8,
            }),
            ..base.clone()
        };
        let styled = rasterizer.rasterize_subtitle("Hello", &effects, VERTICAL);
        let plain_hello = rasterizer.rasterize_subtitle("Hello", &base, VERTICAL);
        assert!(styled.picture.height() >= plain_hello.picture.height() + 2 * 12);
        let blue = |pixel: &Rgba<u8>| pixel[3] > 30 && pixel[2] > 150 && pixel[0] < 100;
        assert!(count_pixels(&styled.picture, blue) > 500);
        // The lines still sit at the margin: the larger picture is placed so.
        let lines_bottom = |drawn: &SubtitlePicture, padding: f32| {
            drawn.placement.offset_y_in_pixels + 960.0 + drawn.picture.height() as f32 / 2.0
                - padding
        };
        let styled_padding = (60.0 * MARGIN_RATIO + 12.0_f32).ceil();
        let plain_padding = (60.0 * MARGIN_RATIO).ceil();
        assert!(
            (lines_bottom(&styled, styled_padding) - lines_bottom(&plain_hello, plain_padding))
                .abs()
                <= 0.5
        );
    }

    #[test]
    fn cues_sit_at_the_margin_on_whole_pixels() {
        let mut rasterizer = TextRasterizer::new();
        let mut style = style_with(SubtitleBackdrop::None);
        let bottom = rasterizer.rasterize_subtitle("Hello", &style, VERTICAL);
        let (width, height) = bottom.picture.dimensions();
        let top_left_y = bottom.placement.offset_y_in_pixels + 960.0 - height as f32 / 2.0;
        let top_left_x = bottom.placement.offset_x_in_pixels + 540.0 - width as f32 / 2.0;
        assert_eq!(top_left_x.fract(), 0.0);
        assert_eq!(top_left_y.fract(), 0.0);
        let padding = (60.0 * MARGIN_RATIO).ceil();
        let lines_bottom = top_left_y + height as f32 - padding;
        assert!(
            (lines_bottom - (1920.0 - 480.0)).abs() <= 0.5,
            "{lines_bottom}"
        );
        assert!((top_left_x + width as f32 / 2.0 - 540.0).abs() <= 0.5);

        style.placement = SubtitlePlacement::Top;
        style.margin_in_pixels = 100.0;
        let top = rasterizer.rasterize_subtitle("Hello", &style, VERTICAL);
        let top_y = top.placement.offset_y_in_pixels + 960.0 - top.picture.height() as f32 / 2.0;
        assert_eq!(top_y + padding, 100.0);
    }
}

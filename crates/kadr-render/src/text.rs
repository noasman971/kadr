//! Turning the words of a text clip into a picture.
//!
//! Text is laid out and rasterised by `cosmic-text` (shaping with HarfBuzz rules,
//! anti-aliased glyphs), into a transparent RGBA picture just large enough for
//! the text and its effects. The picture is then drawn like any other layer, at
//! its native size (one picture pixel per canvas pixel, before the clip's own
//! scale), its centre on the text's centre whatever effects surround it.
//!
//! Kadr bundles the **Inter** font (SIL Open Font License 1.1, see
//! `assets/fonts/Inter-LICENSE.txt`), so the default style looks the same on
//! every machine. System fonts are loaded too: they serve other families the
//! user picks, and characters Inter lacks (emoji, many scripts).
//!
//! The style's letter case changes only what is drawn. **Bold** and
//! **italic** use the font's own faces when it has them (Inter's weight axis
//! gives it a real bold); otherwise `cosmic-text` slants the letters for
//! italics, and the letters are thickened here for bold
//! ([`TextRasterizer::font_face_support`] tells which). The outline, shadow,
//! glow and background box are drawn under the letters (see `text_effects.rs`).
//!
//! Type-on and word-by-word animations draw only part of the text
//! ([`TextReveal`]), on a picture the size of the whole text, so the visible
//! letters never move while the others appear; the effects follow the letters
//! shown.

use std::collections::HashMap;

use cosmic_text::{
    Align, Attrs, Buffer, Color as TextColor, Family, FontSystem, LayoutRun, Metrics, Shaping,
    Style, SwashCache, UnderlineStyle, Weight, fontdb,
};
use image::{Rgba, RgbaImage};
use kadr_core::clip::{TextAlignment, TextStyle};

use crate::text_effects::{
    CoveragePlane, blurred, draw_picture_over, glow_coverage, outline_coverage, paint_over,
    rounded_box_coverage,
};
use crate::transitions::TextReveal;

/// The family name of the bundled font, the default for new text clips.
pub const BUNDLED_FONT_FAMILY: &str = "Inter";

/// The family name the bundled font file itself declares. Inter 4's variable
/// font calls itself "Inter Variable"; requests for "Inter" are redirected to it.
const BUNDLED_FONT_FILE_FAMILY: &str = "Inter Variable";

/// The bundled Inter variable font (all weights in one file).
static BUNDLED_FONT_DATA: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");

/// Line height as a multiple of the font size.
pub(crate) const LINE_HEIGHT_RATIO: f32 = 1.2;
/// Empty space around the text, as a fraction of the font size, so glyphs that
/// overhang their advance (italics, accents) are not cut.
pub(crate) const MARGIN_RATIO: f32 = 0.15;
/// How much a synthesised bold thickens each side of a letter, as a fraction
/// of the font size (about what browsers do for fonts without a bold face).
const SYNTHESIZED_BOLD_THICKENING_PER_FONT_SIZE: f32 = 1.0 / 36.0;
/// The weight from which a face counts as bold.
const BOLD_WEIGHT: u16 = 600;
/// The OpenType tag of the weight axis of variable fonts.
const WEIGHT_AXIS_TAG: [u8; 4] = *b"wght";
/// An underline's thickness when the font gives none, as a fraction of its size.
const FALLBACK_UNDERLINE_THICKNESS_PER_FONT_SIZE: f32 = 0.06;

/// Which faces a font family has, so bold and italic can say whether they are
/// the font's own or made by Kadr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontFaceSupport {
    /// Whether the family is installed (or bundled). Otherwise another font
    /// draws the text, with its own faces.
    pub is_installed: bool,
    /// Whether bold uses a bold face (or a variable font's weight axis);
    /// otherwise the letters are thickened.
    pub has_bold_face: bool,
    /// Whether italic uses an italic face; otherwise the letters are slanted.
    pub has_italic_face: bool,
}

/// Lays out and rasterises texts. Creating one loads the fonts (system fonts
/// included), so keep it and reuse it.
pub struct TextRasterizer {
    pub(crate) font_system: FontSystem,
    pub(crate) glyph_cache: SwashCache,
    /// What [`TextRasterizer::font_face_support`] found, by lower-case family.
    font_faces: HashMap<String, FontFaceSupport>,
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

/// Where Android keeps the fonts every app may use.
#[cfg(target_os = "android")]
const ANDROID_SYSTEM_FONT_FOLDER: &str = "/system/fonts";

/// The text's size once laid out, and the space around it on its picture.
struct TextBlock {
    /// Width of the lines, from the first letter's start to the last's end.
    content_width: f32,
    /// Height of the lines.
    content_height: f32,
    /// Space left and right of the lines.
    margin_x: f32,
    /// Space above and below the lines.
    margin_y: f32,
}

impl TextBlock {
    fn picture_size(&self) -> (u32, u32) {
        (
            (self.content_width + 2.0 * self.margin_x).ceil().max(1.0) as u32,
            (self.content_height + 2.0 * self.margin_y).ceil().max(1.0) as u32,
        )
    }
}

impl TextRasterizer {
    /// Loads the system fonts and the bundled Inter font.
    pub fn new() -> Self {
        let mut font_system = FontSystem::new();
        let font_database = font_system.db_mut();
        // fontdb looks for no system fonts on Android: read the system's folder,
        // or every family would be drawn in Inter.
        #[cfg(target_os = "android")]
        font_database.load_fonts_dir(ANDROID_SYSTEM_FONT_FOLDER);
        font_database.load_font_data(BUNDLED_FONT_DATA.to_vec());
        // Generic "sans-serif" requests also get Inter.
        font_database.set_sans_serif_family(BUNDLED_FONT_FILE_FAMILY);
        Self {
            font_system,
            glyph_cache: SwashCache::new(),
            font_faces: HashMap::new(),
        }
    }

    /// Whether a font of this family is available (bundled or installed).
    pub fn has_font_family(&self, family: &str) -> bool {
        let requested_family = font_file_family_for(family);
        self.font_system.db().faces().any(|face| {
            face.families
                .iter()
                .any(|(face_family, _)| face_family.eq_ignore_ascii_case(requested_family))
        })
    }

    /// Which faces `family` has: whether bold and italic are the font's own
    /// or made by Kadr. A family that is not installed is drawn with another
    /// font, whose faces are used: nothing is made then.
    pub fn font_face_support(&mut self, family: &str) -> FontFaceSupport {
        let key = family.trim().to_lowercase();
        if let Some(support) = self.font_faces.get(&key) {
            return *support;
        }
        let requested_family = font_file_family_for(family.trim());
        let faces: Vec<(fontdb::ID, fontdb::Weight, fontdb::Style)> = self
            .font_system
            .db()
            .faces()
            .filter(|face| {
                face.families
                    .iter()
                    .any(|(face_family, _)| face_family.eq_ignore_ascii_case(requested_family))
            })
            .map(|face| (face.id, face.weight, face.style))
            .collect();
        let support = if faces.is_empty() {
            FontFaceSupport {
                is_installed: false,
                has_bold_face: true,
                has_italic_face: true,
            }
        } else {
            let has_static_bold = faces.iter().any(|(_, weight, _)| weight.0 >= BOLD_WEIGHT);
            let has_bold_face = has_static_bold
                || faces
                    .iter()
                    .any(|(id, weight, _)| self.has_weight_axis_reaching_bold(*id, *weight));
            FontFaceSupport {
                is_installed: true,
                has_bold_face,
                has_italic_face: faces
                    .iter()
                    .any(|(_, _, style)| *style != fontdb::Style::Normal),
            }
        };
        self.font_faces.insert(key, support);
        support
    }

    /// Whether the face is a variable font whose weight axis reaches bold.
    fn has_weight_axis_reaching_bold(&mut self, id: fontdb::ID, weight: fontdb::Weight) -> bool {
        self.font_system.get_font(id, weight).is_some_and(|font| {
            font.as_swash()
                .variations()
                .find_by_tag(u32::from_be_bytes(WEIGHT_AXIS_TAG))
                .is_some_and(|axis| axis.max_value() >= f32::from(BOLD_WEIGHT))
        })
    }

    /// Draws `text` in `style` on a transparent picture just large enough for it
    /// and its effects (plus a small margin). Line breaks in `text` start new
    /// lines; lines are not wrapped.
    pub fn rasterize(&mut self, text: &str, style: &TextStyle) -> RgbaImage {
        self.rasterize_revealed(text, style, TextReveal::Everything)
    }

    /// Like [`TextRasterizer::rasterize`], but only draws the part of the text
    /// that `reveal` shows. The picture has the size of the whole text, so the
    /// letters already visible stay in place.
    pub fn rasterize_revealed(
        &mut self,
        text: &str,
        style: &TextStyle,
        reveal: TextReveal,
    ) -> RgbaImage {
        let shown_text = style.letter_case.applied_to(text);
        let font_size = style.font_size_in_pixels.max(1.0);
        let bold_thickening =
            if style.is_bold && !self.font_face_support(&style.font_family).has_bold_face {
                font_size * SYNTHESIZED_BOLD_THICKENING_PER_FONT_SIZE
            } else {
                0.0
            };
        // A thickened letter keeps the same space to its neighbours.
        let letter_spacing = finite_or_zero(style.letter_spacing_in_pixels) + 2.0 * bold_thickening;
        let line_spacing = if style.line_spacing.is_finite() && style.line_spacing > 0.0 {
            style.line_spacing
        } else {
            1.0
        };
        let mut buffer = Buffer::new(
            &mut self.font_system,
            Metrics::new(font_size, font_size * LINE_HEIGHT_RATIO * line_spacing),
        );
        let mut attributes =
            Attrs::new().family(Family::Name(font_file_family_for(&style.font_family)));
        if style.is_bold {
            attributes = attributes.weight(Weight::BOLD);
        }
        if style.is_italic {
            attributes = attributes.style(Style::Italic);
        }
        if letter_spacing != 0.0 {
            attributes = attributes.letter_spacing(letter_spacing / font_size);
        }
        if style.is_underlined {
            attributes = attributes.underline(UnderlineStyle::Single);
        }
        let alignment = match style.alignment {
            TextAlignment::Left => Align::Left,
            TextAlignment::Center => Align::Center,
            TextAlignment::Right => Align::Right,
        };

        // First lay out without a width to measure the widest line, then again
        // with that width so centred and right-aligned lines line up with it.
        buffer.set_size(None, None);
        buffer.set_text(&shown_text, &attributes, Shaping::Advanced, Some(alignment));
        buffer.shape_until_scroll(&mut self.font_system, false);
        let (text_width, text_height) = measure(&buffer);
        buffer.set_size(Some(text_width), None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        // Every line ends with the spacing after its last letter, which is
        // not part of the text.
        let content_width = if text_width > 0.0 {
            (text_width - letter_spacing).max(0.0)
        } else {
            0.0
        };
        let (reach_x, reach_y) = effect_reach(style, bold_thickening);
        let block = TextBlock {
            content_width,
            content_height: text_height,
            margin_x: (font_size * MARGIN_RATIO + reach_x).ceil(),
            margin_y: (font_size * MARGIN_RATIO + reach_y).ceil(),
        };
        let (picture_width, picture_height) = block.picture_size();
        let needs_shape = style.has_effects() || bold_thickening > 0.0;

        let mut letters = RgbaImage::new(picture_width, picture_height);
        let mut shape = needs_shape.then(|| CoveragePlane::empty(picture_width, picture_height));
        let color = style.color;
        let text_color = TextColor::rgba(color.red, color.green, color.blue, color.alpha);
        let origin = (block.margin_x as i32, block.margin_y as i32);
        let character_opacities = CharacterOpacities::of_laid_out_text(&buffer, reveal);
        let mut underlines = Vec::new();
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let opacity = character_opacities.of_glyph_starting_at(&run, glyph.start);
                if opacity <= 0.0 {
                    continue;
                }
                let physical_glyph = glyph.physical((0.0, run.line_y), 1.0);
                let glyph_color = glyph.color_opt.unwrap_or(text_color);
                let (glyph_x, glyph_y) = (physical_glyph.x + origin.0, physical_glyph.y + origin.1);
                self.draw_glyph(
                    physical_glyph.cache_key,
                    glyph_color,
                    opacity,
                    |x, y, drawn| {
                        blend_glyph_pixel(&mut letters, glyph_x + x, glyph_y + y, drawn);
                    },
                );
                if let Some(shape) = &mut shape {
                    let opaque = TextColor::rgba(255, 255, 255, 255);
                    self.draw_glyph(physical_glyph.cache_key, opaque, opacity, |x, y, drawn| {
                        shape.add_at(glyph_x + x, glyph_y + y, f32::from(drawn.a()) / 255.0);
                    });
                }
            }
            underlines.extend(underline_segments(
                &run,
                &character_opacities,
                letter_spacing,
                font_size,
            ));
        }
        for segment in merged_segments(underlines) {
            draw_underline(&mut letters, shape.as_mut(), &segment, origin, color);
        }
        let Some(mut shape) = shape else {
            return letters;
        };
        if bold_thickening > 0.0 {
            letters = thickened_letters(&letters, &mut shape, bold_thickening, color);
        }
        if !style.has_effects() {
            return letters;
        }
        draw_effects_under_letters(style, &block, &shape, &letters)
    }

    /// Draws one glyph in `color`, its alpha and `opacity` included
    /// (`cosmic-text` passes only the glyph's coverage), calling `plot` with
    /// each pixel relative to the glyph's position.
    pub(crate) fn draw_glyph(
        &mut self,
        cache_key: cosmic_text::CacheKey,
        color: TextColor,
        opacity: f32,
        mut plot: impl FnMut(i32, i32, TextColor),
    ) {
        let alpha_factor = f32::from(color.a()) / 255.0 * opacity.clamp(0.0, 1.0);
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

/// `value`, or 0 when it is not a number.
fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// How far the effects reach beyond the letters, horizontally and vertically.
fn effect_reach(style: &TextStyle, bold_thickening: f32) -> (f32, f32) {
    let outline_width = style.outline.map_or(0.0, |outline| {
        finite_or_zero(outline.width_in_pixels).max(0.0)
    });
    let body = bold_thickening + outline_width;
    let (mut reach_x, mut reach_y) = (body, body);
    if let Some(glow) = style.glow {
        let glow_reach = body + finite_or_zero(glow.radius_in_pixels).max(0.0);
        reach_x = reach_x.max(glow_reach);
        reach_y = reach_y.max(glow_reach);
    }
    if let Some(shadow) = style.shadow {
        let softness = finite_or_zero(shadow.softness_in_pixels).max(0.0);
        reach_x = reach_x.max(body + finite_or_zero(shadow.offset_x_in_pixels).abs() + softness);
        reach_y = reach_y.max(body + finite_or_zero(shadow.offset_y_in_pixels).abs() + softness);
    }
    if let Some(background) = style.background {
        // One more pixel for the box's anti-aliased edge.
        let padding = finite_or_zero(background.padding_in_pixels).max(0.0) + 1.0;
        reach_x = reach_x.max(padding);
        reach_y = reach_y.max(padding);
    }
    (reach_x, reach_y)
}

/// Part of an underline: from `left` to `right` on the layout, `top` to
/// `bottom`, at `opacity`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct UnderlineSegment {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    opacity: f32,
}

/// The underline under each glyph of `run` that `cosmic-text` marked as
/// underlined, at the font's own position and thickness.
fn underline_segments(
    run: &LayoutRun<'_>,
    character_opacities: &CharacterOpacities,
    letter_spacing: f32,
    font_size: f32,
) -> Vec<UnderlineSegment> {
    let mut segments = Vec::new();
    for decoration in run.decorations {
        if decoration.data.text_decoration.underline == UnderlineStyle::None {
            continue;
        }
        let metrics = decoration.data.underline_metrics;
        let thickness = if metrics.thickness > 0.0 {
            metrics.thickness * decoration.font_size
        } else {
            font_size * FALLBACK_UNDERLINE_THICKNESS_PER_FONT_SIZE
        }
        .max(1.0);
        let top = run.line_y - metrics.offset * decoration.font_size;
        for index in decoration.glyph_range.clone() {
            let Some(glyph) = run.glyphs.get(index) else {
                continue;
            };
            let opacity = character_opacities.of_glyph_starting_at(run, glyph.start);
            let is_last_of_line = index + 1 == run.glyphs.len();
            let trailing_spacing = if is_last_of_line { letter_spacing } else { 0.0 };
            segments.push(UnderlineSegment {
                left: glyph.x,
                right: glyph.x + glyph.w - trailing_spacing,
                top,
                bottom: top + thickness,
                opacity,
            });
        }
    }
    segments
}

/// Joins segments that touch and have the same opacity, so their shared edge
/// is not drawn twice.
fn merged_segments(segments: Vec<UnderlineSegment>) -> Vec<UnderlineSegment> {
    /// Segments closer than this (in pixels) touch.
    const TOUCHING_DISTANCE: f32 = 0.01;
    let mut merged: Vec<UnderlineSegment> = Vec::with_capacity(segments.len());
    for segment in segments {
        if segment.opacity <= 0.0 || segment.right <= segment.left {
            continue;
        }
        match merged.last_mut() {
            Some(last)
                if last.top == segment.top
                    && last.opacity == segment.opacity
                    && (segment.left - last.right).abs() < TOUCHING_DISTANCE =>
            {
                last.right = segment.right;
            }
            _ => merged.push(segment),
        }
    }
    merged
}

/// Draws an underline segment in `color`, anti-aliased on its four edges, on
/// the letters and on their coverage.
fn draw_underline(
    letters: &mut RgbaImage,
    mut shape: Option<&mut CoveragePlane>,
    segment: &UnderlineSegment,
    origin: (i32, i32),
    color: kadr_core::color::Color,
) {
    let (left, right) = (
        segment.left + origin.0 as f32,
        segment.right + origin.0 as f32,
    );
    let (top, bottom) = (
        segment.top + origin.1 as f32,
        segment.bottom + origin.1 as f32,
    );
    let overlap = |start: f32, end: f32, pixel: f32| {
        (end.min(pixel + 1.0) - start.max(pixel)).clamp(0.0, 1.0)
    };
    for row in top.floor() as i32..bottom.ceil() as i32 {
        let vertical = overlap(top, bottom, row as f32);
        for column in left.floor() as i32..right.ceil() as i32 {
            let coverage = vertical * overlap(left, right, column as f32) * segment.opacity;
            let alpha = (f32::from(color.alpha) * coverage).round() as u8;
            blend_glyph_pixel(
                letters,
                column,
                row,
                TextColor::rgba(color.red, color.green, color.blue, alpha),
            );
            if let Some(shape) = shape.as_deref_mut() {
                shape.add_at(column, row, coverage);
            }
        }
    }
}

/// The letters thickened by `thickening` on each side, for a font without a
/// bold face: the ring added is drawn in the text's colour under the letters
/// (which keep their own colours), and `shape` becomes the thickened shape.
fn thickened_letters(
    letters: &RgbaImage,
    shape: &mut CoveragePlane,
    thickening: f32,
    color: kadr_core::color::Color,
) -> RgbaImage {
    let thickened = outline_coverage(shape, thickening);
    let ring = CoveragePlane {
        values: thickened
            .values
            .iter()
            .zip(&shape.values)
            .map(|(thick, thin)| (thick - thin).max(0.0))
            .collect(),
        ..*shape
    };
    let mut drawn = RgbaImage::new(letters.width(), letters.height());
    paint_over(&mut drawn, &ring, color);
    draw_picture_over(&mut drawn, letters);
    *shape = thickened;
    drawn
}

/// The picture of the letters over their effects, from the bottom: box,
/// shadow, glow, outline.
fn draw_effects_under_letters(
    style: &TextStyle,
    block: &TextBlock,
    shape: &CoveragePlane,
    letters: &RgbaImage,
) -> RgbaImage {
    let (width, height) = letters.dimensions();
    let body = match style.outline {
        Some(outline) => outline_coverage(shape, finite_or_zero(outline.width_in_pixels)),
        None => shape.clone(),
    };
    let mut picture = RgbaImage::new(width, height);
    if let Some(background) = style.background {
        let padding = finite_or_zero(background.padding_in_pixels).max(0.0);
        let bounds = (
            block.margin_x - padding,
            block.margin_y - padding,
            block.margin_x + block.content_width + padding,
            block.margin_y + block.content_height + padding,
        );
        let coverage = rounded_box_coverage(
            width,
            height,
            bounds,
            finite_or_zero(background.corner_radius_in_pixels),
        );
        paint_over(&mut picture, &coverage, background.color);
    }
    if let Some(shadow) = style.shadow {
        let moved = body.shifted_by(
            finite_or_zero(shadow.offset_x_in_pixels),
            finite_or_zero(shadow.offset_y_in_pixels),
        );
        let coverage = blurred(&moved, finite_or_zero(shadow.softness_in_pixels));
        paint_over(&mut picture, &coverage, shadow.color);
    }
    if let Some(glow) = style.glow {
        let light = blurred(&body, finite_or_zero(glow.radius_in_pixels));
        paint_over(
            &mut picture,
            &glow_coverage(&light, glow.strength),
            glow.color,
        );
    }
    if let Some(outline) = style.outline {
        paint_over(&mut picture, &body, outline.color);
    }
    draw_picture_over(&mut picture, letters);
    picture
}

/// The opacity of every character of a laid-out text under a [`TextReveal`].
///
/// Characters are numbered across lines, in reading order of the source text,
/// line breaks excluded.
struct CharacterOpacities {
    /// The number of the first character of each source line.
    first_character_of_line: Vec<usize>,
    /// The opacity of each character, from 0 to 1; `None` when all are visible.
    opacities: Option<Vec<f32>>,
}

impl CharacterOpacities {
    fn of_laid_out_text(buffer: &Buffer, reveal: TextReveal) -> Self {
        let mut line_texts: Vec<String> = Vec::new();
        for run in buffer.layout_runs() {
            // A long line can be laid out in several runs; they share its text.
            if run.line_i >= line_texts.len() {
                line_texts.resize(run.line_i + 1, String::new());
                line_texts[run.line_i] = run.text.to_string();
            }
        }
        let mut first_character_of_line = Vec::with_capacity(line_texts.len());
        let mut line_lengths = Vec::with_capacity(line_texts.len());
        let mut characters: Vec<char> = Vec::new();
        for line_text in &line_texts {
            first_character_of_line.push(characters.len());
            let line_characters: Vec<char> = line_text.chars().collect();
            line_lengths.push(line_characters.len());
            characters.extend(line_characters);
        }
        let opacities = match reveal {
            TextReveal::Everything => None,
            TextReveal::Characters { shown_fraction } => {
                Some(opacities_by_character(characters.len(), shown_fraction))
            }
            TextReveal::Words { shown_fraction } => Some(opacities_by_word(
                &characters,
                &first_character_of_line,
                shown_fraction,
            )),
        };
        Self {
            first_character_of_line,
            opacities,
        }
    }

    /// The opacity of the glyph starting at byte `glyph_start` of `run`'s line.
    fn of_glyph_starting_at(&self, run: &LayoutRun<'_>, glyph_start: usize) -> f32 {
        let Some(opacities) = &self.opacities else {
            return 1.0;
        };
        let characters_before_in_line = run
            .text
            .get(..glyph_start)
            .map_or(0, |before| before.chars().count());
        let line_first_character = self
            .first_character_of_line
            .get(run.line_i)
            .copied()
            .unwrap_or(0);
        opacities
            .get(line_first_character + characters_before_in_line)
            .copied()
            .unwrap_or(1.0)
    }
}

/// Characters appear one after another: with `shown_fraction` of `character_count`
/// characters shown, character `k` has opacity `shown_fraction × count − k`,
/// between 0 and 1, so the one being typed fades in.
fn opacities_by_character(character_count: usize, shown_fraction: f32) -> Vec<f32> {
    let shown_count = shown_fraction.clamp(0.0, 1.0) * character_count as f32;
    (0..character_count)
        .map(|index| (shown_count - index as f32).clamp(0.0, 1.0))
        .collect()
}

/// Words appear one after another, the same way characters do. A word is a run
/// of non-space characters; a line start also starts a new word.
fn opacities_by_word(
    characters: &[char],
    first_character_of_line: &[usize],
    shown_fraction: f32,
) -> Vec<f32> {
    let mut word_of_character: Vec<Option<usize>> = Vec::with_capacity(characters.len());
    let mut word_count = 0;
    let mut is_inside_word = false;
    for (index, character) in characters.iter().enumerate() {
        if first_character_of_line.contains(&index) {
            is_inside_word = false;
        }
        if character.is_whitespace() {
            is_inside_word = false;
            word_of_character.push(None);
            continue;
        }
        if !is_inside_word {
            word_count += 1;
            is_inside_word = true;
        }
        word_of_character.push(Some(word_count - 1));
    }
    let shown_count = shown_fraction.clamp(0.0, 1.0) * word_count as f32;
    word_of_character
        .into_iter()
        .map(|word| word.map_or(0.0, |index| (shown_count - index as f32).clamp(0.0, 1.0)))
        .collect()
}

/// The family to ask the font database for: the bundled file's own name when
/// the style asks for Inter.
pub(crate) fn font_file_family_for(requested_family: &str) -> &str {
    if requested_family.eq_ignore_ascii_case(BUNDLED_FONT_FAMILY) {
        BUNDLED_FONT_FILE_FAMILY
    } else {
        requested_family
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
    use kadr_core::color::Color;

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
        let half = rasterizer.rasterize_revealed(
            "AAAA",
            &text_style,
            TextReveal::Characters {
                shown_fraction: 0.5,
            },
        );
        let nothing = rasterizer.rasterize_revealed(
            "AAAA",
            &text_style,
            TextReveal::Characters {
                shown_fraction: 0.0,
            },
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
                .rasterize_revealed(
                    "one two
three four",
                    &text_style,
                    TextReveal::Words { shown_fraction },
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
        let first_line_only = rasterizer.rasterize_revealed(
            "one two
three four",
            &text_style,
            TextReveal::Words {
                shown_fraction: 0.5,
            },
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
        // Inter and the fallback font draw the same word differently.
        let inter = rasterizer.rasterize("Kadr", &style(BUNDLED_FONT_FAMILY, TextAlignment::Left));
        let fallback =
            rasterizer.rasterize("Kadr", &style("No Such Font Family", TextAlignment::Left));
        assert_ne!(inter, fallback);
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
        rasterizer.font_faces.insert(
            "inter".to_string(),
            FontFaceSupport {
                is_installed: true,
                has_bold_face: false,
                has_italic_face: false,
            },
        );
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
        let half = rasterizer.rasterize_revealed(
            "AAAA",
            &outlined,
            TextReveal::Characters {
                shown_fraction: 0.5,
            },
        );
        let right_half_has_ink = half
            .enumerate_pixels()
            .any(|(column, _, pixel)| column > half.width() * 7 / 10 && pixel[3] > 0);
        assert!(!right_half_has_ink);
        assert!(half.pixels().any(is_dark));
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

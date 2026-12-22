//! A text laid out once: where each of its pieces goes, and the picture of each.
//!
//! An animated text is drawn again on every frame, but its words, its font and
//! its style do not change: only how its letters move does. So the slow part is
//! done once and kept (see `text.rs`): shaping the text, drawing each glyph,
//! and measuring the outline around it. What is left for each frame is to move
//! these small pictures and add the light around them (`text_drawing.rs`).
//!
//! The text is always laid out **whole**: a letter already in place never moves
//! because another appears.

use std::collections::HashMap;
use std::sync::Arc;

use cosmic_text::{
    Align, Attrs, Buffer, CacheKey, Family, LayoutRun, Metrics, Shaping, Style, SwashContent,
    UnderlineStyle,
};
use kadr_core::clip::{TextAlignment, TextStyle};

use crate::font_library::FontSet;
use crate::text::{LINE_HEIGHT_RATIO, MARGIN_RATIO, measure};
use crate::text_effects::{CoveragePlane, outline_coverage};
use crate::text_motion::{LETTER_MIDDLE_ABOVE_BASELINE, TextUnit};

/// How much a synthesised bold thickens each side of a letter, as a fraction
/// of the font size (about what browsers do for fonts without a bold face).
const SYNTHESIZED_BOLD_THICKENING_PER_FONT_SIZE: f32 = 1.0 / 36.0;
/// An underline's thickness when the font gives none, as a fraction of its size.
const FALLBACK_UNDERLINE_THICKNESS_PER_FONT_SIZE: f32 = 0.06;
/// The typing cursor's width, and how far it reaches above and below the
/// baseline, in font sizes.
const CURSOR_WIDTH: f32 = 0.07;
const CURSOR_ABOVE_BASELINE: f32 = 0.82;
const CURSOR_BELOW_BASELINE: f32 = 0.16;
/// The space between a letter and the cursor after it, in font sizes.
const CURSOR_GAP: f32 = 0.05;

/// `value`, or 0 when it is not a number.
pub(crate) fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// How much of each pixel a piece of text covers.
#[derive(Debug, Clone, Default)]
pub(crate) struct PieceMasks {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// The letter itself, 255 where it covers the whole pixel.
    pub(crate) fill: Vec<u8>,
    /// The letter with its outline, when the style has one.
    pub(crate) body: Option<Vec<u8>>,
    /// The colour of each pixel, for glyphs that have their own (emoji).
    pub(crate) colors: Option<Vec<[u8; 3]>>,
}

/// One piece of a text: a glyph, or the underline under one.
#[derive(Debug, Clone)]
pub(crate) struct TextPiece {
    pub(crate) masks: Arc<PieceMasks>,
    /// Where its picture goes, from the text's top-left corner.
    pub(crate) left: i32,
    pub(crate) top: i32,
    /// The letter it belongs to; that letter knows its word.
    pub(crate) letter: usize,
    pub(crate) line: usize,
    /// How many letters it is from the point its line is aligned on: added
    /// letter spacing moves it by that many times.
    pub(crate) slots_from_anchor: f32,
}

/// Where a letter, a word or a line is turned and scaled around.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Middle {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// One line of the laid-out text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LineExtent {
    pub(crate) middle: Middle,
    /// The highest and lowest rows its pieces reach.
    pub(crate) top: i32,
    pub(crate) bottom: i32,
}

/// A text laid out in a style, ready to be drawn in any pose.
#[derive(Debug)]
pub(crate) struct TextLayout {
    pub(crate) font_size: f32,
    pub(crate) pieces: Vec<TextPiece>,
    /// The middle and the word of each letter, in reading order.
    pub(crate) letters: Vec<(Middle, usize)>,
    pub(crate) words: Vec<Middle>,
    pub(crate) lines: Vec<LineExtent>,
    /// Where the cursor's picture goes after 0, 1, 2… letters.
    pub(crate) cursor_stops: Vec<(i32, i32)>,
    pub(crate) cursor: PieceMasks,
    /// The most letters between a line's end and the point it is aligned on.
    pub(crate) longest_reach_in_slots: f32,
    /// Width of the lines, from the first letter's start to the last's end.
    pub(crate) content_width: f32,
    /// Height of the lines.
    pub(crate) content_height: f32,
    /// Space around the lines on the picture of the still text.
    pub(crate) margin_x: i32,
    pub(crate) margin_y: i32,
    /// How far the shadow and the glow reach beyond the letters' bodies.
    pub(crate) light_reach: (f32, f32),
}

impl TextLayout {
    /// The size of the still text's picture.
    pub(crate) fn picture_size(&self) -> (u32, u32) {
        let with_margins =
            |content: f32, margin: i32| (content + 2.0 * margin as f32).ceil().max(1.0) as u32;
        (
            with_margins(self.content_width, self.margin_x),
            with_margins(self.content_height, self.margin_y),
        )
    }

    /// How many units of a kind the text has.
    pub(crate) fn unit_count(&self, unit: TextUnit) -> usize {
        match unit {
            TextUnit::Whole => 1,
            TextUnit::Line => self.lines.len(),
            TextUnit::Word => self.words.len(),
            TextUnit::Letter => self.letters.len(),
        }
    }

    /// Which unit `piece` belongs to.
    pub(crate) fn unit_of(&self, piece: &TextPiece, unit: TextUnit) -> usize {
        match unit {
            TextUnit::Whole => 0,
            TextUnit::Line => piece.line,
            TextUnit::Word => self.letters.get(piece.letter).map_or(0, |(_, word)| *word),
            TextUnit::Letter => piece.letter,
        }
    }

    /// The point the `index`-th unit is turned and scaled around.
    pub(crate) fn middle_of(&self, unit: TextUnit, index: usize) -> Middle {
        match unit {
            TextUnit::Whole => Middle {
                x: self.content_width / 2.0,
                y: self.content_height / 2.0,
            },
            TextUnit::Line => self
                .lines
                .get(index)
                .map(|line| line.middle)
                .unwrap_or_default(),
            TextUnit::Word => self.words.get(index).copied().unwrap_or_default(),
            TextUnit::Letter => self
                .letters
                .get(index)
                .map(|(middle, _)| *middle)
                .unwrap_or_default(),
        }
    }

    /// Lays out `text` in `style`. `thickens_letters` makes a bold for a font
    /// without one.
    pub(crate) fn of(
        fonts: &mut FontSet,
        text: &str,
        style: &TextStyle,
        thickens_letters: bool,
    ) -> Self {
        let measures = Measures::of(style, thickens_letters);
        let Measures {
            font_size,
            thickening,
            letter_spacing,
        } = measures;
        let buffer = laid_out_buffer(fonts, text, style, font_size, letter_spacing);
        let (content_width, content_height) = measures.size_of_lines(&buffer);
        let clusters = Clusters::of(&buffer);
        let mut layout = Self {
            font_size,
            pieces: Vec::new(),
            letters: vec![(Middle::default(), 0); clusters.letter_count],
            words: vec![Middle::default(); clusters.word_count],
            lines: Vec::new(),
            cursor_stops: vec![(0, 0); clusters.letter_count + 1],
            cursor: PieceMasks::default(),
            longest_reach_in_slots: 0.0,
            content_width,
            content_height,
            margin_x: 0,
            margin_y: 0,
            light_reach: light_reach(style),
        };
        let mut masks = GlyphMasks {
            by_key: HashMap::new(),
            thickening,
            outline_width: style
                .outline
                .map(|outline| finite_or_zero(outline.width_in_pixels).max(0.0)),
        };
        let mut word_extents = vec![(f32::MAX, f32::MIN, 0.0_f32); clusters.word_count];
        for (line, run) in buffer.layout_runs().enumerate() {
            layout.add_line(
                fonts,
                &run,
                line,
                &clusters,
                &mut masks,
                &mut word_extents,
                style,
                letter_spacing,
            );
        }
        for (middle, (left, right, y)) in layout.words.iter_mut().zip(word_extents) {
            *middle = Middle {
                x: (left + right) / 2.0,
                y,
            };
        }
        layout.cursor = masks.finished(rectangle_mask(
            (CURSOR_WIDTH * font_size).max(1.0),
            0.0,
            (CURSOR_ABOVE_BASELINE + CURSOR_BELOW_BASELINE) * font_size,
        ));
        // The cursor's picture has the same empty pixels around it as a glyph's.
        let pad = masks.pad() as i32;
        for (left, top) in &mut layout.cursor_stops {
            *left -= pad;
            *top -= pad;
        }
        layout.set_margins(style, &masks);
        layout
    }

    /// Adds the glyphs and the underline of one line.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of one layout, only called above"
    )]
    fn add_line(
        &mut self,
        fonts: &mut FontSet,
        run: &LayoutRun<'_>,
        line: usize,
        clusters: &Clusters,
        masks: &mut GlyphMasks,
        word_extents: &mut [(f32, f32, f32)],
        style: &TextStyle,
        letter_spacing: f32,
    ) {
        let slots = slots_of(run);
        let last_slot = slots.last().copied().unwrap_or(0) as f32;
        let anchor = match style.alignment {
            TextAlignment::Left => 0.0,
            TextAlignment::Center => last_slot / 2.0,
            TextAlignment::Right => last_slot,
        };
        self.longest_reach_in_slots = self.longest_reach_in_slots.max(last_slot.max(1.0) - anchor);
        let middle_y = run.line_y - LETTER_MIDDLE_ABOVE_BASELINE * self.font_size;
        let first_piece = self.pieces.len();
        let mut line_extent: Option<(f32, f32)> = None;
        for (index, glyph) in run.glyphs.iter().enumerate() {
            let letter = clusters.letter_at(run.line_i, glyph.start);
            let is_last_of_line = index + 1 == run.glyphs.len();
            let right = glyph.x + glyph.w - if is_last_of_line { 0.0 } else { letter_spacing };
            let right = right.max(glyph.x);
            let piece_at = |masks: Arc<PieceMasks>, left: i32, top: i32| TextPiece {
                masks,
                left,
                top,
                letter,
                line,
                slots_from_anchor: slots[index] as f32 - anchor,
            };
            if !clusters.is_space(run.line_i, glyph.start) {
                let (left, extent_right) = line_extent.unwrap_or((f32::MAX, f32::MIN));
                line_extent = Some((left.min(glyph.x), extent_right.max(right)));
                if let Some(slot) = self.letters.get_mut(letter) {
                    slot.0 = Middle {
                        x: (glyph.x + right) / 2.0,
                        y: middle_y,
                    };
                    slot.1 = clusters.word_of_letter[letter];
                    if let Some(word) = word_extents.get_mut(slot.1) {
                        *word = (word.0.min(glyph.x), word.1.max(right), middle_y);
                    }
                }
                let cursor_top = run.line_y - CURSOR_ABOVE_BASELINE * self.font_size;
                let gap = CURSOR_GAP * self.font_size;
                self.cursor_stops[letter + 1] =
                    ((right + gap).round() as i32, cursor_top.round() as i32);
                if letter == 0 {
                    self.cursor_stops[0] = (glyph.x.round() as i32, cursor_top.round() as i32);
                }
            }
            let physical = glyph.physical((0.0, run.line_y), 1.0);
            if let Some((glyph_masks, left, top)) = masks.of_glyph(fonts, physical.cache_key) {
                self.pieces
                    .push(piece_at(glyph_masks, physical.x + left, physical.y + top));
            }
            if let Some((top, bottom)) = underline_rows(run, index, self.font_size) {
                // Whole pixels sideways: neighbours touch without a seam.
                let (start, end) = (
                    glyph.x.round(),
                    right_edge(run, index, letter_spacing).round(),
                );
                if end > start {
                    let drawn =
                        masks.finished(rectangle_mask(end - start, top.fract(), bottom - top));
                    let pad = masks.pad() as i32;
                    self.pieces.push(piece_at(
                        Arc::new(drawn),
                        start as i32 - pad,
                        top.floor() as i32 - pad,
                    ));
                }
            }
        }
        let (left, right) = line_extent.unwrap_or((0.0, 0.0));
        let line_pieces = &self.pieces[first_piece..];
        self.lines.push(LineExtent {
            middle: Middle {
                x: (left + right) / 2.0,
                y: middle_y,
            },
            top: line_pieces.iter().map(|piece| piece.top).min().unwrap_or(0),
            bottom: line_pieces
                .iter()
                .map(|piece| piece.top + piece.masks.height as i32)
                .max()
                .unwrap_or(0),
        });
    }

    /// Leaves room around the lines for what the style draws there, and for
    /// letters that reach out of their line (scripts), the same on both sides:
    /// the middle of the picture is the middle of the text.
    fn set_margins(&mut self, style: &TextStyle, masks: &GlyphMasks) {
        let breathing_room = self.font_size * MARGIN_RATIO + masks.reach();
        let (mut overflow_x, mut overflow_y) = (breathing_room, breathing_room);
        for piece in &self.pieces {
            let right = (piece.left + piece.masks.width as i32) as f32;
            let bottom = (piece.top + piece.masks.height as i32) as f32;
            overflow_x = overflow_x
                .max(-piece.left as f32)
                .max(right - self.content_width);
            overflow_y = overflow_y
                .max(-piece.top as f32)
                .max(bottom - self.content_height);
        }
        let (mut margin_x, mut margin_y) = (
            overflow_x + self.light_reach.0,
            overflow_y + self.light_reach.1,
        );
        if let Some(background) = style.background {
            // One more pixel for the box's anti-aliased edge.
            let padding = finite_or_zero(background.padding_in_pixels).max(0.0) + 1.0;
            margin_x = margin_x.max(padding);
            margin_y = margin_y.max(padding);
        }
        self.margin_x = margin_x.ceil() as i32;
        self.margin_y = margin_y.ceil() as i32;
    }
}

/// The lengths a style gives its letters, in pixels.
#[derive(Debug, Clone, Copy)]
struct Measures {
    font_size: f32,
    /// How much thicker each side of a stroke is made, for a font without a
    /// bold.
    thickening: f32,
    letter_spacing: f32,
}

impl Measures {
    fn of(style: &TextStyle, thickens_letters: bool) -> Self {
        let font_size = style.font_size_in_pixels.max(1.0);
        let thickening = if thickens_letters {
            font_size * SYNTHESIZED_BOLD_THICKENING_PER_FONT_SIZE
        } else {
            0.0
        };
        Self {
            font_size,
            thickening,
            // A thickened letter keeps the same space to its neighbours.
            letter_spacing: finite_or_zero(style.letter_spacing_in_pixels) + 2.0 * thickening,
        }
    }

    /// The width of the widest line and the height of all of them. Every line
    /// ends with the spacing after its last letter, which is not part of the
    /// text.
    fn size_of_lines(&self, buffer: &Buffer) -> (f32, f32) {
        let (width, height) = measure(buffer);
        let own_width = if width > 0.0 {
            (width - self.letter_spacing).max(0.0)
        } else {
            0.0
        };
        (own_width, height)
    }
}

/// The size of the lines of `text`, without drawing its letters.
pub(crate) fn size_of_lines(
    fonts: &mut FontSet,
    text: &str,
    style: &TextStyle,
    thickens_letters: bool,
) -> (f32, f32) {
    let measures = Measures::of(style, thickens_letters);
    let buffer = laid_out_buffer(
        fonts,
        text,
        style,
        measures.font_size,
        measures.letter_spacing,
    );
    measures.size_of_lines(&buffer)
}

/// Lays out `text` with `cosmic-text`, as wide as its widest line.
fn laid_out_buffer(
    fonts: &mut FontSet,
    text: &str,
    style: &TextStyle,
    font_size: f32,
    letter_spacing: f32,
) -> Buffer {
    let line_spacing = if style.line_spacing.is_finite() && style.line_spacing > 0.0 {
        style.line_spacing
    } else {
        1.0
    };
    let face = fonts.face_for(&style.font_family, style.is_bold, style.is_italic);
    let mut attributes = Attrs::new()
        .family(Family::Name(&face.family))
        .weight(face.weight);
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
    // First lay out without a width to measure the widest line, then again with
    // that width so centred and right-aligned lines line up with it.
    let font_system = &mut fonts.font_system;
    let mut buffer = Buffer::new(
        font_system,
        Metrics::new(font_size, font_size * LINE_HEIGHT_RATIO * line_spacing),
    );
    buffer.set_size(None, None);
    buffer.set_text(text, &attributes, Shaping::Advanced, Some(alignment));
    buffer.shape_until_scroll(font_system, false);
    let (text_width, _) = measure(&buffer);
    buffer.set_size(Some(text_width), None);
    buffer.shape_until_scroll(font_system, false);
    buffer
}

/// How far the style's shadow and glow reach beyond the letters' bodies.
fn light_reach(style: &TextStyle) -> (f32, f32) {
    let glow = style
        .glow
        .map_or(0.0, |glow| finite_or_zero(glow.radius_in_pixels).max(0.0));
    let (shadow_x, shadow_y) = style.shadow.map_or((0.0, 0.0), |shadow| {
        let softness = finite_or_zero(shadow.softness_in_pixels).max(0.0);
        (
            finite_or_zero(shadow.offset_x_in_pixels).abs() + softness,
            finite_or_zero(shadow.offset_y_in_pixels).abs() + softness,
        )
    });
    (glow.max(shadow_x), glow.max(shadow_y))
}

/// The right edge of the `index`-th glyph's underline: the spacing after the
/// line's last letter is not underlined.
fn right_edge(run: &LayoutRun<'_>, index: usize, letter_spacing: f32) -> f32 {
    let glyph = &run.glyphs[index];
    let trailing_spacing = if index + 1 == run.glyphs.len() {
        letter_spacing
    } else {
        0.0
    };
    glyph.x + glyph.w - trailing_spacing
}

/// The top and bottom of the underline under the `index`-th glyph, at the
/// font's own position and thickness, or `None` when it is not underlined.
fn underline_rows(run: &LayoutRun<'_>, index: usize, font_size: f32) -> Option<(f32, f32)> {
    let decoration = run.decorations.iter().find(|decoration| {
        decoration.glyph_range.contains(&index)
            && decoration.data.text_decoration.underline != UnderlineStyle::None
    })?;
    let metrics = decoration.data.underline_metrics;
    let thickness = if metrics.thickness > 0.0 {
        metrics.thickness * decoration.font_size
    } else {
        font_size * FALLBACK_UNDERLINE_THICKNESS_PER_FONT_SIZE
    }
    .max(1.0);
    let top = run.line_y - metrics.offset * decoration.font_size;
    Some((top, top + thickness))
}

/// The place of each glyph of a line, counted in letters and spaces from the
/// left: glyphs drawn for the same letter share theirs.
fn slots_of(run: &LayoutRun<'_>) -> Vec<usize> {
    let mut slot = 0;
    run.glyphs
        .iter()
        .enumerate()
        .map(|(index, glyph)| {
            if index > 0 && run.glyphs[index - 1].start != glyph.start {
                slot += 1;
            }
            slot
        })
        .collect()
}

/// The letters and words of a laid-out text, in reading order.
struct Clusters {
    /// For each source line, the letter each byte offset belongs to and
    /// whether it is a space (which goes with the letter before it).
    by_start: HashMap<(usize, usize), (usize, bool)>,
    word_of_letter: Vec<usize>,
    letter_count: usize,
    word_count: usize,
}

impl Clusters {
    fn of(buffer: &Buffer) -> Self {
        let mut starts: Vec<(usize, usize, usize, bool)> = Vec::new();
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let is_space = run
                    .text
                    .get(glyph.start..glyph.end)
                    .is_some_and(|written| written.chars().all(char::is_whitespace));
                starts.push((run.line_i, glyph.start, glyph.end, is_space));
            }
        }
        starts.sort_unstable();
        starts.dedup();
        let mut by_start = HashMap::with_capacity(starts.len());
        let mut word_of_letter: Vec<usize> = Vec::with_capacity(starts.len());
        let mut previous: Option<(usize, usize, bool)> = None;
        for (line, start, end, is_space) in starts {
            let continues_letter = previous
                .is_some_and(|(last_line, last_end, _)| last_line == line && start < last_end);
            if !is_space && !continues_letter {
                let starts_word =
                    previous.is_none_or(|(last_line, _, was_space)| was_space || last_line != line);
                let last_word = word_of_letter.last().copied();
                word_of_letter.push(match last_word {
                    None => 0,
                    Some(word) if starts_word => word + 1,
                    Some(word) => word,
                });
            }
            by_start.insert(
                (line, start),
                (word_of_letter.len().saturating_sub(1), is_space),
            );
            previous = Some((line, end, is_space));
        }
        Self {
            by_start,
            letter_count: word_of_letter.len(),
            word_count: word_of_letter.last().map_or(0, |last| last + 1),
            word_of_letter,
        }
    }

    fn letter_at(&self, line: usize, start: usize) -> usize {
        self.by_start
            .get(&(line, start))
            .map_or(0, |(letter, _)| *letter)
    }

    fn is_space(&self, line: usize, start: usize) -> bool {
        self.by_start
            .get(&(line, start))
            .is_none_or(|(_, is_space)| *is_space)
    }
}

/// Draws the glyphs of one layout, each once.
struct GlyphMasks {
    by_key: HashMap<CacheKey, Option<(Arc<PieceMasks>, i32, i32)>>,
    /// How much thicker a made bold is, on each side.
    thickening: f32,
    /// The outline's width, when the style has one.
    outline_width: Option<f32>,
}

impl GlyphMasks {
    /// How far the letters' bodies reach beyond the letters.
    fn reach(&self) -> f32 {
        self.thickening + self.outline_width.unwrap_or(0.0)
    }

    /// The empty pixels around a glyph's picture, for what is drawn around it.
    fn pad(&self) -> usize {
        if self.reach() > 0.0 {
            self.reach().ceil() as usize + 1
        } else {
            0
        }
    }

    /// The masks of a glyph, and where they go from its position.
    fn of_glyph(
        &mut self,
        fonts: &mut FontSet,
        key: CacheKey,
    ) -> Option<(Arc<PieceMasks>, i32, i32)> {
        if let Some(known) = self.by_key.get(&key) {
            return known.clone();
        }
        let drawn = self.draw_glyph(fonts, key);
        self.by_key.insert(key, drawn.clone());
        drawn
    }

    fn draw_glyph(
        &self,
        fonts: &mut FontSet,
        key: CacheKey,
    ) -> Option<(Arc<PieceMasks>, i32, i32)> {
        let image = fonts
            .glyph_cache
            .get_image_uncached(&mut fonts.font_system, key)?;
        let (width, height) = (
            image.placement.width as usize,
            image.placement.height as usize,
        );
        if width == 0 || height == 0 {
            return None;
        }
        let mut masks = PieceMasks {
            width,
            height,
            ..PieceMasks::default()
        };
        match image.content {
            SwashContent::Mask => masks.fill = image.data,
            SwashContent::Color | SwashContent::SubpixelMask => {
                let (pixels, _) = image.data.as_chunks::<4>();
                masks.fill = pixels.iter().map(|pixel| pixel[3]).collect();
                masks.colors = Some(pixels.iter().map(|[r, g, b, _]| [*r, *g, *b]).collect());
            }
        }
        if masks.fill.len() != width * height {
            return None;
        }
        let pad = self.pad() as i32;
        Some((
            Arc::new(self.finished(masks)),
            image.placement.left - pad,
            -image.placement.top - pad,
        ))
    }

    /// A glyph's masks with room for its made bold and its outline, and these.
    fn finished(&self, glyph: PieceMasks) -> PieceMasks {
        let pad = self.pad();
        if pad == 0 {
            return PieceMasks {
                body: self.outline_width.is_some().then(|| glyph.fill.clone()),
                ..glyph
            };
        }
        let (width, height) = (glyph.width + 2 * pad, glyph.height + 2 * pad);
        let mut plane = CoveragePlane::empty(width as u32, height as u32);
        for (row, values) in glyph.fill.chunks_exact(glyph.width).enumerate() {
            let start = (row + pad) * width + pad;
            for (padded, value) in plane.values[start..].iter_mut().zip(values) {
                *padded = f32::from(*value) / 255.0;
            }
        }
        // An emoji has its own colours: it is not thickened.
        if self.thickening > 0.0 && glyph.colors.is_none() {
            plane = outline_coverage(&plane, self.thickening);
        }
        let to_bytes = |plane: &CoveragePlane| -> Vec<u8> {
            plane
                .values
                .iter()
                .map(|value| (value * 255.0).round() as u8)
                .collect()
        };
        let colors = glyph.colors.map(|colors| {
            let mut padded = vec![[0; 3]; width * height];
            for (row, values) in colors.chunks_exact(glyph.width).enumerate() {
                let start = (row + pad) * width + pad;
                padded[start..start + glyph.width].copy_from_slice(values);
            }
            padded
        });
        PieceMasks {
            width,
            height,
            fill: to_bytes(&plane),
            body: self
                .outline_width
                .map(|outline_width| to_bytes(&outline_coverage(&plane, outline_width))),
            colors,
        }
    }
}

/// A filled rectangle `width` wide (rounded to whole pixels) and `height` tall,
/// its top edge `top_fraction` of a pixel down.
fn rectangle_mask(width: f32, top_fraction: f32, height: f32) -> PieceMasks {
    let columns = width.round().max(1.0) as usize;
    let bottom = top_fraction + height;
    let rows = bottom.ceil().max(1.0) as usize;
    let mut fill = Vec::with_capacity(columns * rows);
    for row in 0..rows {
        let (row_top, row_bottom) = (row as f32, row as f32 + 1.0);
        let covered = (bottom.min(row_bottom) - top_fraction.max(row_top)).clamp(0.0, 1.0);
        fill.extend(std::iter::repeat_n(
            (covered * 255.0).round() as u8,
            columns,
        ));
    }
    PieceMasks {
        width: columns,
        height: rows,
        fill,
        ..PieceMasks::default()
    }
}

//! Drawing a laid-out text in a pose: its pieces moved, then the light around
//! them, then everything put together.
//!
//! An animated title is drawn again on every frame, on phones too, so this
//! file is written for speed (decision record 0155), on one thread:
//!
//! 1. each piece (a glyph's small picture, made once by `text_layout.rs`) is
//!    copied where it stands still, resampled where it moves, into planes of
//!    bytes: the letters, and their bodies (the letters with their outline);
//! 2. the shadow and the glow are blurred from the bodies at half, a quarter
//!    or an eighth of the size when they are wide: a wide blur has no detail to
//!    lose;
//! 3. the layers are put together row by row, from the bottom: box, shadow,
//!    glow, outline, letters.
//!
//! The effects are made from the letters **where they are**, so they follow
//! them. The box is not: it stays whole, and fades with the text. The picture
//! grows by the same whole number of pixels on both sides when letters fly
//! outside the still text's picture, so the text's middle stays in its middle.

use image::RgbaImage;
use kadr_core::clip::TextStyle;
use kadr_core::color::Color;

use crate::text_layout::{Middle, PieceMasks, TextLayout, TextPiece, finite_or_zero};
use crate::text_motion::{
    RainbowTint, TextLook, TextPose, TextUnit, TextUnitMotion, TextUnitPlace,
};

/// The picture grows by multiples of this many pixels, so that its size does
/// not change on every frame of an animation.
const GROWTH_STEP: i32 = 16;
/// The empty pixels kept between the letters and the picture's edges.
const EMPTY_BORDER: f32 = 1.0;
/// The furthest added letter spacing moves a letter, in font sizes.
const FARTHEST_SPACING_MOVE: f32 = 3.0;
/// A move smaller than this, in pixels, is no move: the letter keeps its
/// sharp edges.
const SMALLEST_MOVE: f32 = 0.02;
/// The blurs narrower than this, in pixels, are not drawn.
const NARROWEST_BLUR: f32 = 0.4;
/// The glow an animation gives a text without one: how far it reaches, in font
/// sizes, and its strength for each unit of glow multiplier above 1.
const BORROWED_GLOW_RADIUS: f32 = 0.32;
const BORROWED_GLOW_STRENGTH: f32 = 0.5;
/// How many times the blurred letters are drawn for a glow at strength 1 (as
/// for subtitles, `text_effects.rs`).
const GLOW_LAYERS_AT_FULL_STRENGTH: f32 = 6.0;
/// The width of a wipe's soft edge, in font sizes.
const WIPE_EDGE_WIDTH: f32 = 0.9;

/// Memory reused from one drawing to the next.
#[derive(Debug, Default)]
pub(crate) struct DrawingBuffers {
    tile: PieceMasks,
    fill: Vec<u8>,
    body: Vec<u8>,
    edge: Vec<u8>,
    colors: Vec<[u8; 3]>,
    blur: BlurBuffers,
}

/// Draws `layout`, laid out in `style`, in `pose`.
pub(crate) fn draw_text(
    layout: &TextLayout,
    style: &TextStyle,
    pose: TextPose,
    buffers: &mut DrawingBuffers,
) -> RgbaImage {
    let look = pose.look(layout.letters.len());
    let (rest_width, rest_height) = layout.picture_size();
    if look.uncovered_fraction <= 0.0 {
        return RgbaImage::new(rest_width, rest_height);
    }
    let moves = PieceMoves::of(layout, pose, &look);
    let glow = shown_glow(style, &look, layout.font_size);
    let light_reach = glow.map_or(layout.light_reach, |glow| {
        let radius = glow.radius_in_pixels;
        (
            layout.light_reach.0.max(radius),
            layout.light_reach.1.max(radius),
        )
    });
    let (growth_x, growth_y) = moves.growth(layout, light_reach);
    let origin = (layout.margin_x + growth_x, layout.margin_y + growth_y);
    let width = rest_width as usize + 2 * growth_x as usize;
    let height = rest_height as usize + 2 * growth_y as usize;

    let has_body = style.outline.is_some();
    let mut planes = Planes::cleared(buffers, width, height, has_body, &moves);
    for (piece, piece_move) in layout.pieces.iter().zip(&moves.pieces) {
        planes.add_piece(piece, piece_move, style.color, origin);
    }
    if let Some(letters_typed) = look.cursor_after_letters
        && let Some((x, y)) = layout.cursor_stops.get(letters_typed)
    {
        let color = [style.color.red, style.color.green, style.color.blue];
        let corner = (x + origin.0, y + origin.1);
        planes.stamp(&layout.cursor, corner, 1.0, color, None);
    }
    if moves.common_blur >= NARROWEST_BLUR {
        planes.blur_all(moves.common_blur);
    }
    let layers = Layers {
        style,
        look: &look,
        glow,
        origin,
        rest: (growth_x as f32, rest_width as f32),
        content: (layout.content_width, layout.content_height),
        font_size: layout.font_size,
    };
    planes.put_together(&layers)
}

// ----- Where the pieces go -----

/// How one piece is drawn.
#[derive(Debug, Clone, Copy)]
struct PieceMove {
    motion: TextUnitMotion,
    /// What it is turned and scaled around, from the text's top-left corner.
    middle: Middle,
    /// How far it moves, in pixels.
    offset: (f32, f32),
    /// The blur of this piece alone, in pixels.
    blur: f32,
    /// Nothing is drawn below this row (from the text's top), for a line rising
    /// out of its lower edge.
    lowest_row: Option<i32>,
}

impl PieceMove {
    /// Whether the piece is only moved by whole pixels.
    fn is_plain(&self) -> bool {
        self.motion.scale_x == 1.0
            && self.motion.scale_y == 1.0
            && self.motion.rotation_in_degrees == 0.0
            && self.offset.0.fract() == 0.0
            && self.offset.1.fract() == 0.0
    }

    /// The corners' extremes of a piece once moved: left, top, right, bottom.
    fn bounds_of(&self, piece: &TextPiece) -> (f32, f32, f32, f32) {
        let (left, top) = (piece.left as f32, piece.top as f32);
        let (right, bottom) = (
            left + piece.masks.width as f32,
            top + piece.masks.height as f32,
        );
        let (sine, cosine) = self.motion.rotation_in_degrees.to_radians().sin_cos();
        let mut bounds = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
            let (x, y) = (
                (x - self.middle.x) * self.motion.scale_x,
                (y - self.middle.y) * self.motion.scale_y,
            );
            let (x, y) = (
                self.middle.x + x * cosine - y * sine + self.offset.0,
                self.middle.y + x * sine + y * cosine + self.offset.1,
            );
            bounds = (
                bounds.0.min(x),
                bounds.1.min(y),
                bounds.2.max(x),
                bounds.3.max(y),
            );
        }
        let lowest = self
            .lowest_row
            .map_or(bounds.3, |row| bounds.3.min(row as f32));
        (
            bounds.0 - self.blur,
            bounds.1 - self.blur,
            bounds.2 + self.blur,
            lowest + self.blur,
        )
    }
}

/// How every piece of a text is drawn in one pose.
struct PieceMoves {
    pieces: Vec<PieceMove>,
    /// The blur every piece shares, in pixels: done once, on all of them.
    common_blur: f32,
    has_tint: bool,
    has_own_colors: bool,
    has_fading_pieces: bool,
}

impl PieceMoves {
    fn of(layout: &TextLayout, pose: TextPose, look: &TextLook) -> Self {
        let unit = pose.unit();
        let count = layout.unit_count(unit);
        let font_size = layout.font_size;
        let spacing = capped_spacing(look, layout.longest_reach_in_slots) * font_size;
        let mut moves = Self {
            pieces: Vec::with_capacity(layout.pieces.len()),
            common_blur: 0.0,
            has_tint: false,
            has_own_colors: false,
            has_fading_pieces: false,
        };
        let mut last: Option<(usize, TextUnitMotion)> = None;
        for piece in &layout.pieces {
            let index = layout.unit_of(piece, unit);
            let motion = match last {
                Some((last_index, motion)) if last_index == index => motion,
                _ => pose.unit_motion(TextUnitPlace { index, count }),
            };
            last = Some((index, motion));
            let mut offset = (
                motion.offset_x_in_font_sizes * font_size + spacing * piece.slots_from_anchor,
                motion.offset_y_in_font_sizes * font_size,
            );
            let mut lowest_row = None;
            if motion.hidden_below_line > 0.0
                && let Some(line) = layout.lines.get(piece.line)
            {
                offset.1 += motion.hidden_below_line * (line.bottom - line.top) as f32;
                lowest_row = Some(line.bottom);
            }
            let blur = motion.blur_in_font_sizes * font_size;
            if unit == TextUnit::Whole {
                moves.common_blur = blur;
            }
            moves.has_tint |= motion.tint.is_some();
            moves.has_own_colors |= piece.masks.colors.is_some();
            moves.has_fading_pieces |= motion.opacity < 1.0;
            moves.pieces.push(PieceMove {
                motion,
                middle: layout.middle_of(unit, index),
                offset: (snapped(offset.0), snapped(offset.1)),
                blur: if unit == TextUnit::Whole || blur < NARROWEST_BLUR {
                    0.0
                } else {
                    blur
                },
                lowest_row,
            });
        }
        moves
    }

    /// How many pixels to add on each side of the still text's picture so that
    /// no piece, nor its light, is cut.
    fn growth(&self, layout: &TextLayout, light_reach: (f32, f32)) -> (i32, i32) {
        let (gap_x, gap_y) = self.smallest_gaps(layout);
        let grown = |gap: f32, reach: f32| {
            let needed = (reach + self.common_blur + EMPTY_BORDER - gap).max(0.0);
            (needed / GROWTH_STEP as f32).ceil() as i32 * GROWTH_STEP
        };
        (grown(gap_x, light_reach.0), grown(gap_y, light_reach.1))
    }

    /// The smallest distances between a visible piece and the edges of the
    /// still text's picture, horizontally and vertically (negative outside).
    fn smallest_gaps(&self, layout: &TextLayout) -> (f32, f32) {
        let (rest_width, rest_height) = layout.picture_size();
        let (margin_x, margin_y) = (layout.margin_x as f32, layout.margin_y as f32);
        let mut gaps = (f32::MAX, f32::MAX);
        for (piece, piece_move) in layout.pieces.iter().zip(&self.pieces) {
            if piece_move.motion.is_invisible() {
                continue;
            }
            let (left, top, right, bottom) = piece_move.bounds_of(piece);
            gaps.0 = gaps
                .0
                .min(left + margin_x)
                .min(rest_width as f32 - margin_x - right);
            gaps.1 = gaps
                .1
                .min(top + margin_y)
                .min(rest_height as f32 - margin_y - bottom);
        }
        gaps
    }
}

/// `offset`, or the whole pixel it almost is.
fn snapped(offset: f32) -> f32 {
    let whole = offset.round();
    if (offset - whole).abs() < SMALLEST_MOVE {
        whole
    } else {
        offset
    }
}

/// The letter spacing a look adds, in font sizes, less for long lines.
fn capped_spacing(look: &TextLook, longest_reach_in_slots: f32) -> f32 {
    let spacing = look.extra_letter_spacing_in_font_sizes;
    let farthest = spacing.abs() * longest_reach_in_slots;
    if spacing > 0.0 && farthest > FARTHEST_SPACING_MOVE {
        spacing * FARTHEST_SPACING_MOVE / farthest
    } else {
        spacing
    }
}

/// The glow drawn: the style's, brighter or dimmer, or one an animation lends.
#[derive(Debug, Clone, Copy)]
struct ShownGlow {
    color: Color,
    radius_in_pixels: f32,
    /// How many times the blurred letters are drawn.
    layer_count: f32,
}

fn shown_glow(style: &TextStyle, look: &TextLook, font_size: f32) -> Option<ShownGlow> {
    match style.glow {
        Some(glow) => Some(ShownGlow {
            color: glow.color,
            radius_in_pixels: finite_or_zero(glow.radius_in_pixels).max(0.0),
            layer_count: GLOW_LAYERS_AT_FULL_STRENGTH
                * finite_or_zero(glow.strength).clamp(0.0, 1.0)
                * look.glow_multiplier,
        }),
        None if look.lent_glow > 0.0 => Some(ShownGlow {
            color: style.color,
            radius_in_pixels: BORROWED_GLOW_RADIUS * font_size,
            layer_count: GLOW_LAYERS_AT_FULL_STRENGTH * BORROWED_GLOW_STRENGTH * look.lent_glow,
        }),
        None => None,
    }
    .filter(|glow| glow.layer_count > 0.0)
}

// ----- The planes -----

/// The letters of the picture being drawn, one byte per pixel and plane.
struct Planes<'buffers> {
    width: usize,
    height: usize,
    tile: &'buffers mut PieceMasks,
    /// The letters.
    fill: &'buffers mut Vec<u8>,
    /// The letters with their outline, which the light comes from; the letters
    /// themselves without an outline.
    body: Option<&'buffers mut Vec<u8>>,
    /// Where the outline is painted, when it is not the whole body: under a
    /// letter that is fading, the outline must not show through it.
    edge: Option<&'buffers mut Vec<u8>>,
    /// The colour of each pixel, when the letters have several.
    colors: Option<&'buffers mut Vec<[u8; 3]>>,
    blur: &'buffers mut BlurBuffers,
}

impl<'buffers> Planes<'buffers> {
    fn cleared(
        buffers: &'buffers mut DrawingBuffers,
        width: usize,
        height: usize,
        has_body: bool,
        moves: &PieceMoves,
    ) -> Self {
        let size = width * height;
        let clear = |plane: &mut Vec<u8>| {
            plane.clear();
            plane.resize(size, 0);
        };
        clear(&mut buffers.fill);
        if has_body {
            clear(&mut buffers.body);
        }
        let has_edge = has_body && moves.has_fading_pieces;
        if has_edge {
            clear(&mut buffers.edge);
        }
        let has_colors = moves.has_tint || moves.has_own_colors;
        if has_colors {
            buffers.colors.clear();
            buffers.colors.resize(size, [0; 3]);
        }
        Self {
            width,
            height,
            tile: &mut buffers.tile,
            fill: &mut buffers.fill,
            body: has_body.then_some(&mut buffers.body),
            edge: has_edge.then_some(&mut buffers.edge),
            colors: has_colors.then_some(&mut buffers.colors),
            blur: &mut buffers.blur,
        }
    }

    /// Draws one piece where its move takes it; `origin` is where the text's
    /// top-left corner is on the picture.
    fn add_piece(
        &mut self,
        piece: &TextPiece,
        piece_move: &PieceMove,
        text_color: Color,
        origin: (i32, i32),
    ) {
        if piece_move.motion.is_invisible() {
            return;
        }
        let tint = piece_move
            .motion
            .tint
            .map(|tint| tinted(text_color, tint))
            .unwrap_or([text_color.red, text_color.green, text_color.blue]);
        let clip = piece_move.lowest_row.map(|row| row + origin.1);
        if piece_move.is_plain() && piece_move.blur == 0.0 {
            let left = piece.left + piece_move.offset.0 as i32 + origin.0;
            let top = piece.top + piece_move.offset.1 as i32 + origin.1;
            self.stamp(
                &piece.masks,
                (left, top),
                piece_move.motion.opacity,
                tint,
                clip,
            );
            return;
        }
        let mut tile = std::mem::take(self.tile);
        let (left, top) = moved_into_tile(piece, piece_move, &mut tile);
        if piece_move.blur > 0.0 {
            blur_masks(&mut tile, piece_move.blur, self.blur);
        }
        self.stamp(
            &tile,
            (left + origin.0, top + origin.1),
            piece_move.motion.opacity,
            tint,
            clip,
        );
        *self.tile = tile;
    }

    /// Draws `masks` over what the planes hold, down to the row `clip`.
    fn stamp(
        &mut self,
        masks: &PieceMasks,
        (left, top): (i32, i32),
        opacity: f32,
        color: [u8; 3],
        clip: Option<i32>,
    ) {
        let height = clip.map_or(self.height as i32, |row| row.min(self.height as i32));
        let first_column = (-left).max(0);
        let last_column = (masks.width as i32).min(self.width as i32 - left);
        if last_column <= first_column {
            return;
        }
        let columns = first_column as usize..last_column as usize;
        let alpha = (opacity.clamp(0.0, 1.0) * 256.0).round() as u16;
        for row in (-top).max(0)..(masks.height as i32).min(height - top) {
            let source = row as usize * masks.width;
            let source = source + columns.start..source + columns.end;
            let target = (top + row) as usize * self.width + (left + first_column) as usize;
            let target = target..target + columns.len();
            let fill = &masks.fill[source.clone()];
            if let Some(colors) = &mut self.colors {
                let own_colors = masks.colors.as_ref().map(|own| &own[source.clone()]);
                for (index, (covered, plane_color)) in
                    fill.iter().zip(&mut colors[target.clone()]).enumerate()
                {
                    if *covered > 0 {
                        *plane_color = own_colors.map_or(color, |own| own[index]);
                    }
                }
            }
            let body = masks.body.as_ref().map(|body| &body[source.clone()]);
            if let (Some(plane), Some(body)) = (&mut self.body, body) {
                for (value, covered) in plane[target.clone()].iter_mut().zip(body) {
                    *value = (*value).max(((u16::from(*covered) * alpha + 128) >> 8) as u8);
                }
            }
            if let (Some(plane), Some(body)) = (&mut self.edge, body) {
                let edge = &mut plane[target.clone()];
                if alpha >= 256 {
                    for (value, covered) in edge.iter_mut().zip(body) {
                        *value = (*value).max(*covered);
                    }
                } else {
                    for ((value, body), fill) in edge.iter_mut().zip(body).zip(fill) {
                        *value = (*value).max(outline_seen_around(*body, *fill, opacity));
                    }
                }
            }
            for (value, covered) in self.fill[target].iter_mut().zip(fill) {
                let covered = (u16::from(*covered) * alpha + 128) >> 8;
                let below = u16::from(*value);
                // `below + covered − below × covered / 255`, rounded.
                let product = below * covered + 128;
                *value = (below + covered - ((product + (product >> 8)) >> 8)) as u8;
            }
        }
    }

    /// Blurs every plane by the same reach.
    fn blur_all(&mut self, reach: f32) {
        let (width, height) = (self.width, self.height);
        if let Some(colors) = &mut self.colors {
            blur_colors(colors, self.fill, (width, height), reach, self.blur);
        }
        self.blur.blur_bytes(self.fill, (width, height), reach);
        if let Some(body) = &mut self.body {
            self.blur.blur_bytes(body, (width, height), reach);
        }
        if let Some(edge) = &mut self.edge {
            self.blur.blur_bytes(edge, (width, height), reach);
        }
    }

    /// The finished picture: the layers from the bottom, box, shadow, glow,
    /// outline, letters.
    fn put_together(&mut self, layers: &Layers<'_>) -> RgbaImage {
        let (width, height) = (self.width, self.height);
        let style = layers.style;
        let light_source: &[u8] = match &self.body {
            Some(body) => body,
            None => self.fill,
        };
        let shadow = style.shadow.map(|shadow| {
            let light = self.blur.soft_light(
                light_source,
                (width, height),
                finite_or_zero(shadow.softness_in_pixels).max(0.0),
            );
            let offset = (
                finite_or_zero(shadow.offset_x_in_pixels),
                finite_or_zero(shadow.offset_y_in_pixels),
            );
            (LightRows::new(light, offset, width), shadow.color)
        });
        let glow = layers.glow.map(|glow| {
            let light = self
                .blur
                .soft_light(light_source, (width, height), glow.radius_in_pixels);
            (
                LightRows::new(light, (0.0, 0.0), width),
                glow_curve(glow.layer_count),
                glow.color,
            )
        });
        let background = style.background.map(|background| {
            let padding = finite_or_zero(background.padding_in_pixels).max(0.0);
            let rounded = RoundedBox {
                left: layers.origin.0 as f32 - padding,
                top: layers.origin.1 as f32 - padding,
                right: layers.origin.0 as f32 + layers.content.0 + padding,
                bottom: layers.origin.1 as f32 + layers.content.1 + padding,
                corner_radius: finite_or_zero(background.corner_radius_in_pixels),
            };
            (rounded, background.color)
        });
        let uncovered = layers.uncovered_columns(width);
        let outline = style.outline.map(|outline| {
            let plane: &[u8] = match (&self.edge, &self.body) {
                (Some(edge), _) => edge,
                (None, Some(body)) => body,
                (None, None) => self.fill,
            };
            (plane, outline.color)
        });

        let mut pixels = vec![0_u8; width * height * 4];
        let mut mixed = RowOfPixels::new(width);
        let mut coverage = vec![0.0_f32; width];
        let mut light_row = LightRowBuffers::default();
        // Letters without any colour are hollow: their outline goes around them
        // instead of filling them.
        let is_hollow = style.color.alpha == 0;
        let mut around_letters = vec![0_u8; if is_hollow { width } else { 0 }];
        for (row, target) in pixels.chunks_exact_mut(width * 4).enumerate() {
            mixed.clear();
            if let Some((rounded, color)) = &background
                && rounded.cover_row(row, &mut coverage)
            {
                mixed.paint(&coverage, *color, layers.look.box_opacity);
            }
            if let Some((light, color)) = &shadow
                && light.cover_row(row, &mut light_row, &mut coverage)
            {
                mixed.paint(&coverage, *color, 1.0);
            }
            if let Some((light, curve, color)) = &glow
                && light.cover_row_through(row, &mut light_row, curve, &mut coverage)
            {
                mixed.paint(&coverage, *color, 1.0);
            }
            let plane_row = row * width..(row + 1) * width;
            let fill = &self.fill[plane_row.clone()];
            if let Some((plane, color)) = &outline {
                let covered = &plane[plane_row.clone()];
                if is_hollow {
                    for ((around, covered), fill) in
                        around_letters.iter_mut().zip(covered).zip(fill)
                    {
                        *around = (u16::from(*covered) * u16::from(255 - *fill) / 255) as u8;
                    }
                    mixed.paint_bytes(&around_letters, *color);
                } else {
                    mixed.paint_bytes(covered, *color);
                }
            }
            match &self.colors {
                Some(colors) => mixed.paint_colors(fill, &colors[plane_row], style.color.alpha),
                None => mixed.paint_bytes(fill, style.color),
            }
            mixed.write_to(target, uncovered.as_deref());
        }
        // The buffer has the size asked for, so this never fails.
        RgbaImage::from_raw(width as u32, height as u32, pixels).unwrap_or_default()
    }
}

/// What is needed to put the planes together.
struct Layers<'style> {
    style: &'style TextStyle,
    look: &'style TextLook,
    glow: Option<ShownGlow>,
    /// Where the text's top-left corner is on the picture.
    origin: (i32, i32),
    /// Where the still text's picture starts on this one, and its width.
    rest: (f32, f32),
    /// The size of the text itself.
    content: (f32, f32),
    font_size: f32,
}

impl Layers<'_> {
    /// How much of each column a wipe has uncovered, `None` without a wipe.
    fn uncovered_columns(&self, width: usize) -> Option<Vec<f32>> {
        let fraction = self.look.uncovered_fraction;
        if fraction >= 1.0 {
            return None;
        }
        let edge = WIPE_EDGE_WIDTH * self.font_size;
        let front = self.rest.0 + (self.rest.1 + edge) * fraction;
        Some(
            (0..width)
                .map(|column| {
                    let behind = ((front - column as f32 - 0.5) / edge).clamp(0.0, 1.0);
                    behind * behind * (3.0 - 2.0 * behind)
                })
                .collect(),
        )
    }
}

/// How much of the outline shows around (and not through) a letter drawn at
/// `opacity`: painted under that letter, the two look like the whole outlined
/// letter at that opacity.
fn outline_seen_around(body: u8, fill: u8, opacity: f32) -> u8 {
    if body == 0 {
        return 0;
    }
    let (body, fill) = (f32::from(body), f32::from(fill) / 255.0);
    let seen = opacity * (1.0 - fill) * body / (1.0 - opacity * fill).max(1e-3);
    (seen + 0.5) as u8
}

/// The vivid colour `tint` gives a text of `color`.
fn tinted(color: Color, tint: RainbowTint) -> [u8; 3] {
    const LEAST_SATURATION: f32 = 0.78;
    const LEAST_BRIGHTNESS: f32 = 0.96;
    /// Below this saturation a colour has no hue of its own.
    const GREY_SATURATION: f32 = 0.12;
    let own = [color.red, color.green, color.blue].map(|channel| f32::from(channel) / 255.0);
    let brightest = own.into_iter().fold(0.0, f32::max);
    let darkest = own.into_iter().fold(1.0, f32::min);
    let range = brightest - darkest;
    let saturation = if brightest > 0.0 {
        range / brightest
    } else {
        0.0
    };
    let own_hue = if saturation < GREY_SATURATION {
        0.0
    } else if brightest == own[0] {
        60.0 * (own[1] - own[2]) / range
    } else if brightest == own[1] {
        120.0 + 60.0 * (own[2] - own[0]) / range
    } else {
        240.0 + 60.0 * (own[0] - own[1]) / range
    };
    let hue = (own_hue + tint.hue_shift_in_degrees).rem_euclid(360.0);
    let saturation = saturation.max(LEAST_SATURATION);
    let brightness = brightest.max(LEAST_BRIGHTNESS);
    // How far each channel's own hue is from this one decides its share.
    let vivid = [0.0, 120.0, 240.0].map(|channel_hue: f32| {
        let distance = ((hue - channel_hue + 540.0).rem_euclid(360.0) - 180.0).abs();
        let share = (2.0 - distance / 60.0).clamp(0.0, 1.0);
        brightness * (1.0 - saturation * (1.0 - share))
    });
    let strength = tint.strength.clamp(0.0, 1.0);
    std::array::from_fn(|index| {
        ((own[index] + (vivid[index] - own[index]) * strength) * 255.0).round() as u8
    })
}

// ----- Moving pieces -----

/// Draws `piece` moved, turned, scaled into `tile` (with room for its blur),
/// and tells where the tile goes, from the text's top-left corner.
fn moved_into_tile(piece: &TextPiece, piece_move: &PieceMove, tile: &mut PieceMasks) -> (i32, i32) {
    let bounds = piece_move.bounds_of(piece);
    let (left, top) = (bounds.0.floor() as i32 - 1, bounds.1.floor() as i32 - 1);
    // A line rising out of its edge is cut when it is stamped, not here.
    let bottom = piece_move.lowest_row.map_or(bounds.3, |row| row as f32);
    let width = (bounds.2.ceil() as i32 + 1 - left).max(1) as usize;
    let height = (bottom.ceil() as i32 + 1 - top).max(1) as usize;
    let masks = &piece.masks;
    tile.width = width;
    tile.height = height;
    let clear = |plane: &mut Vec<u8>| {
        plane.clear();
        plane.resize(width * height, 0);
    };
    clear(&mut tile.fill);
    match (&masks.body, &mut tile.body) {
        (Some(_), Some(body)) => clear(body),
        (Some(_), None) => tile.body = Some(vec![0; width * height]),
        (None, body) => *body = None,
    }
    tile.colors = masks.colors.as_ref().map(|_| vec![[0; 3]; width * height]);

    // From a pixel's middle on the tile back to the piece's own pixels:
    // undo the move, then the turn, then the scale.
    let motion = &piece_move.motion;
    let (sine, cosine) = motion.rotation_in_degrees.to_radians().sin_cos();
    let start = (
        left as f32 + 0.5 - piece_move.offset.0 - piece_move.middle.x,
        top as f32 + 0.5 - piece_move.offset.1 - piece_move.middle.y,
    );
    let own_middle = (
        piece_move.middle.x - piece.left as f32 - 0.5,
        piece_move.middle.y - piece.top as f32 - 0.5,
    );
    let back = |column: f32, row: f32| {
        let (x, y) = (start.0 + column, start.1 + row);
        (
            (x * cosine + y * sine) / motion.scale_x + own_middle.0,
            (y * cosine - x * sine) / motion.scale_y + own_middle.1,
        )
    };
    let sampler = MaskSampler {
        masks,
        origin: back(0.0, 0.0),
        per_column: (cosine / motion.scale_x, -sine / motion.scale_y),
        per_row: (sine / motion.scale_x, cosine / motion.scale_y),
    };
    if motion.rotation_in_degrees == 0.0 {
        sampler.resample_upright(tile);
    } else {
        sampler.resample_turned(tile);
    }
    (left, top)
}

/// Reads a piece's masks at the places a tile's pixels come from: the tile's
/// pixel (column, row) comes from `origin + column × per_column + row ×
/// per_row`.
struct MaskSampler<'piece> {
    masks: &'piece PieceMasks,
    origin: (f32, f32),
    per_column: (f32, f32),
    per_row: (f32, f32),
}

/// Positions between pixels are counted in 256ths.
const SUBPIXELS: f32 = 256.0;

impl MaskSampler<'_> {
    /// Without a turn, columns and rows are independent: each row mixes two
    /// rows of the mask, then each pixel two neighbours of it.
    fn resample_upright(&self, tile: &mut PieceMasks) {
        let masks = self.masks;
        // One empty pixel on each side stands for everything around.
        let columns: Vec<(usize, u32)> = (0..tile.width)
            .map(|column| {
                let x = self.origin.0 + column as f32 * self.per_column.0;
                place_between(x, masks.width)
            })
            .collect();
        let mut mixed_row = vec![0_u16; masks.width + 3];
        for row in 0..tile.height {
            let y = self.origin.1 + row as f32 * self.per_row.1;
            let (above, weight) = place_between(y, masks.height);
            let target = row * tile.width..(row + 1) * tile.width;
            let planes = [
                (Some(&masks.fill), Some(&mut tile.fill)),
                (masks.body.as_ref(), tile.body.as_mut()),
            ];
            for (source, drawn) in planes {
                let (Some(source), Some(drawn)) = (source, drawn) else {
                    continue;
                };
                if !mix_rows(source, masks, (above, weight), &mut mixed_row) {
                    continue;
                }
                for (value, (index, weight)) in drawn[target.clone()].iter_mut().zip(&columns) {
                    let before = u32::from(mixed_row[*index]);
                    let after = u32::from(mixed_row[*index + 1]);
                    *value = ((before * (256 - weight) + after * weight + (1 << 15)) >> 16) as u8;
                }
            }
            if let (Some(source), Some(drawn)) = (&masks.colors, &mut tile.colors) {
                let nearest_row = (above + usize::from(weight >= 128))
                    .saturating_sub(1)
                    .min(masks.height - 1);
                for (value, (index, weight)) in drawn[target].iter_mut().zip(&columns) {
                    let nearest = (index + usize::from(*weight >= 128))
                        .saturating_sub(1)
                        .min(masks.width - 1);
                    *value = source[nearest_row * masks.width + nearest];
                }
            }
        }
    }

    fn resample_turned(&self, tile: &mut PieceMasks) {
        let masks = self.masks;
        let (width, height) = (masks.width as i32, masks.height as i32);
        let fixed = |value: f32| (value * 65_536.0) as i32;
        let step = (fixed(self.per_column.0), fixed(self.per_column.1));
        for row in 0..tile.height {
            let mut x = fixed(self.origin.0 + row as f32 * self.per_row.0);
            let mut y = fixed(self.origin.1 + row as f32 * self.per_row.1);
            for index in row * tile.width..(row + 1) * tile.width {
                let (column, line) = (x >> 16, y >> 16);
                if column >= -1 && line >= -1 && column < width && line < height {
                    let weights = ((x >> 8) & 255, (y >> 8) & 255);
                    let sampled = |plane: &[u8]| {
                        sampled_between(plane, (width, height), (column, line), weights)
                    };
                    tile.fill[index] = sampled(&masks.fill);
                    if let (Some(source), Some(drawn)) = (&masks.body, &mut tile.body) {
                        drawn[index] = sampled(source);
                    }
                    if let (Some(source), Some(drawn)) = (&masks.colors, &mut tile.colors) {
                        let nearest_column = (column + (weights.0 >> 7)).clamp(0, width - 1);
                        let nearest_line = (line + (weights.1 >> 7)).clamp(0, height - 1);
                        drawn[index] = source[(nearest_line * width + nearest_column) as usize];
                    }
                }
                x = x.wrapping_add(step.0);
                y = y.wrapping_add(step.1);
            }
        }
    }
}

/// Which two neighbours of a line of `length` pixels `position` is between,
/// the first counted from the empty pixel before the line, and the second's
/// weight in 256ths.
fn place_between(position: f32, length: usize) -> (usize, u32) {
    let position = (position + 1.0).clamp(0.0, length as f32 + 1.0);
    let index = position as usize;
    (index, ((position - index as f32) * SUBPIXELS) as u32)
}

/// Mixes the rows `above − 1` and `above` of a mask into `mixed`, which starts
/// and ends with empty pixels, in 256ths. False when both are outside.
fn mix_rows(
    plane: &[u8],
    masks: &PieceMasks,
    (above, weight): (usize, u32),
    mixed: &mut [u16],
) -> bool {
    let row_of = |index: usize| {
        (1..=masks.height)
            .contains(&index)
            .then(|| &plane[(index - 1) * masks.width..index * masks.width])
    };
    let inner = &mut mixed[1..=masks.width];
    let (first_weight, second_weight) = ((256 - weight) as u16, weight as u16);
    match (row_of(above), row_of(above + 1)) {
        (Some(first), Some(second)) => {
            for ((value, first), second) in inner.iter_mut().zip(first).zip(second) {
                // At most 255 × 256: fits 16 bits.
                *value = u16::from(*first) * first_weight + u16::from(*second) * second_weight;
            }
        }
        (Some(only), None) => {
            for (value, only) in inner.iter_mut().zip(only) {
                *value = u16::from(*only) * first_weight;
            }
        }
        (None, Some(only)) => {
            for (value, only) in inner.iter_mut().zip(only) {
                *value = u16::from(*only) * second_weight;
            }
        }
        (None, None) => return false,
    }
    true
}

/// The mask's value between four pixels; the pixels around the mask are empty.
#[inline]
fn sampled_between(
    plane: &[u8],
    (width, height): (i32, i32),
    (column, line): (i32, i32),
    (weight_x, weight_y): (i32, i32),
) -> u8 {
    let value_at = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= width || y >= height {
            0
        } else {
            i32::from(plane[(y * width + x) as usize])
        }
    };
    let above = value_at(column, line) * (256 - weight_x) + value_at(column + 1, line) * weight_x;
    let below =
        value_at(column, line + 1) * (256 - weight_x) + value_at(column + 1, line + 1) * weight_x;
    ((above * (256 - weight_y) + below * weight_y + (1 << 15)) >> 16) as u8
}

// ----- Blurs -----

/// Blurred values have 14 bits: 255 becomes 16 320.
const LIGHT_SHIFT: u32 = 6;
const BRIGHTEST_LIGHT: f32 = (255_u32 << LIGHT_SHIFT) as f32;

/// Memory reused from one blur to the next.
#[derive(Debug, Default)]
struct BlurBuffers {
    line: Vec<u16>,
    column_sums: Vec<u32>,
    other: Vec<u16>,
}

/// A plane blurred, at a fraction of its size.
struct SoftLight {
    values: Vec<u16>,
    width: usize,
    height: usize,
    /// How many of the picture's pixels one of its pixels stands for, on each
    /// side.
    shrink: usize,
}

impl BlurBuffers {
    /// `plane` blurred so that it fades out `reach` pixels away: three box
    /// blurs of a third of that reach (as `text_effects.rs` does), on a smaller
    /// picture when the reach is long.
    fn soft_light(
        &mut self,
        plane: &[u8],
        (width, height): (usize, usize),
        reach: f32,
    ) -> SoftLight {
        let shrink = match reach {
            reach if reach < 7.0 => 1,
            reach if reach < 20.0 => 2,
            reach if reach < 56.0 => 4,
            _ => 8,
        };
        let mut light = shrunk(plane, (width, height), shrink);
        let box_radius = reach / 3.0 / shrink as f32;
        if box_radius > 0.0 {
            for _ in 0..3 {
                self.box_blur(&mut light, box_radius);
            }
        }
        light
    }

    /// The mean over a window of `radius` on each side, in both directions; a
    /// fractional radius weighs the outermost values by its fraction.
    fn box_blur(&mut self, light: &mut SoftLight, radius: f32) {
        let window = BoxWindow::of_radius(radius);
        for row in light.values.chunks_exact_mut(light.width) {
            self.line.clear();
            self.line.extend_from_slice(row);
            window.blur_line(&self.line, row);
        }
        window.blur_columns(light, &mut self.column_sums, &mut self.other);
    }

    /// Blurs a plane of bytes in place.
    fn blur_bytes(&mut self, plane: &mut [u8], size: (usize, usize), reach: f32) {
        let light = LightRows::new(self.soft_light(plane, size, reach), (0.0, 0.0), size.0);
        let mut buffers = LightRowBuffers::default();
        for (row, target) in plane.chunks_exact_mut(size.0).enumerate() {
            if light.sample_row(row, &mut buffers) {
                for (value, light) in target.iter_mut().zip(&buffers.row) {
                    *value = ((light + (1 << (LIGHT_SHIFT - 1))) >> LIGHT_SHIFT) as u8;
                }
            } else {
                target.fill(0);
            }
        }
    }
}

/// `plane` made `shrink` times smaller, each pixel the mean of those it stands
/// for (nothing outside the plane).
fn shrunk(plane: &[u8], (width, height): (usize, usize), shrink: usize) -> SoftLight {
    let (small_width, small_height) = (width.div_ceil(shrink), height.div_ceil(shrink));
    let mut values = vec![0_u16; small_width * small_height];
    if shrink == 1 {
        for (value, byte) in values.iter_mut().zip(plane) {
            *value = u16::from(*byte) << LIGHT_SHIFT;
        }
    } else {
        // Sums of up to 64 bytes, brought to 14 bits.
        let shift = LIGHT_SHIFT - 2 * shrink.ilog2();
        let mut sums = vec![0_u16; width];
        for (rows, target) in plane
            .chunks(width * shrink)
            .zip(values.chunks_exact_mut(small_width))
        {
            sums.fill(0);
            for row in rows.chunks_exact(width) {
                for (sum, byte) in sums.iter_mut().zip(row) {
                    *sum += u16::from(*byte);
                }
            }
            for (value, group) in target.iter_mut().zip(sums.chunks(shrink)) {
                *value = group.iter().sum::<u16>() << shift;
            }
        }
    }
    SoftLight {
        values,
        width: small_width,
        height: small_height,
        shrink,
    }
}

/// The window of one box blur.
struct BoxWindow {
    /// How many whole pixels it covers on each side.
    whole: usize,
    /// The weights of a whole pixel and of the two outermost ones.
    inner_weight: u32,
    outer_weight: u32,
}

/// Weights are counted in 2¹⁷ths: the largest sum still fits 32 bits.
const WEIGHT_SHIFT: u32 = 17;

impl BoxWindow {
    fn of_radius(radius: f32) -> Self {
        let whole = radius.floor();
        let inner = (1 << WEIGHT_SHIFT) as f32 / (2.0 * radius + 1.0);
        Self {
            whole: whole as usize,
            inner_weight: inner.round() as u32,
            outer_weight: (inner * (radius - whole)).round() as u32,
        }
    }

    #[inline]
    fn mean(&self, inner_sum: u32, outer_sum: u32) -> u16 {
        ((inner_sum * self.inner_weight
            + outer_sum * self.outer_weight
            + (1 << (WEIGHT_SHIFT - 1)))
            >> WEIGHT_SHIFT) as u16
    }

    fn blur_line(&self, line: &[u16], blurred: &mut [u16]) {
        let count = line.len();
        let at = |index: usize| line.get(index).map_or(0, |value| u32::from(*value));
        let mut sum: u32 = line.iter().take(self.whole).map(|v| u32::from(*v)).sum();
        for (index, value) in blurred.iter_mut().enumerate().take(count) {
            sum += at(index + self.whole);
            if index > self.whole {
                sum -= at(index - self.whole - 1);
            }
            let before = if index > self.whole {
                at(index - self.whole - 1)
            } else {
                0
            };
            *value = self.mean(sum, before + at(index + self.whole + 1));
        }
    }

    /// The same down the columns, all of them at once, row after row.
    fn blur_columns(&self, light: &mut SoftLight, sums: &mut Vec<u32>, source: &mut Vec<u16>) {
        let (width, height) = (light.width, light.height);
        source.clear();
        source.extend_from_slice(&light.values);
        sums.clear();
        sums.resize(width, 0);
        let empty = vec![0_u16; width];
        let row_of = |index: usize| {
            if index < height {
                &source[index * width..(index + 1) * width]
            } else {
                &empty[..]
            }
        };
        for index in 0..self.whole {
            for (sum, value) in sums.iter_mut().zip(row_of(index)) {
                *sum += u32::from(*value);
            }
        }
        for (index, target) in light.values.chunks_exact_mut(width).enumerate() {
            let before = if index > self.whole {
                row_of(index - self.whole - 1)
            } else {
                &empty[..]
            };
            let entering = row_of(index + self.whole);
            let after = row_of(index + self.whole + 1);
            for ((((value, sum), before), entering), after) in target
                .iter_mut()
                .zip(sums.iter_mut())
                .zip(before)
                .zip(entering)
                .zip(after)
            {
                *sum = *sum + u32::from(*entering) - u32::from(*before);
                *value = self.mean(*sum, u32::from(*before) + u32::from(*after));
            }
        }
    }
}

/// A blurred plane read back at the picture's size, moved by an offset.
struct LightRows {
    light: SoftLight,
    offset_y: f32,
    /// For each column of the picture, the two pixels of the light it is
    /// between (the first counted from an empty one before the row).
    columns: Vec<(u32, u32)>,
    /// Whether each column is exactly one pixel of the light, `shift` further.
    whole_shift: Option<isize>,
}

/// One row of light, and the row of the small picture it is read from.
#[derive(Default)]
struct LightRowBuffers {
    small: Vec<u16>,
    row: Vec<u16>,
}

impl LightRows {
    fn new(light: SoftLight, (offset_x, offset_y): (f32, f32), width: usize) -> Self {
        let shrink = light.shrink as f32;
        let whole_shift =
            (light.shrink == 1 && offset_x.fract() == 0.0).then_some(offset_x as isize);
        let columns = (0..width)
            .map(|column| {
                let x = (column as f32 + 0.5 - offset_x) / shrink - 0.5;
                let (index, weight) = place_between(x, light.width);
                (index as u32, weight)
            })
            .collect();
        Self {
            light,
            offset_y,
            columns,
            whole_shift,
        }
    }

    /// Reads one row of the picture into `buffers.row`; false when it is dark.
    fn sample_row(&self, row: usize, buffers: &mut LightRowBuffers) -> bool {
        let light = &self.light;
        let y = (row as f32 + 0.5 - self.offset_y) / light.shrink as f32 - 0.5;
        let (above, weight) = place_between(y, light.height);
        let row_of = |index: usize| {
            (1..=light.height)
                .contains(&index)
                .then(|| &light.values[(index - 1) * light.width..index * light.width])
        };
        let small = &mut buffers.small;
        small.clear();
        small.resize(light.width + 3, 0);
        let inner = &mut small[1..=light.width];
        let mut brightest = 0;
        match (row_of(above), row_of(above + 1)) {
            (Some(first), Some(second)) => {
                for ((value, first), second) in inner.iter_mut().zip(first).zip(second) {
                    *value =
                        ((u32::from(*first) * (256 - weight) + u32::from(*second) * weight + 128)
                            >> 8) as u16;
                    brightest |= *value;
                }
            }
            (first, second) => {
                let (Some(only), weight) = (match first {
                    Some(first) => (Some(first), 256 - weight),
                    None => (second, weight),
                }) else {
                    return false;
                };
                for (value, only) in inner.iter_mut().zip(only) {
                    *value = ((u32::from(*only) * weight + 128) >> 8) as u16;
                    brightest |= *value;
                }
            }
        }
        if brightest == 0 {
            return false;
        }
        buffers.row.clear();
        match self.whole_shift {
            Some(0) => {
                let width = self.columns.len().min(light.width);
                buffers.row.extend_from_slice(&small[1..=width]);
            }
            _ => buffers
                .row
                .extend(self.columns.iter().map(|(index, weight)| {
                    let index = *index as usize;
                    let (before, after) = (u32::from(small[index]), u32::from(small[index + 1]));
                    ((before * (256 - weight) + after * weight + 128) >> 8) as u16
                })),
        }
        true
    }

    /// One row of the picture, from 0 to 1; false when it is dark.
    fn cover_row(&self, row: usize, buffers: &mut LightRowBuffers, coverage: &mut [f32]) -> bool {
        if !self.sample_row(row, buffers) {
            return false;
        }
        for (value, light) in coverage.iter_mut().zip(&buffers.row) {
            *value = f32::from(*light) * (1.0 / BRIGHTEST_LIGHT);
        }
        true
    }

    /// The same, each value taken through `curve`.
    fn cover_row_through(
        &self,
        row: usize,
        buffers: &mut LightRowBuffers,
        curve: &[f32; GLOW_CURVE_LENGTH],
        coverage: &mut [f32],
    ) -> bool {
        if !self.sample_row(row, buffers) {
            return false;
        }
        for (value, light) in coverage.iter_mut().zip(&buffers.row) {
            *value = curve[usize::from(light >> GLOW_CURVE_SHIFT) & (GLOW_CURVE_LENGTH - 1)];
        }
        true
    }
}

/// The glow's curve has a value for every eighth of the light's levels.
const GLOW_CURVE_SHIFT: u32 = 3;
const GLOW_CURVE_LENGTH: usize = 2_048;

/// The glow's opacity for each level of light: as if the light were drawn
/// `layer_count` times.
fn glow_curve(layer_count: f32) -> Box<[f32; GLOW_CURVE_LENGTH]> {
    let mut curve = Box::new([0.0; GLOW_CURVE_LENGTH]);
    for (index, value) in curve.iter_mut().enumerate() {
        let level = ((index << GLOW_CURVE_SHIFT) as f32 / BRIGHTEST_LIGHT).min(1.0);
        *value = 1.0 - (1.0 - level).powf(layer_count);
    }
    curve
}

/// Blurs one piece's masks; the tile has room for it.
fn blur_masks(masks: &mut PieceMasks, reach: f32, buffers: &mut BlurBuffers) {
    let size = (masks.width, masks.height);
    if let Some(colors) = &mut masks.colors {
        blur_colors(colors, &masks.fill, size, reach, buffers);
    }
    buffers.blur_bytes(&mut masks.fill, size, reach);
    if let Some(body) = &mut masks.body {
        buffers.blur_bytes(body, size, reach);
    }
}

/// Blurs colours with their coverage, so that an uncovered pixel's colour never
/// shows: each channel is blurred as light, then divided by the light there is.
fn blur_colors(
    colors: &mut [[u8; 3]],
    fill: &[u8],
    size: (usize, usize),
    reach: f32,
    buffers: &mut BlurBuffers,
) {
    let mut total = fill.to_vec();
    buffers.blur_bytes(&mut total, size, reach);
    for channel in 0..3 {
        let mut light: Vec<u8> = colors
            .iter()
            .zip(fill)
            .map(|(color, covered)| {
                ((u16::from(color[channel]) * u16::from(*covered) + 127) / 255) as u8
            })
            .collect();
        buffers.blur_bytes(&mut light, size, reach);
        for ((color, light), total) in colors.iter_mut().zip(&light).zip(&total) {
            if *total > 0 {
                color[channel] = (u32::from(*light) * 255 / u32::from(*total)).min(255) as u8;
            }
        }
    }
}

// ----- Putting the layers together -----

/// A rectangle with rounded corners.
struct RoundedBox {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    corner_radius: f32,
}

impl RoundedBox {
    /// How much of each pixel of a row the box covers, anti-aliased by the
    /// distance of the pixel's middle to its edge; false when it covers none.
    fn cover_row(&self, row: usize, coverage: &mut [f32]) -> bool {
        let y = row as f32 + 0.5;
        if y < self.top - 1.0 || y > self.bottom + 1.0 {
            return false;
        }
        let half_width = ((self.right - self.left) / 2.0).max(0.0);
        let half_height = ((self.bottom - self.top) / 2.0).max(0.0);
        let radius = self.corner_radius.clamp(0.0, half_width.min(half_height));
        let centre_x = (self.left + self.right) / 2.0;
        let distance_y = (y - (self.top + self.bottom) / 2.0).abs() - (half_height - radius);
        // Between the rounded ends the row is covered evenly.
        let even = (0.5 + radius - distance_y).clamp(0.0, 1.0);
        for (column, value) in coverage.iter_mut().enumerate() {
            let distance_x = (column as f32 + 0.5 - centre_x).abs() - (half_width - radius);
            *value = if distance_x <= 0.0 && distance_y >= 0.0 {
                even
            } else {
                let outside = (distance_x.max(0.0).powi(2) + distance_y.max(0.0).powi(2)).sqrt();
                let inside = distance_x.max(distance_y).min(0.0);
                (0.5 + radius - outside - inside).clamp(0.0, 1.0)
            };
        }
        true
    }
}

/// One row being mixed, each colour multiplied by its opacity, from 0 to 1.
struct RowOfPixels {
    red: Vec<f32>,
    green: Vec<f32>,
    blue: Vec<f32>,
    alpha: Vec<f32>,
    is_empty: bool,
}

impl RowOfPixels {
    fn new(width: usize) -> Self {
        Self {
            red: vec![0.0; width],
            green: vec![0.0; width],
            blue: vec![0.0; width],
            alpha: vec![0.0; width],
            is_empty: true,
        }
    }

    fn clear(&mut self) {
        if !self.is_empty {
            for plane in [
                &mut self.red,
                &mut self.green,
                &mut self.blue,
                &mut self.alpha,
            ] {
                plane.fill(0.0);
            }
            self.is_empty = true;
        }
    }

    /// Draws `color` where `coverage` says, over what the row holds.
    fn paint(&mut self, coverage: &[f32], color: Color, opacity: f32) {
        self.is_empty = false;
        let strength = f32::from(color.alpha) / 255.0 * opacity;
        let channels =
            [color.red, color.green, color.blue, 255].map(|channel| f32::from(channel) / 255.0);
        let planes = [
            &mut self.red,
            &mut self.green,
            &mut self.blue,
            &mut self.alpha,
        ];
        for (plane, channel) in planes.into_iter().zip(channels) {
            for (value, covered) in plane.iter_mut().zip(coverage) {
                let covered = covered * strength;
                *value += (channel - *value) * covered;
            }
        }
    }

    /// Like [`RowOfPixels::paint`], from bytes, only where there are any.
    fn paint_bytes(&mut self, covered: &[u8], color: Color) {
        let Some(span) = covered_span(covered) else {
            return;
        };
        self.is_empty = false;
        let strength = f32::from(color.alpha) / (255.0 * 255.0);
        let channels =
            [color.red, color.green, color.blue, 255].map(|channel| f32::from(channel) / 255.0);
        let planes = [
            &mut self.red,
            &mut self.green,
            &mut self.blue,
            &mut self.alpha,
        ];
        for (plane, channel) in planes.into_iter().zip(channels) {
            for (value, covered) in plane[span.clone()].iter_mut().zip(&covered[span.clone()]) {
                *value += (channel - *value) * (f32::from(*covered) * strength);
            }
        }
    }

    /// Draws letters that have a colour for each pixel.
    fn paint_colors(&mut self, covered: &[u8], colors: &[[u8; 3]], alpha: u8) {
        let Some(span) = covered_span(covered) else {
            return;
        };
        self.is_empty = false;
        let strength = f32::from(alpha) / (255.0 * 255.0);
        for index in span {
            let share = f32::from(covered[index]) * strength;
            let [red, green, blue] =
                colors[index].map(|channel| f32::from(channel) * (1.0 / 255.0));
            self.red[index] += (red - self.red[index]) * share;
            self.green[index] += (green - self.green[index]) * share;
            self.blue[index] += (blue - self.blue[index]) * share;
            self.alpha[index] += (1.0 - self.alpha[index]) * share;
        }
    }

    /// Writes the row as straight-alpha bytes, its opacity multiplied by
    /// `uncovered` when there is one.
    fn write_to(&self, target: &mut [u8], uncovered: Option<&[f32]>) {
        if self.is_empty {
            return;
        }
        let (pixels, _) = target.as_chunks_mut::<4>();
        for (index, pixel) in pixels.iter_mut().enumerate() {
            let alpha = self.alpha[index];
            let to_byte = 255.0 / alpha.max(1e-6);
            let shown = alpha * uncovered.map_or(1.0, |uncovered| uncovered[index]);
            *pixel = [
                (self.red[index] * to_byte + 0.5) as u8,
                (self.green[index] * to_byte + 0.5) as u8,
                (self.blue[index] * to_byte + 0.5) as u8,
                (shown * 255.0 + 0.5) as u8,
            ];
        }
    }
}

/// From the first covered pixel of a row to the last, `None` when it is empty.
fn covered_span(covered: &[u8]) -> Option<std::ops::Range<usize>> {
    let first = covered.iter().position(|value| *value > 0)?;
    let last = covered.iter().rposition(|value| *value > 0)?;
    Some(first..last + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rounded_box_has_soft_round_corners() {
        let covered = |corner_radius, column: usize, row| {
            let rounded = RoundedBox {
                left: 5.0,
                top: 5.0,
                right: 35.0,
                bottom: 25.0,
                corner_radius,
            };
            let mut coverage = vec![0.0; 40];
            rounded.cover_row(row, &mut coverage);
            coverage[column]
        };
        assert_eq!(covered(8.0, 20, 15), 1.0);
        assert_eq!(covered(8.0, 2, 15), 0.0);
        assert_eq!(covered(8.0, 5, 5), 0.0, "the corner is cut");
        assert_eq!(covered(8.0, 20, 5), 1.0, "the top edge is straight");
        assert_eq!(covered(0.0, 5, 5), 1.0);
    }
}

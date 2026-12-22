//! Text templates: ready-made titles that already move (decision record 0155).
//!
//! A template is pure data: a look written for letters 100 pixels tall, how
//! large those letters are on the canvas, where the title goes, and how it
//! appears, lives and disappears. Its fonts are part of Kadr, so a template
//! looks the same on every computer and phone.
//!
//! Applying one keeps the title's words and timing. The letters get the
//! template's size, made smaller when a line would be wider than
//! [`WIDEST_LINE`] of the canvas; the title goes to the template's place unless
//! the user moved it ([`is_at_a_default_place`]).
//!
//! The interfaces and Claude's tools share the edits themselves
//! ([`apply_text_template`], [`set_text_animations`]): each runs inside the
//! caller's transaction, so that everything is one undo step.

use std::sync::OnceLock;

use kadr_core::clip::{AnimatableProperty, Clip, ClipContent, TextContent, TextStyle};
use kadr_core::color::Color;
use kadr_core::commands::{
    ClipEdge, SetClipPropertyValue, SetClipText, SetTextAnimation, SetTextLoopAnimation,
};
use kadr_core::error::EditError;
use kadr_core::history::Transaction;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::text_animation::{
    TextAnimation, TextAnimationSet, TextAnimationStyle, TextLoopAnimation, TextLoopStyle,
};
use kadr_core::time::TimeSpan;
use kadr_core::transition::SlideDirection;

use crate::fonts::width_of_title_lines;

/// The widest line a template writes, as a fraction of the canvas width: larger
/// letters are made smaller.
pub const WIDEST_LINE: f32 = 0.88;

/// Where a title written as a subtitle goes, as a fraction of the canvas height
/// below its middle. A title left there was never moved by hand.
pub const SUBTITLE_PLACE: f32 = 0.38;

/// The font size the templates' looks are written for.
const WRITTEN_FOR_FONT_SIZE_IN_PIXELS: f32 = 100.0;

/// What a template is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextTemplateCategory {
    /// The looks of today's short videos.
    Trending,
    /// Opening titles, chapters, names.
    Titles,
    /// A diary, a trip, a day.
    Vlog,
    /// Calls, questions, prices, news.
    Social,
    /// Weddings, fashion, culture.
    Elegant,
    /// Signs, tapes, typewriters.
    Retro,
    /// Comics and toys.
    Fun,
}

impl TextTemplateCategory {
    /// Every category, in the order they are offered.
    pub const ALL: [Self; 7] = [
        Self::Trending,
        Self::Titles,
        Self::Vlog,
        Self::Social,
        Self::Elegant,
        Self::Retro,
        Self::Fun,
    ];

    /// Its name for programs.
    pub fn id(self) -> &'static str {
        match self {
            Self::Trending => "trending",
            Self::Titles => "titles",
            Self::Vlog => "vlog",
            Self::Social => "social",
            Self::Elegant => "elegant",
            Self::Retro => "retro",
            Self::Fun => "fun",
        }
    }
}

/// A ready-made title that already moves.
#[derive(Debug, Clone, PartialEq)]
pub struct TextTemplate {
    /// Its name for programs (`"big_headline"`); interfaces translate it.
    pub id: &'static str,
    /// The category it is listed in.
    pub category: TextTemplateCategory,
    /// How it moves.
    pub animations: TextAnimationSet,
    /// The look, written for letters 100 pixels tall.
    look: TextStyle,
    /// The font size, as a fraction of the canvas's shorter side.
    size: f32,
    /// How far below the canvas's middle it goes, as a fraction of its height
    /// (negative: above).
    place: f32,
}

impl TextTemplate {
    /// The template's font size on a canvas, in pixels, before any line is
    /// found too wide.
    fn full_font_size_on(&self, canvas_size: PictureSize) -> f32 {
        let shorter_side = canvas_size
            .width_in_pixels
            .min(canvas_size.height_in_pixels) as f32;
        (shorter_side * self.size).round().max(1.0)
    }

    /// The look of a title of these words on a canvas: the letters are smaller
    /// than usual when a line would not fit.
    pub fn style_for(&self, text: &str, canvas_size: PictureSize) -> TextStyle {
        let full_size = self.full_font_size_on(canvas_size);
        let style = self.look_at(full_size);
        let widest = WIDEST_LINE * canvas_size.width_in_pixels as f32;
        let width = width_of_title_lines(text, &style);
        if width <= widest {
            return style;
        }
        self.look_at((full_size * widest / width).floor().max(1.0))
    }

    fn look_at(&self, font_size_in_pixels: f32) -> TextStyle {
        TextStyle {
            font_size_in_pixels,
            ..self
                .look
                .scaled_by(font_size_in_pixels / WRITTEN_FOR_FONT_SIZE_IN_PIXELS)
        }
    }

    /// Where the title goes: how far below the canvas's middle, in pixels.
    pub fn place_on(&self, canvas_size: PictureSize) -> f32 {
        place_in_pixels(self.place, canvas_size)
    }
}

fn place_in_pixels(fraction: f32, canvas_size: PictureSize) -> f32 {
    (canvas_size.height_in_pixels as f32 * fraction).round()
}

/// Every template, category by category.
pub fn text_templates() -> &'static [TextTemplate] {
    static TEMPLATES: OnceLock<Vec<TextTemplate>> = OnceLock::new();
    TEMPLATES.get_or_init(written_templates)
}

/// The template called `id`, in any case.
pub fn text_template_named(id: &str) -> Option<&'static TextTemplate> {
    text_templates()
        .iter()
        .find(|template| template.id.eq_ignore_ascii_case(id.trim()))
}

// ----- Applying -----

/// Whether title `clip` stands where Kadr first puts one: in the middle, where
/// a subtitle goes, or at a template's place. Anywhere else, or moving on
/// keyframes, the user put it there.
pub fn is_at_a_default_place(clip: &Clip, canvas_size: PictureSize) -> bool {
    let (x, y) = (
        &clip.transform.position_x_in_pixels,
        &clip.transform.position_y_in_pixels,
    );
    if x.is_animated() || y.is_animated() || x.constant_value != 0.0 {
        return false;
    }
    [0.0, SUBTITLE_PLACE]
        .into_iter()
        .chain(text_templates().iter().map(|template| template.place))
        .any(|place| place_in_pixels(place, canvas_size) == y.constant_value)
}

/// Gives title `clip_id` the look, the size and the animations of `template`,
/// and its place unless the user moved the title. The words and the timing
/// stay.
///
/// # Errors
///
/// When the clip is gone or is not a title.
pub fn apply_text_template(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    template: &TextTemplate,
) -> Result<(), EditError> {
    let canvas_size = transaction.project().settings().canvas_size;
    let (clip, text) = title_named(transaction.project(), clip_id)?;
    let words = text.text.clone();
    let takes_its_place = is_at_a_default_place(clip, canvas_size);
    let current_place = clip.transform.position_y_in_pixels.constant_value;
    let style = template.style_for(&words, canvas_size);
    transaction.execute(SetClipText::new(clip_id, words).with_style(style))?;
    set_text_animations(transaction, clip_id, &template.animations)?;
    let place = template.place_on(canvas_size);
    if takes_its_place && place != current_place {
        transaction.execute(SetClipPropertyValue::new(
            clip_id,
            AnimatableProperty::PositionY,
            place,
        ))?;
    }
    Ok(())
}

/// Replaces the three animations of title `clip_id`; those `animations` does
/// not have are removed.
///
/// # Errors
///
/// When the clip is gone or is not a title, or an animation breaks a rule.
pub fn set_text_animations(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    animations: &TextAnimationSet,
) -> Result<(), EditError> {
    let current = title_named(transaction.project(), clip_id)?.1.animations();
    if current.entry != animations.entry {
        transaction.execute(SetTextAnimation::new(
            clip_id,
            ClipEdge::Start,
            animations.entry,
        ))?;
    }
    if current.looping != animations.looping {
        transaction.execute(SetTextLoopAnimation::new(clip_id, animations.looping))?;
    }
    if current.exit != animations.exit {
        transaction.execute(SetTextAnimation::new(
            clip_id,
            ClipEdge::End,
            animations.exit,
        ))?;
    }
    Ok(())
}

fn title_named(project: &Project, clip_id: ClipId) -> Result<(&Clip, &TextContent), EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    match &clip.content {
        ClipContent::Text(text) => Ok((clip, text)),
        ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => {
            Err(EditError::NotATextClip { clip_id })
        }
    }
}

// ----- The templates -----

/// Nearly black: softer than black on a video, and as readable.
const INK: Color = Color::from_rgb(17, 17, 17);
const WHITE: Color = Color::WHITE;
/// A warm white.
const CREAM: Color = Color::from_rgb(255, 243, 220);

const fn see_through_black(alpha: u8) -> Color {
    Color {
        alpha,
        ..Color::BLACK
    }
}

fn letters(family: &str, color: Color) -> TextStyle {
    TextStyle::written_in(family, color, WRITTEN_FOR_FONT_SIZE_IN_PIXELS)
}

/// An entry or exit, with its duration in milliseconds.
type Edge = (TextAnimationStyle, u64);
/// A loop, with its period in milliseconds.
type Loop = (TextLoopStyle, u64);

fn moves(entry: Edge, looping: Option<Loop>, exit: Edge) -> TextAnimationSet {
    let edge = |(style, milliseconds)| {
        Some(TextAnimation {
            style,
            duration: TimeSpan::from_milliseconds(milliseconds),
        })
    };
    TextAnimationSet {
        entry: edge(entry),
        looping: looping.map(|(style, milliseconds)| TextLoopAnimation {
            style,
            period: TimeSpan::from_milliseconds(milliseconds),
        }),
        exit: edge(exit),
    }
}

fn written_templates() -> Vec<TextTemplate> {
    use TextAnimationStyle as Edge;
    use TextLoopStyle as Loop;
    use TextTemplateCategory as Category;

    let template = |id, category, look, size, place, animations| TextTemplate {
        id,
        category,
        animations,
        look,
        size,
        place,
    };
    let slide = |direction| Edge::Slide { direction };
    vec![
        // ----- Trending -----
        template(
            "bold_caption",
            Category::Trending,
            letters("Poppins", WHITE)
                .in_bold()
                .with_outline(Color::BLACK, 7.0),
            0.095,
            0.2,
            moves((Edge::WordPop, 700), None, (Edge::Fade, 250)),
        ),
        template(
            "punch_word",
            Category::Trending,
            letters("Anton", Color::from_rgb(255, 230, 0))
                .in_uppercase()
                .with_letter_spacing(1.0)
                .with_outline(INK, 5.0)
                .with_shadow(INK, (6.0, 7.0), 0.0),
            0.19,
            0.0,
            moves((Edge::Stamp, 550), None, (Edge::ZoomOut, 250)),
        ),
        template(
            "coral_tag",
            Category::Trending,
            letters("Poppins", WHITE).in_bold().with_background(
                Color::from_rgb(255, 72, 88),
                32.0,
                22.0,
            ),
            0.085,
            0.2,
            moves((Edge::ElasticSlide, 800), None, (Edge::Pop, 300)),
        ),
        template(
            "night_neon",
            Category::Trending,
            letters("Pacifico", Color::from_rgb(255, 236, 244)).with_glow(
                Color::from_rgb(255, 46, 136),
                28.0,
                0.95,
            ),
            0.15,
            0.0,
            moves(
                (Edge::NeonFlicker, 1000),
                Some((Loop::GlowPulse, 2200)),
                (Edge::NeonFlicker, 500),
            ),
        ),
        template(
            "soft_focus",
            Category::Trending,
            letters("League Spartan", WHITE)
                .in_bold()
                .with_letter_spacing(-2.0),
            0.15,
            0.0,
            moves(
                (Edge::BlurByLetter, 900),
                Some((Loop::SlowZoom, 8000)),
                (Edge::BlurIn, 400),
            ),
        ),
        // ----- Titles -----
        template(
            "big_headline",
            Category::Titles,
            letters("Anton", WHITE)
                .in_uppercase()
                .with_letter_spacing(1.0),
            0.21,
            0.0,
            moves((Edge::LineReveal, 800), None, (Edge::LineReveal, 500)),
        ),
        template(
            "wide_cinema",
            Category::Titles,
            letters("Inter", WHITE)
                .in_uppercase()
                .with_letter_spacing(38.0),
            0.055,
            0.0,
            moves(
                (Edge::TrackingExpand, 1600),
                Some((Loop::SlowZoom, 9000)),
                (Edge::Fade, 700),
            ),
        ),
        template(
            "name_strip",
            Category::Titles,
            letters("Inter", INK)
                .in_bold()
                .with_background(WHITE, 36.0, 0.0),
            0.055,
            0.32,
            moves((Edge::Wipe, 600), None, (Edge::Wipe, 400)),
        ),
        template(
            "chapter",
            Category::Titles,
            TextStyle {
                is_underlined: true,
                ..letters("Oswald", WHITE)
                    .in_uppercase()
                    .with_letter_spacing(9.0)
            },
            0.11,
            0.0,
            moves((Edge::RiseByLetter, 900), None, (Edge::Fade, 400)),
        ),
        template(
            "impact",
            Category::Titles,
            letters("Archivo Black", WHITE)
                .in_uppercase()
                .with_letter_spacing(-3.0),
            0.15,
            0.0,
            moves(
                (Edge::ZoomOut, 450),
                Some((Loop::Pulse, 1600)),
                (Edge::ZoomIn, 300),
            ),
        ),
        // ----- Vlog -----
        template(
            "handwritten_note",
            Category::Vlog,
            letters("Caveat", WHITE)
                .in_bold()
                .with_shadow(see_through_black(120), (0.0, 3.0), 9.0),
            0.17,
            0.0,
            moves((Edge::TypeOn, 1000), None, (Edge::Fade, 400)),
        ),
        template(
            "travel_diary",
            Category::Vlog,
            letters("Amatic SC", WHITE)
                .in_uppercase()
                .with_letter_spacing(6.0),
            0.22,
            0.0,
            moves((Edge::DropByLetter, 1000), None, (Edge::DropByLetter, 600)),
        ),
        template(
            "day_marker",
            Category::Vlog,
            letters("Permanent Marker", Color::from_rgb(255, 216, 77)),
            0.14,
            -0.28,
            moves((Edge::Wipe, 700), None, (Edge::Wipe, 400)),
        ),
        template(
            "soft_diary",
            Category::Vlog,
            letters("Libre Caslon Text", CREAM),
            0.075,
            0.26,
            moves(
                (Edge::BlurIn, 900),
                Some((Loop::Float, 3200)),
                (Edge::BlurIn, 500),
            ),
        ),
        template(
            "weekend_script",
            Category::Vlog,
            letters("Dancing Script", WHITE).in_bold().with_shadow(
                see_through_black(110),
                (0.0, 3.0),
                10.0,
            ),
            0.17,
            0.0,
            moves((Edge::Wipe, 1100), None, (Edge::Fade, 400)),
        ),
        // ----- Social -----
        template(
            "follow_pill",
            Category::Social,
            letters("Poppins", INK).with_background(WHITE, 42.0, 110.0),
            0.065,
            0.32,
            moves(
                (Edge::Pop, 500),
                Some((Loop::Pulse, 1400)),
                (Edge::Pop, 300),
            ),
        ),
        template(
            "question_box",
            Category::Social,
            letters("League Spartan", WHITE).in_bold().with_background(
                Color::from_rgb(31, 94, 255),
                40.0,
                24.0,
            ),
            0.085,
            -0.28,
            moves((Edge::Flip, 600), None, (Edge::Flip, 350)),
        ),
        template(
            "price_tag",
            Category::Social,
            letters("Rubik Mono One", INK).with_background(
                Color::from_rgb(200, 255, 46),
                30.0,
                0.0,
            ),
            0.1,
            0.2,
            moves(
                (Edge::Stamp, 500),
                Some((Loop::Jelly, 1600)),
                (Edge::ZoomOut, 250),
            ),
        ),
        template(
            "breaking_news",
            Category::Social,
            letters("Oswald", WHITE)
                .in_bold()
                .in_uppercase()
                .with_letter_spacing(2.0)
                .with_background(Color::from_rgb(214, 32, 28), 30.0, 0.0),
            0.085,
            0.32,
            moves(
                (slide(SlideDirection::Left), 450),
                None,
                (slide(SlideDirection::Left), 350),
            ),
        ),
        // ----- Elegant -----
        template(
            "wedding_script",
            Category::Elegant,
            letters("Great Vibes", CREAM),
            0.19,
            0.0,
            moves(
                (Edge::Wipe, 1500),
                Some((Loop::Float, 4000)),
                (Edge::Fade, 800),
            ),
        ),
        template(
            "fashion_cover",
            Category::Elegant,
            letters("Playfair Display", WHITE).in_italics(),
            0.15,
            0.0,
            moves((Edge::BlurByLetter, 1200), None, (Edge::BlurIn, 500)),
        ),
        template(
            "museum",
            Category::Elegant,
            letters("Cinzel", Color::from_rgb(240, 219, 170))
                .in_uppercase()
                .with_letter_spacing(16.0),
            0.085,
            0.0,
            moves(
                (Edge::RandomLetters, 1300),
                Some((Loop::SlowZoom, 9000)),
                (Edge::Fade, 800),
            ),
        ),
        template(
            "magazine",
            Category::Elegant,
            TextStyle {
                line_spacing: 0.85,
                ..letters("DM Serif Display", WHITE).with_letter_spacing(-1.5)
            },
            0.17,
            0.0,
            moves((Edge::LineReveal, 950), None, (Edge::LineReveal, 500)),
        ),
        template(
            "premiere",
            Category::Elegant,
            letters("Abril Fatface", Color::from_rgb(255, 214, 196)),
            0.15,
            0.0,
            moves((Edge::Stretch, 1100), None, (Edge::Fade, 500)),
        ),
        // ----- Retro -----
        template(
            "video_tape",
            Category::Retro,
            letters("VT323", Color::from_rgb(236, 248, 255))
                .in_uppercase()
                .with_letter_spacing(4.0)
                .with_shadow(Color::from_rgb(255, 46, 99), (-5.0, 0.0), 0.0),
            0.16,
            -0.32,
            moves(
                (Edge::NeonFlicker, 600),
                Some((Loop::NeonFlicker, 3200)),
                (Edge::RandomLetters, 400),
            ),
        ),
        template(
            "diner_sign",
            Category::Retro,
            letters("Lobster", CREAM)
                .with_outline(Color::from_rgb(187, 38, 30), 7.0)
                .with_shadow(Color::from_rgb(74, 14, 10), (6.0, 8.0), 0.0),
            0.18,
            0.0,
            moves(
                (Edge::Swing, 1000),
                Some((Loop::Swing, 2600)),
                (Edge::ZoomOut, 300),
            ),
        ),
        template(
            "typewriter_page",
            Category::Retro,
            letters("Special Elite", Color::from_rgb(28, 26, 23)).with_background(
                Color::from_rgb(244, 236, 216),
                38.0,
                3.0,
            ),
            0.075,
            0.0,
            moves((Edge::CursorTyping, 1600), None, (Edge::Fade, 400)),
        ),
        template(
            "disco_lights",
            Category::Retro,
            letters("Monoton", Color::from_rgb(255, 236, 196)).with_glow(
                Color::from_rgb(255, 132, 24),
                26.0,
                0.9,
            ),
            0.15,
            0.0,
            moves(
                (Edge::GlowIn, 900),
                Some((Loop::GlowPulse, 1600)),
                (Edge::GlowIn, 500),
            ),
        ),
        template(
            "sunset_groove",
            Category::Retro,
            letters("Shrikhand", Color::from_rgb(255, 178, 30)).with_shadow(
                Color::from_rgb(196, 56, 28),
                (6.0, 7.0),
                0.0,
            ),
            0.16,
            0.0,
            moves(
                (Edge::RotateIn, 900),
                Some((Loop::Wave, 2000)),
                (Edge::RotateIn, 500),
            ),
        ),
        // ----- Fun -----
        template(
            "comic_bang",
            Category::Fun,
            letters("Bangers", Color::from_rgb(255, 225, 77))
                .with_letter_spacing(3.0)
                .with_outline(INK, 8.0)
                .with_shadow(Color::from_rgb(229, 55, 43), (8.0, 9.0), 0.0),
            0.21,
            0.0,
            moves(
                (Edge::SpinIn, 600),
                Some((Loop::Shake, 700)),
                (Edge::Pop, 300),
            ),
        ),
        template(
            "jelly_bean",
            Category::Fun,
            letters("Titan One", Color::from_rgb(255, 75, 110)).with_outline(WHITE, 10.0),
            0.16,
            0.0,
            moves(
                (Edge::BounceByLetter, 1000),
                Some((Loop::Jelly, 1400)),
                (Edge::Pop, 300),
            ),
        ),
        template(
            "rainbow_wave",
            Category::Fun,
            letters("Lilita One", WHITE).with_outline(INK, 7.0),
            0.16,
            0.0,
            moves(
                (Edge::WaveIn, 900),
                Some((Loop::Rainbow, 3000)),
                (Edge::Pop, 300),
            ),
        ),
        template(
            "balloon",
            Category::Fun,
            letters("Bowlby One", WHITE).with_outline(Color::from_rgb(28, 108, 255), 9.0),
            0.13,
            0.0,
            moves(
                (Edge::RiseByLetter, 1000),
                Some((Loop::Bounce, 1600)),
                (Edge::DropByLetter, 600),
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, TrackPosition};
    use kadr_core::history::EditSession;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::Timestamp;
    use kadr_core::timeline::TrackKind;
    use kadr_core::validation::find_title_style_problem;

    const PHONE: PictureSize = PictureSize {
        width_in_pixels: 1080,
        height_in_pixels: 1920,
    };

    fn session_with_a_title(words: &str) -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::text(
                track_id,
                words,
                TimeSpan::from_whole_seconds(4),
                Timestamp::from_whole_seconds(1),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, clip_id)
    }

    fn apply(session: &mut EditSession, clip_id: ClipId, id: &str) {
        let template = text_template_named(id).unwrap();
        session
            .transaction("applyTextTemplate", |transaction| {
                apply_text_template(transaction, clip_id, template)
            })
            .unwrap();
    }

    fn title(session: &EditSession, clip_id: ClipId) -> (Clip, TextContent) {
        let (clip, text) = title_named(session.project(), clip_id).unwrap();
        (clip.clone(), text.clone())
    }

    #[test]
    fn every_template_makes_a_valid_title_in_its_own_font() {
        let canvases = [
            PHONE,
            PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            },
        ];
        for template in text_templates() {
            let family = &template.look.font_family;
            assert!(
                kadr_render::bundled_fonts().any(|font| font.family == family),
                "{} is not part of Kadr",
                family
            );
            for canvas_size in canvases {
                for words in ["Go", "Une journée à Lisbonne"] {
                    let style = template.style_for(words, canvas_size);
                    assert_eq!(find_title_style_problem(&style), None, "{}", template.id);
                    let width = width_of_title_lines(words, &style);
                    let widest = WIDEST_LINE * canvas_size.width_in_pixels as f32;
                    // A shaping difference between two sizes may add a pixel.
                    assert!(width <= widest + 4.0, "{}: {width}", template.id);
                }
            }
            assert!(!template.animations.is_empty());
        }
    }

    #[test]
    fn templates_have_unique_names_and_fill_every_category() {
        let ids: std::collections::HashSet<_> = text_templates()
            .iter()
            .map(|template| template.id)
            .collect();
        assert_eq!(ids.len(), text_templates().len());
        assert!(ids.len() >= 30);
        for category in TextTemplateCategory::ALL {
            let count = text_templates()
                .iter()
                .filter(|template| template.category == category)
                .count();
            assert!(count >= 4, "{} has {count}", category.id());
        }
        assert!(text_template_named(" Big_Headline ").is_some());
        assert!(text_template_named("nothing").is_none());
    }

    #[test]
    fn a_template_keeps_the_words_and_the_timing_in_one_step() {
        let (mut session, clip_id) = session_with_a_title("Lisbonne");
        let before = title(&session, clip_id);
        apply(&mut session, clip_id, "name_strip");
        let (clip, text) = title(&session, clip_id);
        assert_eq!(text.text, "Lisbonne");
        assert_eq!(text.duration, before.1.duration);
        assert_eq!(clip.timeline_start, before.0.timeline_start);
        assert_eq!(text.style.font_size_in_pixels, 59.0);
        assert_eq!(
            text.animations(),
            text_template_named("name_strip").unwrap().animations
        );
        assert_eq!(clip.transform.position_y_in_pixels.constant_value, 614.0);
        session.undo().unwrap();
        assert_eq!(title(&session, clip_id), before);
    }

    #[test]
    fn a_title_follows_the_templates_places_until_it_is_moved() {
        let (mut session, clip_id) = session_with_a_title("Lisbonne");
        let place = |session: &EditSession| {
            let transform = title(session, clip_id).0.transform;
            (
                transform.position_x_in_pixels.constant_value,
                transform.position_y_in_pixels.constant_value,
            )
        };
        apply(&mut session, clip_id, "name_strip");
        assert_eq!(place(&session), (0.0, 614.0));
        apply(&mut session, clip_id, "big_headline");
        assert_eq!(place(&session), (0.0, 0.0));
        session
            .execute(SetClipPropertyValue::new(
                clip_id,
                AnimatableProperty::PositionY,
                -333.0,
            ))
            .unwrap();
        apply(&mut session, clip_id, "name_strip");
        assert_eq!(place(&session), (0.0, -333.0), "the user put it there");
    }

    #[test]
    fn long_words_get_smaller_letters() {
        let template = text_template_named("big_headline").unwrap();
        let short = template.style_for("Go", PHONE);
        let long = template.style_for("Anticonstitutionnellement", PHONE);
        assert_eq!(short.font_size_in_pixels, 227.0);
        assert!(long.font_size_in_pixels < 120.0);
        assert!(long.letter_spacing_in_pixels < short.letter_spacing_in_pixels);
    }
}

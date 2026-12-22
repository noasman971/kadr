//! How the letters of an animated text move (decision record 0155).
//!
//! `kadr-core` says which animation plays and where it is
//! ([`TextAnimationMoment`]). [`text_animation_frame`] splits it in two:
//!
//! - a [`LayerMotion`], what the text's **whole picture** does (fade, slide,
//!   zoom, turn, float…): the renderers move the picture, nothing is drawn
//!   again;
//! - a [`TextPose`], what has to be drawn **into** the picture: letters, words
//!   or lines moving on their own, blurs, light, colours. A pose is a small
//!   value: two equal poses give the same picture, so a still text is drawn
//!   once.
//!
//! A pose gives each unit (the whole text, a line, a word or a letter, see
//! [`TextUnit`]) its [`TextUnitMotion`]. Everything is a pure function of the
//! pose and the unit's place, in font sizes and degrees: no pixels here.
//!
//! Exits play their entry backwards, so one function serves both: it takes how
//! much of the text is **shown**, which rises from 0 to 1 during an entry and
//! falls from 1 to 0 during an exit. Slides are the exception, and keep moving
//! the same way.

use std::f32::consts::{PI, TAU};

use kadr_core::text_animation::{TextAnimationMoment, TextAnimationStyle, TextLoopStyle};
use kadr_core::transition::EdgePhase;

use crate::transitions::{LayerMotion, ease_in_out, ease_out_back};

/// How far a sliding text travels, in multiples of its font size.
const SLIDE_DISTANCE: f32 = 1.5;
/// How far above its middle a swinging text is hung, in font sizes.
const SWING_ROPE_LENGTH: f32 = 1.3;
/// How far above the baseline the middle of the capitals is, in font sizes:
/// letters are scaled and turned around it.
pub(crate) const LETTER_MIDDLE_ABOVE_BASELINE: f32 = 0.36;
/// The opacity of a neon letter that is out: its glass still shows.
const UNLIT_NEON_OPACITY: f32 = 0.16;

/// The piece of a text an animation moves as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextUnit {
    /// The whole text.
    Whole,
    /// Each line.
    Line,
    /// Each word (spaces and line breaks separate words).
    Word,
    /// Each letter.
    Letter,
}

/// Which unit of a text: the `index`-th of `count`, in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextUnitPlace {
    /// From 0.
    pub index: usize,
    /// How many units the text has.
    pub count: usize,
}

/// How one unit of a text is moved from where the layout puts it, around its
/// own middle. [`TextUnitMotion::NONE`] leaves it in place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextUnitMotion {
    /// To the right, in font sizes.
    pub offset_x_in_font_sizes: f32,
    /// Down, in font sizes.
    pub offset_y_in_font_sizes: f32,
    /// Multiplies its width.
    pub scale_x: f32,
    /// Multiplies its height.
    pub scale_y: f32,
    /// Clockwise.
    pub rotation_in_degrees: f32,
    /// From 0 (invisible) to 1.
    pub opacity: f32,
    /// How far its edges are blurred, in font sizes.
    pub blur_in_font_sizes: f32,
    /// How much of it is still hidden under the lower edge of its line, from 0
    /// (all of it shows) to 1: it rises out of that edge.
    pub hidden_below_line: f32,
    /// A colour of the rainbow over its own.
    pub tint: Option<RainbowTint>,
}

/// A vivid colour laid over a letter's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RainbowTint {
    /// Where on the colour wheel, in degrees from the letter's own hue (from
    /// red when it is white, black or grey).
    pub hue_shift_in_degrees: f32,
    /// From 0 (its own colour) to 1.
    pub strength: f32,
}

impl TextUnitMotion {
    /// In place, whole and opaque.
    pub const NONE: Self = Self {
        offset_x_in_font_sizes: 0.0,
        offset_y_in_font_sizes: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotation_in_degrees: 0.0,
        opacity: 1.0,
        blur_in_font_sizes: 0.0,
        hidden_below_line: 0.0,
        tint: None,
    };

    /// Whether nothing of the unit shows.
    pub fn is_invisible(&self) -> bool {
        self.opacity <= 0.0
            || self.scale_x == 0.0
            || self.scale_y == 0.0
            || self.hidden_below_line >= 1.0
    }

    /// Squashed or stretched with its feet kept on the baseline.
    fn standing_with_scale(scale_x: f32, scale_y: f32) -> Self {
        Self {
            scale_x,
            scale_y,
            offset_y_in_font_sizes: LETTER_MIDDLE_ABOVE_BASELINE * (1.0 - scale_y),
            ..Self::NONE
        }
    }
}

/// What a pose changes for the text as a whole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLook {
    /// Space added between letters, in font sizes (negative: closer).
    pub extra_letter_spacing_in_font_sizes: f32,
    /// Multiplies the strength of the text's own glow.
    pub glow_multiplier: f32,
    /// How strong a glow, in its letters' colour, is lent to a text without one.
    pub lent_glow: f32,
    /// The opacity of the background box, which stays whole while letters move.
    pub box_opacity: f32,
    /// How much of the picture is uncovered, from its left edge.
    pub uncovered_fraction: f32,
    /// How many letters stand before the typing cursor, when there is one.
    pub cursor_after_letters: Option<usize>,
}

impl TextLook {
    /// The text as it is.
    pub const NONE: Self = Self {
        extra_letter_spacing_in_font_sizes: 0.0,
        glow_multiplier: 1.0,
        lent_glow: 0.0,
        box_opacity: 1.0,
        uncovered_fraction: 1.0,
        cursor_after_letters: None,
    };
}

/// What an animation draws into a text's picture at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TextPose {
    /// The text as it is.
    #[default]
    Still,
    /// The text appearing or disappearing.
    Edge {
        /// How.
        style: TextAnimationStyle,
        /// How much of it is shown: 0 (nothing) to 1 (all of it).
        shown_fraction: f32,
    },
    /// The text playing a loop.
    Loop {
        /// Which one.
        style: TextLoopStyle,
        /// How many times it has played, the current time included.
        turns: f64,
        /// From 0 (at rest) to 1.
        strength: f32,
    },
}

/// How a text looks at one moment of its animations: how its picture moves,
/// and what is drawn into it.
///
/// `moment` comes from
/// [`TextContent::animation_at`](kadr_core::clip::TextContent::animation_at).
pub fn text_animation_frame(
    moment: TextAnimationMoment,
    font_size_in_pixels: f32,
) -> (LayerMotion, TextPose) {
    match moment {
        TextAnimationMoment::Still => (LayerMotion::NONE, TextPose::Still),
        TextAnimationMoment::Edge { style, phase } => {
            edge_animation_frame(style, phase, font_size_in_pixels)
        }
        TextAnimationMoment::Loop {
            style,
            turns,
            strength,
        } => loop_animation_frame(style, turns, strength, font_size_in_pixels),
    }
}

// ----- Entries and exits -----

fn edge_animation_frame(
    style: TextAnimationStyle,
    phase: EdgePhase,
    font_size: f32,
) -> (LayerMotion, TextPose) {
    let (is_entering, progress) = match phase {
        EdgePhase::Entering { progress } => (true, progress.clamp(0.0, 1.0)),
        EdgePhase::Leaving { progress } => (false, progress.clamp(0.0, 1.0)),
        EdgePhase::Settled => return (LayerMotion::NONE, TextPose::Still),
    };
    let shown = if is_entering {
        progress
    } else {
        1.0 - progress
    };
    if let TextAnimationStyle::Slide { direction } = style {
        let (step_x, step_y) = direction.unit_step();
        let eased = ease_in_out(progress);
        let distance = SLIDE_DISTANCE * font_size * if is_entering { eased - 1.0 } else { eased };
        let sliding = LayerMotion {
            offset_x_in_pixels: step_x * distance,
            offset_y_in_pixels: step_y * distance,
            opacity_multiplier: shown,
            ..LayerMotion::NONE
        };
        return (sliding, TextPose::Still);
    }
    let motion = whole_text_edge_motion(style, shown, font_size);
    let pose = if draws_into_the_picture(style) {
        TextPose::Edge {
            style,
            shown_fraction: shown,
        }
    } else {
        TextPose::Still
    };
    (motion, pose)
}

/// Whether an entry or exit moves letters, words or lines, or changes how the
/// text is drawn: otherwise its picture only moves.
fn draws_into_the_picture(style: TextAnimationStyle) -> bool {
    !matches!(
        style,
        TextAnimationStyle::Fade
            | TextAnimationStyle::Slide { .. }
            | TextAnimationStyle::Pop
            | TextAnimationStyle::ZoomIn
            | TextAnimationStyle::ZoomOut
            | TextAnimationStyle::SpinIn
            | TextAnimationStyle::Swing
            | TextAnimationStyle::Stamp
    )
}

/// What an entry does to the text's whole picture, `shown` of the way in.
fn whole_text_edge_motion(style: TextAnimationStyle, shown: f32, font_size: f32) -> LayerMotion {
    let fading_in = |speed: f32| (shown * speed).min(1.0);
    let settled = ease_out_cubic(shown);
    match style {
        TextAnimationStyle::Fade => LayerMotion {
            opacity_multiplier: shown,
            ..LayerMotion::NONE
        },
        TextAnimationStyle::Pop => LayerMotion {
            opacity_multiplier: fading_in(4.0),
            scale_multiplier: ease_out_back(shown),
            ..LayerMotion::NONE
        },
        TextAnimationStyle::ZoomIn => LayerMotion {
            opacity_multiplier: fading_in(2.0),
            scale_multiplier: mixed(0.4, 1.0, settled),
            ..LayerMotion::NONE
        },
        TextAnimationStyle::ZoomOut => LayerMotion {
            opacity_multiplier: fading_in(2.0),
            scale_multiplier: mixed(1.9, 1.0, settled),
            ..LayerMotion::NONE
        },
        TextAnimationStyle::BlurIn => LayerMotion {
            opacity_multiplier: fading_in(1.6),
            scale_multiplier: mixed(1.08, 1.0, settled),
            ..LayerMotion::NONE
        },
        TextAnimationStyle::GlowIn => LayerMotion {
            opacity_multiplier: fading_in(2.0),
            ..LayerMotion::NONE
        },
        TextAnimationStyle::SpinIn => LayerMotion {
            opacity_multiplier: fading_in(4.0),
            scale_multiplier: mixed(0.2, 1.0, ease_out_back(shown)),
            rotation_in_degrees: -360.0 * (1.0 - settled),
            ..LayerMotion::NONE
        },
        TextAnimationStyle::Swing => LayerMotion {
            opacity_multiplier: fading_in(6.0),
            ..hung_and_turned(
                38.0 * (3.0 * PI * shown).cos() * (1.0 - shown).powi(2),
                font_size,
            )
        },
        TextAnimationStyle::Stamp => stamp_motion(shown, font_size),
        _ => LayerMotion::NONE,
    }
}

/// The text falls faster and faster until it hits the picture, then shakes.
fn stamp_motion(shown: f32, font_size: f32) -> LayerMotion {
    /// When it hits, as a fraction of the animation.
    const IMPACT: f32 = 0.42;
    if shown < IMPACT {
        let fallen = shown / IMPACT;
        return LayerMotion {
            opacity_multiplier: (fallen * 1.5).min(1.0),
            scale_multiplier: mixed(2.7, 1.0, fallen.powi(3)),
            ..LayerMotion::NONE
        };
    }
    let since_impact = (shown - IMPACT) / (1.0 - IMPACT);
    let force = (1.0 - since_impact).powi(3);
    LayerMotion {
        offset_x_in_pixels: 0.07 * font_size * force * (since_impact * 7.0 * PI).sin(),
        offset_y_in_pixels: 0.07 * font_size * force * (since_impact * 9.0 * PI).cos(),
        scale_multiplier: 1.0 - 0.05 * (PI * (since_impact * 2.5).min(1.0)).sin(),
        rotation_in_degrees: 1.6 * force * (since_impact * 6.0 * PI).sin(),
        ..LayerMotion::NONE
    }
}

/// Turned by `degrees` around a point above the text, like a hanging sign.
fn hung_and_turned(degrees: f32, font_size: f32) -> LayerMotion {
    let rope = SWING_ROPE_LENGTH * font_size;
    let (sine, cosine) = degrees.to_radians().sin_cos();
    LayerMotion {
        offset_x_in_pixels: -rope * sine,
        offset_y_in_pixels: rope * (cosine - 1.0),
        rotation_in_degrees: degrees,
        ..LayerMotion::NONE
    }
}

/// How one unit of a text looks when `shown` of its entry has played.
fn edge_unit_motion(style: TextAnimationStyle, shown: f32, place: TextUnitPlace) -> TextUnitMotion {
    let still = TextUnitMotion::NONE;
    // Letters overlap their neighbours' moves by this much of the animation.
    let own = |share: f32| own_progress(shown, place, share);
    match style {
        TextAnimationStyle::TypeOn | TextAnimationStyle::WordByWord => TextUnitMotion {
            opacity: (shown * place.count as f32 - place.index as f32).clamp(0.0, 1.0),
            ..still
        },
        TextAnimationStyle::CursorTyping => TextUnitMotion {
            opacity: if place.index < letters_typed(shown, place.count) {
                1.0
            } else {
                0.0
            },
            ..still
        },
        TextAnimationStyle::RiseByLetter => {
            let progress = own(0.5);
            TextUnitMotion {
                offset_y_in_font_sizes: 0.85 * (1.0 - ease_out_cubic(progress)),
                opacity: (progress * 1.8).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::DropByLetter => {
            let progress = own(0.55);
            TextUnitMotion {
                offset_y_in_font_sizes: -1.5 * (1.0 - ease_out_bounce(progress)),
                opacity: (progress * 5.0).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::WaveIn => {
            let progress = own(0.6);
            TextUnitMotion {
                offset_y_in_font_sizes: 0.6
                    * (1.0 - progress).powi(2)
                    * (progress * 2.4 * PI).cos(),
                opacity: (progress * 3.0).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::BounceByLetter => {
            let progress = own(0.6);
            let size = ease_out_elastic(progress);
            TextUnitMotion {
                opacity: (progress * 8.0).min(1.0),
                ..TextUnitMotion::standing_with_scale(size, size)
            }
        }
        TextAnimationStyle::BlurByLetter => {
            let progress = own(0.55);
            TextUnitMotion {
                blur_in_font_sizes: 0.16 * (1.0 - ease_out_cubic(progress)),
                offset_y_in_font_sizes: 0.14 * (1.0 - ease_out_cubic(progress)),
                opacity: ease_in_out(progress),
                ..still
            }
        }
        TextAnimationStyle::RotateIn => {
            let progress = own(0.55);
            let turned = ease_out_back(progress);
            TextUnitMotion {
                rotation_in_degrees: -95.0 * (1.0 - turned),
                offset_y_in_font_sizes: 0.5 * (1.0 - ease_out_cubic(progress)),
                opacity: (progress * 3.0).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::Flip => {
            let progress = own(0.5);
            TextUnitMotion {
                scale_x: (PI * 0.5 * ease_out_cubic(progress)).sin(),
                offset_y_in_font_sizes: -0.12 * (PI * progress).sin(),
                opacity: (progress * 5.0).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::RandomLetters => {
            const FADE_SHARE: f32 = 0.35;
            let start = scattered(place.index) * (1.0 - FADE_SHARE);
            TextUnitMotion {
                opacity: ease_in_out(((shown - start) / FADE_SHARE).clamp(0.0, 1.0)),
                ..still
            }
        }
        TextAnimationStyle::NeonFlicker => TextUnitMotion {
            opacity: neon_lighting_up(shown, place.index),
            ..still
        },
        TextAnimationStyle::WordPop => {
            let progress = own(0.5);
            let size = mixed(0.35, 1.0, ease_out_back(progress));
            TextUnitMotion {
                scale_x: size,
                scale_y: size,
                opacity: (progress * 5.0).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::ElasticSlide => {
            let progress = own(0.65);
            TextUnitMotion {
                offset_x_in_font_sizes: -2.4 * (1.0 - ease_out_elastic(progress)),
                opacity: (progress * 7.0).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::LineReveal => TextUnitMotion {
            hidden_below_line: 1.0 - ease_out_quint(own(0.75)),
            ..still
        },
        TextAnimationStyle::Stretch => {
            let closed_in = ease_out_quint(shown);
            TextUnitMotion {
                scale_x: mixed(1.7, 1.0, closed_in),
                opacity: (shown * 2.5).min(1.0),
                ..still
            }
        }
        TextAnimationStyle::TrackingExpand => TextUnitMotion {
            opacity: ease_in_out((shown * 1.4).min(1.0)),
            ..still
        },
        TextAnimationStyle::BlurIn => TextUnitMotion {
            blur_in_font_sizes: 0.4 * (1.0 - ease_out_cubic(shown)),
            ..still
        },
        TextAnimationStyle::GlowIn => TextUnitMotion {
            blur_in_font_sizes: 0.1 * (1.0 - shown).powi(2),
            ..still
        },
        TextAnimationStyle::Wipe
        | TextAnimationStyle::Fade
        | TextAnimationStyle::Slide { .. }
        | TextAnimationStyle::Pop
        | TextAnimationStyle::ZoomIn
        | TextAnimationStyle::ZoomOut
        | TextAnimationStyle::SpinIn
        | TextAnimationStyle::Swing
        | TextAnimationStyle::Stamp => still,
    }
}

/// What an entry changes for the text as a whole; `letter_count` letters.
fn edge_look(style: TextAnimationStyle, shown: f32, letter_count: usize) -> TextLook {
    // The box comes first, whole, and leaves last.
    let box_opacity = ease_in_out((shown * 4.0).min(1.0));
    let look = TextLook {
        box_opacity,
        ..TextLook::NONE
    };
    match style {
        TextAnimationStyle::Stretch => TextLook {
            extra_letter_spacing_in_font_sizes: 0.9 * (1.0 - ease_out_quint(shown)),
            ..look
        },
        TextAnimationStyle::TrackingExpand => TextLook {
            extra_letter_spacing_in_font_sizes: -0.4 * (1.0 - ease_out_quint(shown)),
            ..look
        },
        TextAnimationStyle::GlowIn => TextLook {
            glow_multiplier: 1.0 + 2.4 * (1.0 - shown).powi(2),
            lent_glow: 2.4 * (1.0 - shown).powi(2),
            box_opacity: 1.0,
            ..look
        },
        TextAnimationStyle::BlurIn => TextLook::NONE,
        TextAnimationStyle::Wipe => TextLook {
            uncovered_fraction: ease_in_out(shown),
            ..TextLook::NONE
        },
        TextAnimationStyle::CursorTyping => TextLook {
            cursor_after_letters: cursor_shows(shown).then(|| letters_typed(shown, letter_count)),
            ..look
        },
        _ => look,
    }
}

/// The cursor blinks alone first, then types, then blinks once more.
const CURSOR_TYPES_FROM: f32 = 0.1;
/// When the last letter is typed.
const CURSOR_TYPES_UNTIL: f32 = 0.82;

fn letters_typed(shown: f32, letter_count: usize) -> usize {
    let typed = (shown - CURSOR_TYPES_FROM) / (CURSOR_TYPES_UNTIL - CURSOR_TYPES_FROM);
    ((typed.clamp(0.0, 1.0) * letter_count as f32).ceil() as usize).min(letter_count)
}

fn cursor_shows(shown: f32) -> bool {
    let is_blinked_off = (0.87..0.94).contains(&shown);
    shown < 1.0 && !is_blinked_off
}

/// The brightness of a neon letter `shown` of the way through lighting up:
/// each starts at its own moment, goes out twice, then stays.
fn neon_lighting_up(shown: f32, index: usize) -> f32 {
    if shown >= 0.97 {
        return 1.0;
    }
    let start = 0.08 + 0.5 * noise(index, 3);
    let glass = UNLIT_NEON_OPACITY * (shown * 12.0).min(1.0);
    let since_start = shown - start;
    let is_lit = matches!(since_start, time if (0.0..0.05).contains(&time)
        || (0.1..0.14).contains(&time)
        || time >= 0.22);
    if is_lit { 1.0 } else { glass }
}

// ----- Loops -----

fn loop_animation_frame(
    style: TextLoopStyle,
    turns: f64,
    strength: f32,
    font_size: f32,
) -> (LayerMotion, TextPose) {
    let strength = strength.clamp(0.0, 1.0);
    let angle = fraction_of_turn(turns) * TAU;
    let swell = (1.0 - angle.cos()) / 2.0;
    let motion = match style {
        TextLoopStyle::Pulse => LayerMotion {
            scale_multiplier: 1.0 + 0.09 * strength * swell,
            ..LayerMotion::NONE
        },
        TextLoopStyle::SlowZoom => LayerMotion {
            scale_multiplier: 1.0 + 0.16 * strength * swell,
            ..LayerMotion::NONE
        },
        TextLoopStyle::Float => LayerMotion {
            offset_y_in_pixels: -0.13 * font_size * strength * angle.sin(),
            ..LayerMotion::NONE
        },
        TextLoopStyle::Swing => hung_and_turned(5.0 * strength * angle.sin(), font_size),
        TextLoopStyle::Shake => {
            let trembling = |salt: u32| smooth_noise(turns * 7.0, salt) * strength;
            LayerMotion {
                offset_x_in_pixels: 0.05 * font_size * trembling(1),
                offset_y_in_pixels: 0.05 * font_size * trembling(2),
                rotation_in_degrees: 1.4 * trembling(3),
                ..LayerMotion::NONE
            }
        }
        TextLoopStyle::Blink => {
            let time = fraction_of_turn(turns);
            let lit = if time < 0.55 {
                1.0
            } else if time < 0.62 {
                1.0 - (time - 0.55) / 0.07
            } else if time < 0.93 {
                0.0
            } else {
                (time - 0.93) / 0.07
            };
            LayerMotion {
                opacity_multiplier: 1.0 - strength * (1.0 - lit),
                ..LayerMotion::NONE
            }
        }
        TextLoopStyle::Wave
        | TextLoopStyle::Bounce
        | TextLoopStyle::NeonFlicker
        | TextLoopStyle::GlowPulse
        | TextLoopStyle::Rainbow
        | TextLoopStyle::Jelly => {
            let pose = TextPose::Loop {
                style,
                turns,
                strength,
            };
            return (LayerMotion::NONE, pose);
        }
    };
    (motion, TextPose::Still)
}

/// How one unit of a text looks in a loop.
fn loop_unit_motion(
    style: TextLoopStyle,
    turns: f64,
    strength: f32,
    place: TextUnitPlace,
) -> TextUnitMotion {
    let index = place.index;
    // Each letter is a little behind the one before.
    let angle_behind =
        |step_in_turns: f64| fraction_of_turn(turns - index as f64 * step_in_turns) * TAU;
    match style {
        TextLoopStyle::Wave => TextUnitMotion {
            offset_y_in_font_sizes: -0.16 * strength * angle_behind(0.09).sin(),
            ..TextUnitMotion::NONE
        },
        TextLoopStyle::Jelly => {
            let squeeze = strength * angle_behind(0.11).sin();
            TextUnitMotion::standing_with_scale(1.0 - 0.1 * squeeze, 1.0 + 0.15 * squeeze)
        }
        TextLoopStyle::Bounce => {
            /// How long a hop lasts, and how long the landing, in turns.
            const HOP: f32 = 0.3;
            const LANDING: f32 = 0.14;
            let time = fraction_of_turn(turns - index as f64 * 0.055);
            if time < HOP {
                let fraction = time / HOP;
                TextUnitMotion {
                    offset_y_in_font_sizes: -0.4 * strength * 4.0 * fraction * (1.0 - fraction),
                    ..TextUnitMotion::NONE
                }
            } else if time < HOP + LANDING {
                let squash = strength * (PI * (time - HOP) / LANDING).sin();
                TextUnitMotion::standing_with_scale(1.0 + 0.1 * squash, 1.0 - 0.16 * squash)
            } else {
                TextUnitMotion::NONE
            }
        }
        TextLoopStyle::NeonFlicker => {
            let turn = turns.floor().max(0.0) as usize;
            let time = fraction_of_turn(turns);
            // About a third of the letters fail, each at its own moment.
            let fails = noise(index, turn as u32) < 0.32;
            let failing_from = 0.1 + 0.6 * noise(index + 101, turn as u32);
            let since = time - failing_from;
            let is_out = fails && ((0.0..0.03).contains(&since) || (0.06..0.12).contains(&since));
            let opacity = if is_out { UNLIT_NEON_OPACITY } else { 1.0 };
            TextUnitMotion {
                opacity: mixed(1.0, opacity, strength),
                ..TextUnitMotion::NONE
            }
        }
        TextLoopStyle::Rainbow => TextUnitMotion {
            tint: Some(RainbowTint {
                hue_shift_in_degrees: fraction_of_turn(turns - index as f64 * 0.05) * 360.0,
                strength,
            }),
            ..TextUnitMotion::NONE
        },
        TextLoopStyle::GlowPulse
        | TextLoopStyle::Pulse
        | TextLoopStyle::Float
        | TextLoopStyle::Swing
        | TextLoopStyle::Shake
        | TextLoopStyle::Blink
        | TextLoopStyle::SlowZoom => TextUnitMotion::NONE,
    }
}

impl TextPose {
    /// The pieces this pose moves one by one.
    pub fn unit(self) -> TextUnit {
        match self {
            TextPose::Still => TextUnit::Whole,
            TextPose::Edge { style, .. } => match style {
                TextAnimationStyle::LineReveal => TextUnit::Line,
                TextAnimationStyle::WordByWord
                | TextAnimationStyle::WordPop
                | TextAnimationStyle::ElasticSlide => TextUnit::Word,
                TextAnimationStyle::TypeOn
                | TextAnimationStyle::CursorTyping
                | TextAnimationStyle::RiseByLetter
                | TextAnimationStyle::DropByLetter
                | TextAnimationStyle::WaveIn
                | TextAnimationStyle::BounceByLetter
                | TextAnimationStyle::BlurByLetter
                | TextAnimationStyle::RotateIn
                | TextAnimationStyle::Flip
                | TextAnimationStyle::RandomLetters
                | TextAnimationStyle::NeonFlicker
                | TextAnimationStyle::Stretch
                | TextAnimationStyle::TrackingExpand => TextUnit::Letter,
                TextAnimationStyle::Fade
                | TextAnimationStyle::Slide { .. }
                | TextAnimationStyle::Pop
                | TextAnimationStyle::ZoomIn
                | TextAnimationStyle::ZoomOut
                | TextAnimationStyle::BlurIn
                | TextAnimationStyle::SpinIn
                | TextAnimationStyle::Swing
                | TextAnimationStyle::Stamp
                | TextAnimationStyle::Wipe
                | TextAnimationStyle::GlowIn => TextUnit::Whole,
            },
            TextPose::Loop { style, .. } => match style {
                TextLoopStyle::Wave
                | TextLoopStyle::Bounce
                | TextLoopStyle::NeonFlicker
                | TextLoopStyle::Rainbow
                | TextLoopStyle::Jelly => TextUnit::Letter,
                _ => TextUnit::Whole,
            },
        }
    }

    /// How the unit at `place` looks in this pose.
    pub fn unit_motion(self, place: TextUnitPlace) -> TextUnitMotion {
        match self {
            TextPose::Still => TextUnitMotion::NONE,
            TextPose::Edge {
                style,
                shown_fraction,
            } => edge_unit_motion(style, shown_fraction.clamp(0.0, 1.0), place),
            TextPose::Loop {
                style,
                turns,
                strength,
            } => loop_unit_motion(style, turns, strength, place),
        }
    }

    /// What this pose changes for a text of `letter_count` letters as a whole.
    pub fn look(self, letter_count: usize) -> TextLook {
        match self {
            TextPose::Edge {
                style,
                shown_fraction,
            } => edge_look(style, shown_fraction.clamp(0.0, 1.0), letter_count),
            TextPose::Loop {
                style: TextLoopStyle::GlowPulse,
                turns,
                strength,
            } => {
                let angle = fraction_of_turn(turns) * TAU;
                TextLook {
                    glow_multiplier: 1.0 + 0.85 * strength * angle.sin(),
                    lent_glow: strength * (0.5 - 0.5 * angle.cos()),
                    ..TextLook::NONE
                }
            }
            TextPose::Still | TextPose::Loop { .. } => TextLook::NONE,
        }
    }
}

// ----- Curves -----

/// Where the unit at `place` is in its own move, when `shown` of the whole
/// animation has played: units start one after another and each takes `share`
/// of the animation (more when there are few).
fn own_progress(shown: f32, place: TextUnitPlace, share: f32) -> f32 {
    if place.count <= 1 {
        return shown;
    }
    let share = share.max(1.7 / (place.count as f32 + 1.0)).min(1.0);
    let start = (1.0 - share) * place.index as f32 / (place.count - 1) as f32;
    ((shown - start) / share).clamp(0.0, 1.0)
}

/// Where `turns` is in the current turn, from 0 to 1.
fn fraction_of_turn(turns: f64) -> f32 {
    turns.rem_euclid(1.0) as f32
}

fn mixed(from: f32, to: f32, fraction: f32) -> f32 {
    from + (to - from) * fraction
}

/// Fast, then slower and slower.
fn ease_out_cubic(progress: f32) -> f32 {
    1.0 - (1.0 - progress).powi(3)
}

/// Very fast, then a long, gentle arrival.
fn ease_out_quint(progress: f32) -> f32 {
    1.0 - (1.0 - progress).powi(5)
}

/// Springs past the end and settles (Robert Penner's `easeOutElastic`, softer).
fn ease_out_elastic(progress: f32) -> f32 {
    if progress <= 0.0 {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    2.0_f32.powf(-9.0 * progress) * ((progress * 9.0 - 0.75) * (TAU / 3.4)).sin()
        / (0.75 * TAU / 3.4).sin().max(0.1)
        + 1.0
}

/// Falls, then bounces three times (Robert Penner's `easeOutBounce`).
fn ease_out_bounce(progress: f32) -> f32 {
    const STRENGTH: f32 = 7.5625;
    const SPAN: f32 = 2.75;
    if progress < 1.0 / SPAN {
        STRENGTH * progress * progress
    } else if progress < 2.0 / SPAN {
        let time = progress - 1.5 / SPAN;
        STRENGTH * time * time + 0.75
    } else if progress < 2.5 / SPAN {
        let time = progress - 2.25 / SPAN;
        STRENGTH * time * time + 0.9375
    } else {
        let time = progress - 2.625 / SPAN;
        STRENGTH * time * time + 0.984_375
    }
}

/// A number from 0 to 1 for `index`, always the same: neighbours get numbers
/// far apart, and any run of indices covers the range evenly (multiples of the
/// golden ratio).
fn scattered(index: usize) -> f32 {
    const GOLDEN_FRACTION: f64 = 0.618_033_988_749_895;
    (index as f64 * GOLDEN_FRACTION + 0.37).fract() as f32
}

/// A number from 0 to 1 that looks random, always the same for `index` and
/// `salt` (the mixing step of SplitMix64).
fn noise(index: usize, salt: u32) -> f32 {
    let mut value = (index as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(salt).wrapping_mul(0xD1B5_4A32_D192_ED03));
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((value ^ (value >> 31)) >> 40) as f32 / (1_u64 << 24) as f32
}

/// A number from −1 to 1 drifting smoothly with `time`, 0 at time 0.
fn smooth_noise(time: f64, salt: u32) -> f32 {
    let step = time.floor().max(0.0);
    let value_at = |step: f64| {
        if step <= 0.0 {
            0.0
        } else {
            noise(step as usize, salt) * 2.0 - 1.0
        }
    };
    mixed(
        value_at(step),
        value_at(step + 1.0),
        ease_in_out((time - step) as f32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::transition::SlideDirection;

    fn entering(style: TextAnimationStyle, progress: f32) -> TextAnimationMoment {
        TextAnimationMoment::Edge {
            style,
            phase: EdgePhase::Entering { progress },
        }
    }

    fn leaving(style: TextAnimationStyle, progress: f32) -> TextAnimationMoment {
        TextAnimationMoment::Edge {
            style,
            phase: EdgePhase::Leaving { progress },
        }
    }

    fn assert_close(found: f32, expected: f32) {
        assert!(
            (found - expected).abs() < 1e-3,
            "{found} instead of {expected}"
        );
    }

    fn places(count: usize) -> impl Iterator<Item = TextUnitPlace> {
        (0..count).map(move |index| TextUnitPlace { index, count })
    }

    /// How far a motion is from [`TextUnitMotion::NONE`].
    fn distance_from_rest(motion: &TextUnitMotion) -> f32 {
        [
            motion.offset_x_in_font_sizes.abs(),
            motion.offset_y_in_font_sizes.abs(),
            (motion.scale_x - 1.0).abs(),
            (motion.scale_y - 1.0).abs(),
            motion.rotation_in_degrees.abs() / 90.0,
            (motion.opacity - 1.0).abs(),
            motion.blur_in_font_sizes,
            motion.hidden_below_line,
            motion.tint.map_or(0.0, |tint| tint.strength),
        ]
        .into_iter()
        .fold(0.0, f32::max)
    }

    #[test]
    fn every_entry_starts_from_nothing_and_ends_at_rest() {
        for style in TextAnimationStyle::ALL {
            let name = style.id();
            let (start_motion, start_pose) = text_animation_frame(entering(style, 0.0), 100.0);
            let (end_motion, end_pose) = text_animation_frame(entering(style, 1.0), 100.0);
            assert_close(end_motion.opacity_multiplier, 1.0);
            assert_close(end_motion.scale_multiplier, 1.0);
            assert_close(end_motion.offset_x_in_pixels, 0.0);
            assert_close(end_motion.offset_y_in_pixels, 0.0);
            assert_close(end_motion.rotation_in_degrees, 0.0);
            let end_look = end_pose.look(9);
            assert_close(end_look.extra_letter_spacing_in_font_sizes, 0.0);
            assert_close(end_look.glow_multiplier, 1.0);
            assert_close(end_look.lent_glow, 0.0);
            assert_close(end_look.box_opacity, 1.0);
            assert_close(end_look.uncovered_fraction, 1.0);
            assert_eq!(end_look.cursor_after_letters, None, "{name}");
            for place in places(9) {
                let rest = distance_from_rest(&end_pose.unit_motion(place));
                assert!(rest < 1e-3, "{name}, unit {}: {rest}", place.index);
                let nothing_shows = start_motion.opacity_multiplier <= 0.0
                    || start_pose.look(9).uncovered_fraction <= 0.0
                    || start_pose.unit_motion(place).is_invisible();
                assert!(nothing_shows, "{name}, unit {} shows", place.index);
            }
        }
    }

    #[test]
    fn an_exit_plays_its_entry_backwards() {
        for style in TextAnimationStyle::ALL {
            if matches!(style, TextAnimationStyle::Slide { .. }) {
                continue;
            }
            let (coming, coming_pose) = text_animation_frame(entering(style, 0.3), 64.0);
            let (going, going_pose) = text_animation_frame(leaving(style, 0.7), 64.0);
            assert_close(coming.opacity_multiplier, going.opacity_multiplier);
            assert_close(coming.rotation_in_degrees, going.rotation_in_degrees);
            for place in places(5) {
                let (before, after) = (
                    coming_pose.unit_motion(place),
                    going_pose.unit_motion(place),
                );
                assert_close(before.offset_y_in_font_sizes, after.offset_y_in_font_sizes);
                assert_close(before.opacity, after.opacity);
            }
        }
    }

    #[test]
    fn a_sliding_text_travels_a_distance_following_its_size_and_goes_on() {
        let slide_up = TextAnimationStyle::Slide {
            direction: SlideDirection::Up,
        };
        let (arriving, _) = text_animation_frame(entering(slide_up, 0.0), 40.0);
        // Starts 1.5 font sizes below its place, invisible.
        assert_close(arriving.offset_y_in_pixels, 60.0);
        assert_close(arriving.opacity_multiplier, 0.0);
        let (departing, _) = text_animation_frame(leaving(slide_up, 1.0), 40.0);
        assert_close(departing.offset_y_in_pixels, -60.0);
    }

    #[test]
    fn a_pop_overshoots_before_it_settles() {
        let pop_at =
            |progress| text_animation_frame(entering(TextAnimationStyle::Pop, progress), 64.0).0;
        assert_close(pop_at(0.0).scale_multiplier, 0.0);
        assert!(pop_at(0.8).scale_multiplier > 1.0);
        assert_close(pop_at(1.0).scale_multiplier, 1.0);
    }

    #[test]
    fn letters_are_typed_one_after_another() {
        let pose = TextPose::Edge {
            style: TextAnimationStyle::TypeOn,
            shown_fraction: 0.55,
        };
        let opacities: Vec<f32> = places(4)
            .map(|place| pose.unit_motion(place).opacity)
            .collect();
        assert_eq!(opacities[..2], [1.0, 1.0]);
        assert_close(opacities[2], 0.2);
        assert_eq!(opacities[3], 0.0);

        // The cursor stands after the letters typed, blinks, then goes away.
        let typing = |shown_fraction| TextPose::Edge {
            style: TextAnimationStyle::CursorTyping,
            shown_fraction,
        };
        assert_eq!(typing(0.05).look(10).cursor_after_letters, Some(0));
        let halfway = typing(0.46).look(10).cursor_after_letters.unwrap();
        assert!((4..=6).contains(&halfway), "{halfway}");
        let typed = places(10)
            .filter(|place| typing(0.46).unit_motion(*place).opacity == 1.0)
            .count();
        assert_eq!(typed, halfway, "the cursor follows the last letter");
        assert_eq!(typing(0.9).look(10).cursor_after_letters, None);
        assert_eq!(typing(0.96).look(10).cursor_after_letters, Some(10));
    }

    #[test]
    fn whole_text_animations_draw_the_text_once() {
        for style in [
            TextAnimationStyle::Fade,
            TextAnimationStyle::ZoomIn,
            TextAnimationStyle::SpinIn,
            TextAnimationStyle::Stamp,
            TextAnimationStyle::Swing,
        ] {
            let (_, pose) = text_animation_frame(entering(style, 0.4), 64.0);
            assert_eq!(pose, TextPose::Still, "{}", style.id());
        }
        for style in [
            TextLoopStyle::Pulse,
            TextLoopStyle::Float,
            TextLoopStyle::Swing,
            TextLoopStyle::Shake,
            TextLoopStyle::Blink,
            TextLoopStyle::SlowZoom,
        ] {
            let moment = TextAnimationMoment::Loop {
                style,
                turns: 0.7,
                strength: 1.0,
            };
            let (motion, pose) = text_animation_frame(moment, 64.0);
            assert_eq!(pose, TextPose::Still, "{}", style.id());
            assert_ne!(motion, LayerMotion::NONE, "{}", style.id());
        }
    }

    #[test]
    fn loops_rest_without_strength_and_join_their_ends() {
        for style in TextLoopStyle::ALL {
            let frame_at = |turns: f64, strength: f32| {
                text_animation_frame(
                    TextAnimationMoment::Loop {
                        style,
                        turns,
                        strength,
                    },
                    100.0,
                )
            };
            let (resting, resting_pose) = frame_at(3.37, 0.0);
            assert_close(resting.opacity_multiplier, 1.0);
            assert_close(resting.scale_multiplier, 1.0);
            assert_close(resting.offset_x_in_pixels, 0.0);
            assert_close(resting.offset_y_in_pixels, 0.0);
            assert_close(resting_pose.look(7).glow_multiplier, 1.0);
            assert_close(resting_pose.look(7).lent_glow, 0.0);
            for place in places(7) {
                let rest = distance_from_rest(&resting_pose.unit_motion(place));
                assert!(rest < 1e-3, "{}: {rest}", style.id());
            }
            // The end of a turn is the start of the next: no jump.
            let (before, before_pose) = frame_at(1.9999, 1.0);
            let (after, after_pose) = frame_at(2.0001, 1.0);
            assert!((before.scale_multiplier - after.scale_multiplier).abs() < 0.01);
            assert!((before.offset_y_in_pixels - after.offset_y_in_pixels).abs() < 0.5);
            assert!((before.opacity_multiplier - after.opacity_multiplier).abs() < 0.02);
            for place in places(7) {
                let (one, other) = (
                    before_pose.unit_motion(place),
                    after_pose.unit_motion(place),
                );
                assert!((one.offset_y_in_font_sizes - other.offset_y_in_font_sizes).abs() < 0.01);
                assert!((one.scale_y - other.scale_y).abs() < 0.01);
            }
        }
    }

    #[test]
    fn a_letter_waits_for_its_turn() {
        for place in places(12) {
            assert_eq!(own_progress(0.0, place, 0.5), 0.0);
            assert_eq!(own_progress(1.0, place, 0.5), 1.0);
        }
        let halfway: Vec<f32> = places(12)
            .map(|place| own_progress(0.5, place, 0.5))
            .collect();
        assert!(halfway.windows(2).all(|pair| pair[0] >= pair[1]));
        assert!(halfway[0] > 0.9 && halfway[11] < 0.1, "{halfway:?}");
    }
}

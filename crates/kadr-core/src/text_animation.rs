//! Text animations: how the words of a text clip appear, live and disappear.
//!
//! A text clip has an optional **entry** animation, played over its first
//! moments, and an optional **exit** animation, played over its last moments,
//! with the same timing rules as the transitions of videos and images
//! ([`edge_phase_at`](crate::transition::edge_phase_at)). Between the two, an
//! optional **loop** animation repeats for as long as the text stays. Texts do
//! not take transitions: their animations act on the letters themselves (each
//! letter, word or line moves on its own) and move by distances that follow
//! the font size.
//!
//! This module says **which** animation plays and **where it is**
//! ([`TextAnimationMoment`]); `kadr-render` (`text_motion.rs`) turns that into
//! how each letter moves (decision record 0155).

use serde::{Deserialize, Serialize};

use crate::time::TimeSpan;
use crate::transition::{EdgePhase, SlideDirection};

/// How a text appears or disappears, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextAnimation {
    /// What the text does.
    pub style: TextAnimationStyle,
    /// How long it takes, from the clip's edge.
    pub duration: TimeSpan,
}

/// What a text does while it appears or disappears.
///
/// The exit of each style plays its entry backwards: a typed-on text is erased
/// from its last letter, a popped-in text shrinks away. Slides are the
/// exception: they keep moving the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TextAnimationStyle {
    // ----- The whole text -----
    /// The text fades in or out.
    Fade,
    /// The text glides into place over a short distance while fading in, and
    /// glides on the same way when it leaves.
    Slide {
        /// Which way the text moves.
        direction: SlideDirection,
    },
    /// The text grows from nothing, slightly overshoots its size and settles.
    Pop,
    /// The text grows into place while fading in.
    ZoomIn,
    /// The text shrinks into place from a larger size while fading in.
    ZoomOut,
    /// The text comes into focus.
    BlurIn,
    /// The text makes one turn on itself while growing into place.
    SpinIn,
    /// The text swings like a hanging sign, then comes to rest.
    Swing,
    /// The text falls from a large size onto the picture, which shakes.
    Stamp,
    /// The text is uncovered from left to right behind a soft edge.
    Wipe,
    /// A bright light around the letters calms down to their own glow.
    GlowIn,
    /// The letters stand far apart, stretched, and close in.
    Stretch,
    /// The letters start on top of each other and spread to their places.
    TrackingExpand,

    // ----- Line by line -----
    /// Each line rises out of a hidden edge under it.
    LineReveal,

    // ----- Word by word -----
    /// The words appear one after another.
    WordByWord,
    /// The words pop up one after another.
    WordPop,
    /// The words shoot in from the left one after another, and spring back.
    ElasticSlide,

    // ----- Letter by letter -----
    /// The letters appear one after another, as if typed.
    TypeOn,
    /// The letters are typed behind a blinking cursor.
    CursorTyping,
    /// The letters rise into place one after another while fading in.
    RiseByLetter,
    /// The letters fall into place one after another and bounce.
    DropByLetter,
    /// The letters come in riding a wave.
    WaveIn,
    /// The letters spring up from nothing one after another.
    BounceByLetter,
    /// The letters come into focus one after another.
    BlurByLetter,
    /// The letters turn upright one after another.
    RotateIn,
    /// The letters turn over one after another, like cards.
    Flip,
    /// The letters fade in, in no particular order.
    RandomLetters,
    /// The letters light up like a neon sign that hesitates.
    NeonFlicker,
}

impl TextAnimationStyle {
    /// Every style, a slide being shown going up, in the order they are offered.
    pub const ALL: [Self; 28] = [
        Self::Fade,
        Self::Slide {
            direction: SlideDirection::Up,
        },
        Self::Pop,
        Self::TypeOn,
        Self::CursorTyping,
        Self::WordByWord,
        Self::WordPop,
        Self::RiseByLetter,
        Self::DropByLetter,
        Self::WaveIn,
        Self::BounceByLetter,
        Self::BlurByLetter,
        Self::BlurIn,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::LineReveal,
        Self::Wipe,
        Self::ElasticSlide,
        Self::Stretch,
        Self::TrackingExpand,
        Self::RotateIn,
        Self::Flip,
        Self::Swing,
        Self::SpinIn,
        Self::Stamp,
        Self::RandomLetters,
        Self::NeonFlicker,
        Self::GlowIn,
    ];

    /// The style's name in files and in Claude's tools, for example `"type_on"`.
    pub fn id(&self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Slide { .. } => "slide",
            Self::Pop => "pop",
            Self::ZoomIn => "zoom_in",
            Self::ZoomOut => "zoom_out",
            Self::BlurIn => "blur_in",
            Self::SpinIn => "spin_in",
            Self::Swing => "swing",
            Self::Stamp => "stamp",
            Self::Wipe => "wipe",
            Self::GlowIn => "glow_in",
            Self::Stretch => "stretch",
            Self::TrackingExpand => "tracking_expand",
            Self::LineReveal => "line_reveal",
            Self::WordByWord => "word_by_word",
            Self::WordPop => "word_pop",
            Self::ElasticSlide => "elastic_slide",
            Self::TypeOn => "type_on",
            Self::CursorTyping => "cursor_typing",
            Self::RiseByLetter => "rise_by_letter",
            Self::DropByLetter => "drop_by_letter",
            Self::WaveIn => "wave_in",
            Self::BounceByLetter => "bounce_by_letter",
            Self::BlurByLetter => "blur_by_letter",
            Self::RotateIn => "rotate_in",
            Self::Flip => "flip",
            Self::RandomLetters => "random_letters",
            Self::NeonFlicker => "neon_flicker",
        }
    }

    /// The style of this name ([`TextAnimationStyle::id`]); a slide goes up.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.id() == id)
    }

    /// A short name for messages, for example `"type-on"`.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Slide { .. } => "slide",
            Self::Pop => "pop",
            Self::ZoomIn => "zoom in",
            Self::ZoomOut => "zoom out",
            Self::BlurIn => "blur in",
            Self::SpinIn => "spin in",
            Self::Swing => "swing",
            Self::Stamp => "stamp",
            Self::Wipe => "wipe",
            Self::GlowIn => "glow in",
            Self::Stretch => "stretch",
            Self::TrackingExpand => "tracking expand",
            Self::LineReveal => "line reveal",
            Self::WordByWord => "word by word",
            Self::WordPop => "word pop",
            Self::ElasticSlide => "elastic slide",
            Self::TypeOn => "type-on",
            Self::CursorTyping => "cursor typing",
            Self::RiseByLetter => "rise by letter",
            Self::DropByLetter => "drop by letter",
            Self::WaveIn => "wave in",
            Self::BounceByLetter => "bounce by letter",
            Self::BlurByLetter => "blur by letter",
            Self::RotateIn => "rotate in",
            Self::Flip => "flip",
            Self::RandomLetters => "random letters",
            Self::NeonFlicker => "neon flicker",
        }
    }
}

// ----- Loops -----

/// The shortest time a loop may take to repeat: shorter, a blinking text would
/// flash more than five times a second.
pub const SHORTEST_LOOP_PERIOD: TimeSpan = TimeSpan::from_milliseconds(200);
/// The longest time a loop may take to repeat.
pub const LONGEST_LOOP_PERIOD: TimeSpan = TimeSpan::from_whole_seconds(60);
/// The longest time a loop takes to gather strength after the entry, and to
/// come to rest before the exit.
const LONGEST_LOOP_EASING: TimeSpan = TimeSpan::from_milliseconds(400);

/// What a text does between its entry and its exit, again and again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextLoopAnimation {
    /// What the text does.
    pub style: TextLoopStyle,
    /// How long it takes before it repeats: the shorter, the faster.
    pub period: TimeSpan,
}

/// What a text does over and over while it stays on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextLoopStyle {
    /// The text grows and shrinks slightly, like a heartbeat.
    Pulse,
    /// The text drifts gently up and down.
    Float,
    /// The text rocks from side to side, hung from above.
    Swing,
    /// The letters ride a wave.
    Wave,
    /// The letters hop one after another.
    Bounce,
    /// The text trembles.
    Shake,
    /// The text goes out and comes back.
    Blink,
    /// Letters go out for an instant, like a tired neon sign.
    NeonFlicker,
    /// The light around the letters breathes.
    GlowPulse,
    /// The colours of the rainbow run through the letters.
    Rainbow,
    /// The letters squash and stretch like jelly.
    Jelly,
    /// The text comes slowly closer, then goes back.
    SlowZoom,
}

impl TextLoopStyle {
    /// Every loop, in the order they are offered.
    pub const ALL: [Self; 12] = [
        Self::Pulse,
        Self::Float,
        Self::Swing,
        Self::Wave,
        Self::Bounce,
        Self::Shake,
        Self::Blink,
        Self::NeonFlicker,
        Self::GlowPulse,
        Self::Rainbow,
        Self::Jelly,
        Self::SlowZoom,
    ];

    /// The loop's name in files and in Claude's tools, for example `"glow_pulse"`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Pulse => "pulse",
            Self::Float => "float",
            Self::Swing => "swing",
            Self::Wave => "wave",
            Self::Bounce => "bounce",
            Self::Shake => "shake",
            Self::Blink => "blink",
            Self::NeonFlicker => "neon_flicker",
            Self::GlowPulse => "glow_pulse",
            Self::Rainbow => "rainbow",
            Self::Jelly => "jelly",
            Self::SlowZoom => "slow_zoom",
        }
    }

    /// The loop of this name ([`TextLoopStyle::id`]).
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.id() == id)
    }

    /// A short name for messages, for example `"glow pulse"`.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::NeonFlicker => "neon flicker",
            Self::GlowPulse => "glow pulse",
            Self::SlowZoom => "slow zoom",
            other => other.id(),
        }
    }

    /// The period a new loop of this style gets: what looks natural for it.
    pub const fn default_period(self) -> TimeSpan {
        TimeSpan::from_milliseconds(match self {
            Self::Shake => 600,
            Self::Blink => 1_000,
            Self::Pulse | Self::Jelly => 1_200,
            Self::Wave | Self::Bounce => 1_600,
            Self::Swing | Self::GlowPulse => 2_000,
            Self::Float => 2_400,
            Self::NeonFlicker => 2_600,
            Self::Rainbow => 3_000,
            Self::SlowZoom => 8_000,
        })
    }
}

// ----- Every animation of a text -----

/// How a text appears, lives and disappears, all together: what a template or
/// a saved look carries (decision record 0155).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextAnimationSet {
    /// How the text appears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<TextAnimation>,
    /// What it does while it stays.
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub looping: Option<TextLoopAnimation>,
    /// How it disappears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<TextAnimation>,
}

impl TextAnimationSet {
    /// Whether nothing moves.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Which animation of a text plays at one moment, and where it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TextAnimationMoment {
    /// The text is still.
    #[default]
    Still,
    /// The text appears or disappears.
    Edge {
        /// How.
        style: TextAnimationStyle,
        /// Where it is: `Entering` or `Leaving`.
        phase: EdgePhase,
    },
    /// The text plays its loop.
    Loop {
        /// Which one.
        style: TextLoopStyle,
        /// How many times it has played since it started, the current time
        /// included: 2.25 is a quarter of the way through the third.
        turns: f64,
        /// From 0 (at rest) to 1 (in full): it gathers strength after the
        /// entry and comes to rest before the exit, so neither ends in a jump.
        strength: f32,
    },
}

/// Where a loop is, `time_since_start` after it started and `time_left` before
/// the exit, if there is one. `follows_an_entry` tells whether it started where
/// an entry left the text.
pub(crate) fn loop_moment(
    animation: TextLoopAnimation,
    time_since_start: TimeSpan,
    follows_an_entry: bool,
    time_before_exit: Option<TimeSpan>,
) -> TextAnimationMoment {
    let easing = LONGEST_LOOP_EASING.min(TimeSpan::from_ticks(animation.period.ticks() / 2));
    let eased = |time_from_rest: TimeSpan| {
        let fraction = if easing.is_zero() {
            1.0
        } else {
            time_from_rest.min(easing).fraction_of(easing) as f32
        };
        fraction * fraction * (3.0 - 2.0 * fraction)
    };
    let gathering = if follows_an_entry {
        eased(time_since_start)
    } else {
        1.0
    };
    let resting = time_before_exit.map_or(1.0, eased);
    TextAnimationMoment::Loop {
        style: animation.style,
        turns: if animation.period.is_zero() {
            0.0
        } else {
            time_since_start.fraction_of(animation.period)
        },
        strength: gathering.min(resting),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_is_found_by_the_name_it_has_in_files() {
        for (index, style) in TextAnimationStyle::ALL.into_iter().enumerate() {
            assert_eq!(TextAnimationStyle::from_id(style.id()), Some(style));
            let written = serde_json::to_value(style).unwrap();
            assert_eq!(written["type"], style.id());
            assert!(!style.display_name().is_empty());
            assert!(
                TextAnimationStyle::ALL[index + 1..]
                    .iter()
                    .all(|other| other.id() != style.id())
            );
        }
        for style in TextLoopStyle::ALL {
            assert_eq!(TextLoopStyle::from_id(style.id()), Some(style));
            assert_eq!(serde_json::to_value(style).unwrap(), style.id());
            let period = style.default_period();
            assert!((SHORTEST_LOOP_PERIOD..=LONGEST_LOOP_PERIOD).contains(&period));
        }
        assert_eq!(TextAnimationStyle::from_id("sparkle"), None);
    }

    #[test]
    fn a_set_writes_only_what_it_holds() {
        let set = TextAnimationSet {
            looping: Some(TextLoopAnimation {
                style: TextLoopStyle::Float,
                period: TimeSpan::from_whole_seconds(2),
            }),
            ..TextAnimationSet::default()
        };
        let written = serde_json::to_value(set).unwrap();
        assert_eq!(written.as_object().unwrap().len(), 1);
        assert_eq!(written["loop"]["style"], "float");
        assert_eq!(
            serde_json::from_value::<TextAnimationSet>(written).unwrap(),
            set
        );
        assert!(TextAnimationSet::default().is_empty() && !set.is_empty());
    }
}

//! How a clip's picture is laid over what is below it: its blend mode
//! (decision record 0105) and what fills the canvas around a picture smaller
//! than it (decision record 0106).
//!
//! Both are settings of the clip, like its opacity, not effects on its
//! pixels: the renderer applies them when it draws the clip. Rendering them
//! is the job of `kadr-render`.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::color::Color;

/// How a clip's colours combine with the colours already on the canvas below
/// it. Every mode works on gamma-encoded R'G'B' from 0 to 1, channel by
/// channel, with the clip's opacity (and its transparency) mixing the result
/// with what was below, as the W3C's "Compositing and Blending" defines them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    /// The clip covers what is below (the usual case).
    #[default]
    Normal,
    /// Darkens: below × clip. White changes nothing, black gives black.
    Multiply,
    /// Lightens: the opposite of multiply. Black changes nothing.
    Screen,
    /// Multiply on dark areas below, screen on light ones: more contrast.
    Overlay,
    /// Adds the clip's light to what is below, up to white (linear dodge).
    Add,
    /// Keeps the darker of the two, channel by channel.
    Darken,
    /// Keeps the lighter of the two, channel by channel.
    Lighten,
    /// A gentle overlay: darkens or lightens what is below a little.
    SoftLight,
    /// The difference between the two: identical colours give black.
    Difference,
}

impl BlendMode {
    /// Every blend mode, in display order.
    pub const ALL: [BlendMode; 9] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Add,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::SoftLight,
        BlendMode::Difference,
    ];

    /// The name used in files, tools and messages, for example `"soft_light"`.
    pub fn name(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Overlay => "overlay",
            BlendMode::Add => "add",
            BlendMode::Darken => "darken",
            BlendMode::Lighten => "lighten",
            BlendMode::SoftLight => "soft_light",
            BlendMode::Difference => "difference",
        }
    }

    /// The blend mode named `name` (as [`BlendMode::name`] gives it).
    pub fn from_name(name: &str) -> Option<BlendMode> {
        BlendMode::ALL.into_iter().find(|mode| mode.name() == name)
    }
}

impl fmt::Display for BlendMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// What fills the canvas behind a video or image clip that does not cover it
/// (a landscape video in a vertical project), instead of the project's
/// background colour.
///
/// The fill belongs to the clip: it covers the **whole canvas**, under the
/// clip, so it also hides the tracks below. It follows the clip's transitions
/// (it fades and moves with it), but not the clip's own position, scale,
/// rotation or opacity, which only place the clip over it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BackgroundFill {
    /// The clip's own picture (what its crop keeps, steadied and with its
    /// colour effects, but without its chroma key), enlarged to cover the
    /// canvas and blurred: the "canvas blur" of phone editors.
    BlurredCopy {
        /// From 0 (enlarged, not blurred) to 1 (the strongest blur: a radius
        /// of a tenth of the canvas's shorter side).
        blur_strength: f32,
    },
    /// A plain colour.
    Color {
        /// The colour (its transparency is ignored: the fill is opaque).
        color: Color,
    },
}

impl BackgroundFill {
    /// The blur strength new blurred fills get.
    pub const DEFAULT_BLUR_STRENGTH: f32 = 0.5;

    /// A blurred copy at the default strength.
    pub const fn default_blurred_copy() -> Self {
        BackgroundFill::BlurredCopy {
            blur_strength: Self::DEFAULT_BLUR_STRENGTH,
        }
    }

    /// A short name for messages: `"blurred copy"` or `"colour"`.
    pub fn display_name(&self) -> &'static str {
        match self {
            BackgroundFill::BlurredCopy { .. } => "blurred copy",
            BackgroundFill::Color { .. } => "colour",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_mode_names_round_trip_and_match_the_file_format() {
        for mode in BlendMode::ALL {
            assert_eq!(BlendMode::from_name(mode.name()), Some(mode));
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(json, format!("\"{}\"", mode.name()));
        }
        assert_eq!(BlendMode::from_name("hard_light"), None);
        assert_eq!(BlendMode::default(), BlendMode::Normal);
    }

    #[test]
    fn background_fills_are_saved_with_their_type() {
        let json = serde_json::to_string(&BackgroundFill::default_blurred_copy()).unwrap();
        assert_eq!(json, r#"{"type":"blurred_copy","blur_strength":0.5}"#);
        let colour = BackgroundFill::Color {
            color: Color::from_rgb(10, 20, 30),
        };
        let read: BackgroundFill =
            serde_json::from_str(&serde_json::to_string(&colour).unwrap()).unwrap();
        assert_eq!(read, colour);
    }
}

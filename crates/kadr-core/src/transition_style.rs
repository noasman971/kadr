//! What pictures do during a transition: every style, and which way it can go.
//!
//! [`TransitionStyle`] is what a project stores: a style with the directions it
//! really has, so that a circle can never open "to the left". Interfaces choose
//! in two steps, a kind then a direction: [`TransitionKind`] is the style
//! without its direction, [`TransitionKind::directions`] lists the ones it can
//! take, and [`TransitionStyle::with_direction`] puts the two together. A new
//! style is added here once; the app, Claude's tools and the command line read
//! the list from [`TransitionKind::ALL`].
//!
//! How each style looks: `docs/transitions-and-text-animations.md`. Decision
//! record: `docs/decisions/0154-many-transitions-and-borrowed-pictures.md`.

use serde::{Deserialize, Serialize};

/// The direction pictures, or the edge between two pictures, move in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlideDirection {
    /// Towards the left: an entering picture comes from the right edge.
    Left,
    /// Towards the right: an entering picture comes from the left edge.
    Right,
    /// Upwards: an entering picture comes from the bottom edge.
    Up,
    /// Downwards: an entering picture comes from the top edge.
    Down,
}

impl SlideDirection {
    /// The direction as a unit step on the canvas (x to the right, y downwards).
    pub fn unit_step(self) -> (f32, f32) {
        match self {
            SlideDirection::Left => (-1.0, 0.0),
            SlideDirection::Right => (1.0, 0.0),
            SlideDirection::Up => (0.0, -1.0),
            SlideDirection::Down => (0.0, 1.0),
        }
    }
}

/// Whether pictures grow or shrink during a zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoomDirection {
    /// Pictures grow, as if the camera moved forwards.
    In,
    /// Pictures shrink, as if the camera moved backwards.
    Out,
}

/// How the pieces of a transition lie: blinds, doors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    /// Horizontal slats; doors sliding apart to the left and the right.
    Horizontal,
    /// Vertical slats; doors sliding apart upwards and downwards.
    Vertical,
}

/// Every direction a style may take, whatever its family, as interfaces offer
/// them ([`TransitionKind::directions`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionDirection {
    /// Towards the left.
    Left,
    /// Towards the right.
    Right,
    /// Upwards.
    Up,
    /// Downwards.
    Down,
    /// Growing, the camera moving forwards.
    In,
    /// Shrinking, the camera moving backwards.
    Out,
    /// Along the width.
    Horizontal,
    /// Along the height.
    Vertical,
}

impl TransitionDirection {
    /// Every direction.
    pub const ALL: [Self; 8] = [
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
        Self::In,
        Self::Out,
        Self::Horizontal,
        Self::Vertical,
    ];

    /// Its name in files and for Claude, for example `"left"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Up => "up",
            Self::Down => "down",
            Self::In => "in",
            Self::Out => "out",
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    fn as_slide(self) -> Option<SlideDirection> {
        match self {
            Self::Left => Some(SlideDirection::Left),
            Self::Right => Some(SlideDirection::Right),
            Self::Up => Some(SlideDirection::Up),
            Self::Down => Some(SlideDirection::Down),
            _ => None,
        }
    }

    fn as_zoom(self) -> Option<ZoomDirection> {
        match self {
            Self::In => Some(ZoomDirection::In),
            Self::Out => Some(ZoomDirection::Out),
            _ => None,
        }
    }

    fn as_axis(self) -> Option<SplitAxis> {
        match self {
            Self::Horizontal => Some(SplitAxis::Horizontal),
            Self::Vertical => Some(SplitAxis::Vertical),
            _ => None,
        }
    }
}

impl From<SlideDirection> for TransitionDirection {
    fn from(direction: SlideDirection) -> Self {
        match direction {
            SlideDirection::Left => Self::Left,
            SlideDirection::Right => Self::Right,
            SlideDirection::Up => Self::Up,
            SlideDirection::Down => Self::Down,
        }
    }
}

impl From<ZoomDirection> for TransitionDirection {
    fn from(direction: ZoomDirection) -> Self {
        match direction {
            ZoomDirection::In => Self::In,
            ZoomDirection::Out => Self::Out,
        }
    }
}

impl From<SplitAxis> for TransitionDirection {
    fn from(axis: SplitAxis) -> Self {
        match axis {
            SplitAxis::Horizontal => Self::Horizontal,
            SplitAxis::Vertical => Self::Vertical,
        }
    }
}

const SLIDE_DIRECTIONS: &[TransitionDirection] = &[
    TransitionDirection::Left,
    TransitionDirection::Right,
    TransitionDirection::Up,
    TransitionDirection::Down,
];
const ZOOM_DIRECTIONS: &[TransitionDirection] =
    &[TransitionDirection::In, TransitionDirection::Out];
const SPLIT_AXES: &[TransitionDirection] = &[
    TransitionDirection::Horizontal,
    TransitionDirection::Vertical,
];

/// Writes the styles once: the stored enum, the kinds, their names and the
/// conversions between them. Each line gives a style's variant, its name in
/// files, its name in messages, and the family of its direction, if any.
macro_rules! transition_styles {
    ($(
        $(#[$documentation:meta])*
        $variant:ident $file_name:literal $display_name:literal
        $(($direction_type:ident, $directions:ident, $as_direction:ident))?;
    )+) => {
        /// What a picture does during a transition.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(tag = "type")]
        pub enum TransitionStyle {
            $(
                $(#[$documentation])*
                #[serde(rename = $file_name)]
                $variant $({
                    /// Which way it goes.
                    direction: $direction_type,
                })?,
            )+
        }

        /// A transition style without its direction.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum TransitionKind {
            $(
                $(#[$documentation])*
                #[serde(rename = $file_name)]
                $variant,
            )+
        }

        impl TransitionKind {
            /// Every kind, in the order interfaces list them.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Its name in files and for Claude, for example `"whip_pan"`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $file_name,)+
                }
            }

            /// Its name in messages, for example `"whip pan"`.
            pub fn display_name(self) -> &'static str {
                match self {
                    $(Self::$variant => $display_name,)+
                }
            }

            /// The directions it can take, the default one first; none for a
            /// style that has no direction.
            pub fn directions(self) -> &'static [TransitionDirection] {
                match self {
                    $(Self::$variant => transition_styles!(@directions $($directions)?),)+
                }
            }
        }

        impl TransitionStyle {
            /// The style without its direction.
            pub fn kind(self) -> TransitionKind {
                match self {
                    $(Self::$variant { .. } => TransitionKind::$variant,)+
                }
            }

            /// The style's direction, when it has one.
            pub fn direction(self) -> Option<TransitionDirection> {
                match self {
                    $(transition_styles!(@pattern $variant direction $($direction_type)?) =>
                        transition_styles!(@direction direction $($direction_type)?),)+
                }
            }

            /// The style of `kind` going in `direction`: `None` when `kind`
            /// cannot go that way, or needs a direction and got none.
            fn exactly(kind: TransitionKind, direction: Option<TransitionDirection>) -> Option<Self> {
                match kind {
                    $(TransitionKind::$variant => transition_styles!(
                        @build direction $variant $($as_direction)?
                    ),)+
                }
            }
        }
    };
    (@directions) => { &[] };
    (@directions $directions:ident) => { $directions };
    (@pattern $variant:ident $direction:ident) => { Self::$variant };
    (@pattern $variant:ident $direction:ident $direction_type:ident) => {
        Self::$variant { $direction }
    };
    (@direction $direction:ident) => { None };
    (@direction $direction:ident $direction_type:ident) => { Some($direction.into()) };
    (@build $direction:ident $variant:ident) => {
        $direction.is_none().then_some(Self::$variant)
    };
    (@build $direction:ident $variant:ident $as_direction:ident) => {
        $direction
            .and_then(TransitionDirection::$as_direction)
            .map(|direction| Self::$variant { direction })
    };
}

transition_styles! {
    // ----- Basic -----
    /// The picture fades in or out. Over a clip touching it on the same track,
    /// this is a dissolve.
    Fade "fade" "fade";
    /// The first picture darkens to black, the second one rises from it.
    DipToBlack "dip_to_black" "dip to black";
    /// The first picture brightens to white, the second one rises from it.
    DipToWhite "dip_to_white" "dip to white";
    // ----- Movement -----
    /// The picture slides in from one side of the canvas, or out to the other.
    /// A clip touching it on the same track is pushed along.
    Slide "slide" "slide" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// The picture grows or shrinks while fading.
    Zoom "zoom" "zoom" (ZoomDirection, ZOOM_DIRECTIONS, as_zoom);
    /// The second picture slides over the first one, which stays still.
    Cover "cover" "cover" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// The first picture slides away and uncovers the second one.
    Reveal "reveal" "reveal" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// The first picture is drawn out like rubber along one direction, and the
    /// second one springs back from it.
    Stretch "stretch" "stretch" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// Both pictures turn, blurred by the turn.
    Spin "spin" "spin";
    /// The first picture shrinks away with a soft shadow; the second one is
    /// behind it.
    Shrink "shrink" "shrink";
    // ----- Blur -----
    /// Both pictures blur, one dissolving into the other, then sharpen again.
    BlurDissolve "blur_dissolve" "blur dissolve";
    /// The camera rushes forwards or backwards, blurring from the centre.
    ZoomBlur "zoom_blur" "zoom blur" (ZoomDirection, ZOOM_DIRECTIONS, as_zoom);
    /// The camera turns quickly from one picture to the other, blurred along
    /// the way.
    WhipPan "whip_pan" "whip pan" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    // ----- Light -----
    /// A short burst of white light hides the cut.
    WhiteFlash "white_flash" "white flash";
    /// The highlights bloom over the picture while it dissolves.
    LightFade "light_fade" "light fade";
    /// A warm light sweeps over the picture, as at the end of a film reel.
    FilmBurn "film_burn" "film burn";
    // ----- Shapes -----
    /// A soft edge crosses the picture.
    Wipe "wipe" "wipe" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// A soft edge crosses the picture from one corner to the other, turned an
    /// eighth of a turn clockwise from its direction: `right` ends at the
    /// bottom-right corner, `up` at the top-right one.
    DiagonalWipe "diagonal_wipe" "diagonal wipe" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// The second picture opens in a growing circle.
    CircleOpen "circle_open" "circle opening";
    /// The first picture closes in a shrinking circle.
    CircleClose "circle_close" "circle closing";
    /// The second picture opens in a growing diamond.
    Diamond "diamond" "diamond";
    /// An edge sweeps round the picture like the hand of a clock.
    ClockWipe "clock_wipe" "clock wipe";
    /// Slats turn over one after the other.
    Blinds "blinds" "blinds" (SplitAxis, SPLIT_AXES, as_axis);
    /// The first picture splits in two halves that slide apart.
    SplitDoors "split_doors" "split doors" (SplitAxis, SPLIT_AXES, as_axis);
    /// Strips of the picture slide away one after the other, every other one
    /// the opposite way.
    Slices "slices" "slices";
    /// Eyelids close on the first picture and open on the second one.
    Blink "blink" "blink";
    // ----- Effects -----
    /// The picture breaks into larger and larger squares, then sharpens again.
    Pixelate "pixelate" "pixelate";
    /// The colours split and bands of the picture jump sideways.
    Glitch "glitch" "glitch";
    /// The second picture grows in patches, like ink in water.
    NoiseDissolve "noise_dissolve" "noise dissolve";
    /// A wide, ragged edge of mist crosses the picture.
    VapourWipe "vapour_wipe" "vapour wipe" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// A rippling edge crosses the picture.
    Wave "wave" "wave" (SlideDirection, SLIDE_DIRECTIONS, as_slide);
    /// The air trembles as over a hot road while one picture dissolves into
    /// the other.
    HeatHaze "heat_haze" "heat haze";
    /// The camera shakes, and the cut happens in the middle of it.
    Shake "shake" "shake";
}

impl TransitionStyle {
    /// The style of `kind` going in `direction`, or in the kind's default
    /// direction when none is given. `None` when `kind` cannot go that way.
    pub fn with_direction(
        kind: TransitionKind,
        direction: Option<TransitionDirection>,
    ) -> Option<Self> {
        Self::exactly(
            kind,
            direction.or_else(|| kind.directions().first().copied()),
        )
    }

    /// The style of `kind`, going in `preferred_direction` when it can, and in
    /// the kind's default direction otherwise.
    pub fn of_kind(kind: TransitionKind, preferred_direction: Option<TransitionDirection>) -> Self {
        Self::with_direction(kind, preferred_direction)
            .or_else(|| Self::with_direction(kind, None))
            .unwrap_or(Self::Fade)
    }

    /// A short name for messages, for example `"slide"`.
    pub fn display_name(self) -> &'static str {
        self.kind().display_name()
    }

    /// Every style in every direction it can take.
    pub fn all() -> impl Iterator<Item = Self> {
        TransitionKind::ALL.iter().flat_map(|&kind| {
            let directions = kind.directions();
            let undirected = directions.is_empty().then_some(None);
            undirected
                .into_iter()
                .chain(directions.iter().copied().map(Some))
                .filter_map(move |direction| Self::with_direction(kind, direction))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_directions_point_the_right_way_on_a_canvas_with_y_down() {
        assert_eq!(SlideDirection::Left.unit_step(), (-1.0, 0.0));
        assert_eq!(SlideDirection::Up.unit_step(), (0.0, -1.0));
    }

    #[test]
    fn every_style_is_found_again_from_its_kind_and_direction() {
        let mut count = 0;
        for style in TransitionStyle::all() {
            assert_eq!(
                TransitionStyle::with_direction(style.kind(), style.direction()),
                Some(style)
            );
            count += 1;
        }
        let expected: usize = TransitionKind::ALL
            .iter()
            .map(|kind| kind.directions().len().max(1))
            .sum();
        assert_eq!(count, expected);
        assert_eq!(TransitionKind::ALL.len(), 33);
    }

    #[test]
    fn styles_are_written_with_their_name_and_direction() {
        for style in TransitionStyle::all() {
            let written = serde_json::to_value(style).unwrap();
            assert_eq!(written["type"], style.kind().name());
            match style.direction() {
                Some(direction) => assert_eq!(written["direction"], direction.name()),
                None => assert_eq!(written.get("direction"), None),
            }
            assert_eq!(
                serde_json::from_value::<TransitionStyle>(written).unwrap(),
                style
            );
        }
    }

    #[test]
    fn a_direction_that_does_not_fit_is_refused_or_replaced_by_the_default() {
        assert_eq!(
            TransitionStyle::with_direction(TransitionKind::Zoom, Some(TransitionDirection::Left)),
            None
        );
        assert_eq!(
            TransitionStyle::with_direction(TransitionKind::Blink, Some(TransitionDirection::Left)),
            None
        );
        assert_eq!(
            TransitionStyle::of_kind(TransitionKind::Blinds, Some(TransitionDirection::Left)),
            TransitionStyle::Blinds {
                direction: SplitAxis::Horizontal
            }
        );
        assert_eq!(
            TransitionStyle::with_direction(TransitionKind::Cover, None),
            Some(TransitionStyle::Cover {
                direction: SlideDirection::Left
            })
        );
    }
}

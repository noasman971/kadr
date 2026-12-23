//! Transitions drawn by combining two whole pictures (decision record 0154).
//!
//! A fade, a slide and a zoom only move layers
//! ([`transition_motion`](crate::transition_motion)). Every other style needs
//! to see both pictures at once: the layers of the clip that leaves and those of
//! the clip that arrives are each drawn into a transparent picture of the
//! canvas's size (a *side*), then one function, `combine`, makes the result from
//! the two sides, and it is laid over the tracks below. With nothing on one side
//! of the edge, that side stays transparent.
//!
//! `combine` is written twice, step by step the same: here in Rust for the CPU
//! renderer, which is the reference, and in `gpu/transitions.wgsl` for the GPU.
//! `tests/gpu_matches_cpu.rs` compares the two for every style.
//!
//! Rules a style keeps:
//!
//! - at progress 0 it shows exactly the leaving side, at 1 exactly the arriving
//!   one: nothing jumps when the transition starts or ends;
//! - its sizes are fractions of the canvas, never pixels, because the preview
//!   composes at a smaller size than the export;
//! - colours have premultiplied alpha, so that mixing a picture with nothing
//!   stays correct;
//! - noise comes from one integer hash, the same bit for bit on both sides;
//! - a blur reads a fixed small number of points, in reduced copies of the side
//!   when the points are far apart.

pub(crate) mod combine;
pub(crate) mod sides;
mod small_vectors;

use std::ops::Range;

use kadr_core::compositing::BlendMode;
use kadr_core::media_asset::PictureSize;
use kadr_core::transition::{EdgePhase, SplitAxis, TransitionStyle, ZoomDirection};

use crate::layers::{CanvasDescription, VisualLayer};

/// The most copies of a side, each half the size of the one before, the side
/// itself included.
pub(crate) const MAXIMUM_SIDE_LEVELS: u32 = 7;

/// Two groups of layers to combine with a transition, in a frame's list of
/// layers. The arriving layers follow the leaving ones.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerTransition {
    /// The layers of the clip that leaves (its background fill included), as
    /// indexes in the frame's layers. Empty when nothing touches the edge.
    pub leaving_layers: Range<usize>,
    /// The layers of the clip that arrives.
    pub arriving_layers: Range<usize>,
    /// The style and how far it is.
    pub moment: CombinedMoment,
    /// How the combined picture blends with the tracks below. Inside each side,
    /// layers are drawn in the normal mode.
    pub blend_mode: BlendMode,
}

impl LayerTransition {
    /// The layers of both sides.
    pub fn layers(&self) -> Range<usize> {
        self.leaving_layers.start..self.arriving_layers.end
    }

    /// Whether its ranges name layers among `layer_count`, in order.
    fn fits(&self, layer_count: usize) -> bool {
        self.leaving_layers.start <= self.leaving_layers.end
            && self.leaving_layers.end == self.arriving_layers.start
            && self.arriving_layers.start <= self.arriving_layers.end
            && self.arriving_layers.end <= layer_count
    }
}

/// A style drawn by combining two pictures, at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombinedMoment {
    style: TransitionStyle,
    progress: f32,
}

impl CombinedMoment {
    /// `style` at `progress` (from 0, the leaving picture, to 1, the arriving
    /// one); `None` for the styles drawn by moving layers (fade, slide, zoom).
    pub fn new(style: TransitionStyle, progress: f32) -> Option<Self> {
        StyleSettings::of(style).map(|_| Self {
            style,
            progress: progress.clamp(0.0, 1.0),
        })
    }

    /// `style` where a clip is in its entry or exit; `None` when it is settled,
    /// or for the styles drawn by moving layers.
    pub fn at_phase(style: TransitionStyle, phase: EdgePhase) -> Option<Self> {
        match phase {
            EdgePhase::Entering { progress } | EdgePhase::Leaving { progress } => {
                Self::new(style, progress)
            }
            EdgePhase::Settled => None,
        }
    }

    /// The transition style.
    pub fn style(&self) -> TransitionStyle {
        self.style
    }

    /// How far it is, from 0 to 1.
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// What `combine` reads, for a canvas of `canvas_size`.
    pub(crate) fn settings(&self, canvas_size: PictureSize) -> CombineSettings {
        let style = StyleSettings::of(self.style).unwrap_or(StyleSettings {
            shader_index: 0,
            step: (0.0, 0.0),
            reads_reduced_sides: false,
        });
        CombineSettings {
            shader_index: style.shader_index,
            progress: self.progress,
            step: style.step,
            canvas_size: (
                canvas_size.width_in_pixels as f32,
                canvas_size.height_in_pixels as f32,
            ),
            reads_reduced_sides: style.reads_reduced_sides,
        }
    }
}

/// What `combine` reads besides the two sides: the uniforms of the shader.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CombineSettings {
    /// The style's number in `transitions.wgsl` and `combine.rs`.
    pub(crate) shader_index: u32,
    /// From 0 to 1.
    pub(crate) progress: f32,
    /// The style's direction as a unit step (x to the right, y downwards). For
    /// styles going in or out: 1 or −1 in x. For horizontal pieces: (1, 0);
    /// vertical ones: (0, 1).
    pub(crate) step: (f32, f32),
    /// Width and height in pixels.
    pub(crate) canvas_size: (f32, f32),
    /// Whether the style reads the reduced copies of the sides (a blur, a
    /// picture drawn smaller): they are only made when it does.
    pub(crate) reads_reduced_sides: bool,
}

/// What does not change during a transition.
struct StyleSettings {
    shader_index: u32,
    step: (f32, f32),
    reads_reduced_sides: bool,
}

impl StyleSettings {
    /// `None` for the styles drawn by moving layers.
    fn of(style: TransitionStyle) -> Option<Self> {
        const NO_STEP: (f32, f32) = (0.0, 0.0);
        let zoom_step = |direction| match direction {
            ZoomDirection::In => (1.0, 0.0),
            ZoomDirection::Out => (-1.0, 0.0),
        };
        let axis_step = |axis| match axis {
            SplitAxis::Horizontal => (1.0, 0.0),
            SplitAxis::Vertical => (0.0, 1.0),
        };
        let (shader_index, step, reads_reduced_sides) = match style {
            TransitionStyle::Fade
            | TransitionStyle::Slide { .. }
            | TransitionStyle::Zoom { .. } => {
                return None;
            }
            TransitionStyle::DipToBlack => (combine::DIP_TO_BLACK, NO_STEP, false),
            TransitionStyle::DipToWhite => (combine::DIP_TO_WHITE, NO_STEP, false),
            TransitionStyle::WhiteFlash => (combine::WHITE_FLASH, NO_STEP, false),
            TransitionStyle::LightFade => (combine::LIGHT_FADE, NO_STEP, true),
            TransitionStyle::BlurDissolve => (combine::BLUR_DISSOLVE, NO_STEP, true),
            TransitionStyle::ZoomBlur { direction } => {
                (combine::ZOOM_BLUR, zoom_step(direction), true)
            }
            TransitionStyle::Cover { direction } => (combine::COVER, direction.unit_step(), false),
            TransitionStyle::Reveal { direction } => {
                (combine::REVEAL, direction.unit_step(), false)
            }
            TransitionStyle::Wipe { direction } => (combine::WIPE, direction.unit_step(), false),
            TransitionStyle::DiagonalWipe { direction } => {
                (combine::DIAGONAL_WIPE, direction.unit_step(), false)
            }
            TransitionStyle::WhipPan { direction } => {
                (combine::WHIP_PAN, direction.unit_step(), true)
            }
            TransitionStyle::Stretch { direction } => {
                (combine::STRETCH, direction.unit_step(), false)
            }
            TransitionStyle::Spin => (combine::SPIN, NO_STEP, true),
            TransitionStyle::CircleOpen => (combine::CIRCLE_OPEN, NO_STEP, false),
            TransitionStyle::CircleClose => (combine::CIRCLE_CLOSE, NO_STEP, false),
            TransitionStyle::Diamond => (combine::DIAMOND, NO_STEP, false),
            TransitionStyle::ClockWipe => (combine::CLOCK_WIPE, NO_STEP, false),
            TransitionStyle::Blinds { direction } => (combine::BLINDS, axis_step(direction), false),
            TransitionStyle::SplitDoors { direction } => {
                (combine::SPLIT_DOORS, axis_step(direction), false)
            }
            TransitionStyle::Slices => (combine::SLICES, NO_STEP, false),
            TransitionStyle::Blink => (combine::BLINK, NO_STEP, true),
            TransitionStyle::Pixelate => (combine::PIXELATE, NO_STEP, true),
            TransitionStyle::Glitch => (combine::GLITCH, NO_STEP, false),
            TransitionStyle::NoiseDissolve => (combine::NOISE_DISSOLVE, NO_STEP, false),
            TransitionStyle::VapourWipe { direction } => {
                (combine::VAPOUR_WIPE, direction.unit_step(), false)
            }
            TransitionStyle::Wave { direction } => (combine::WAVE, direction.unit_step(), false),
            TransitionStyle::HeatHaze => (combine::HEAT_HAZE, NO_STEP, true),
            TransitionStyle::FilmBurn => (combine::FILM_BURN, NO_STEP, false),
            TransitionStyle::Shrink => (combine::SHRINK, NO_STEP, true),
            TransitionStyle::Shake => (combine::SHAKE, NO_STEP, true),
        };
        Some(Self {
            shader_index,
            step,
            reads_reduced_sides,
        })
    }
}

/// One thing to draw over the canvas, in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DrawingStep<'transition> {
    /// The layer of this index.
    Layer(usize),
    /// A transition, for all the layers of its two sides.
    Transition(&'transition LayerTransition),
}

/// What to draw for `layers` and `transitions`, from the bottom: each
/// transition takes the place of its layers. Transitions are given in the order
/// of their layers; one that does not fit the list, or overlaps the one before,
/// is ignored and its layers are drawn plainly.
pub(crate) fn drawing_steps<'transition>(
    layers: &[VisualLayer<'_>],
    transitions: &'transition [LayerTransition],
) -> Vec<DrawingStep<'transition>> {
    let mut steps = Vec::with_capacity(layers.len());
    let mut next_layer = 0;
    for transition in transitions {
        let side_layers = transition.layers();
        if !transition.fits(layers.len()) || side_layers.start < next_layer {
            continue;
        }
        steps.extend((next_layer..side_layers.start).map(DrawingStep::Layer));
        steps.push(DrawingStep::Transition(transition));
        next_layer = side_layers.end;
    }
    steps.extend((next_layer..layers.len()).map(DrawingStep::Layer));
    steps
}

/// How many copies of a side of the canvas's size are kept, itself included.
pub(crate) fn side_level_count(canvas: &CanvasDescription) -> u32 {
    let longest_side = canvas
        .size
        .width_in_pixels
        .max(canvas.size.height_in_pixels)
        .max(1);
    (longest_side.ilog2() + 1).min(MAXIMUM_SIDE_LEVELS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::transition::TransitionKind;

    #[test]
    fn only_fades_slides_and_zooms_move_layers_instead() {
        for style in TransitionStyle::all() {
            let moves_layers = matches!(
                style.kind(),
                TransitionKind::Fade | TransitionKind::Slide | TransitionKind::Zoom
            );
            assert_eq!(CombinedMoment::new(style, 0.5).is_none(), moves_layers);
        }
    }

    #[test]
    fn every_combined_style_has_its_own_number() {
        let mut numbers: Vec<u32> = TransitionKind::ALL
            .iter()
            .filter_map(|&kind| StyleSettings::of(TransitionStyle::of_kind(kind, None)))
            .map(|settings| settings.shader_index)
            .collect();
        numbers.sort_unstable();
        let expected: Vec<u32> = (0..numbers.len() as u32).collect();
        assert_eq!(numbers, expected);
    }

    #[test]
    fn progress_stays_between_the_two_pictures() {
        let moment = CombinedMoment::new(TransitionStyle::Blink, 1.7).unwrap();
        assert_eq!(moment.progress(), 1.0);
        assert_eq!(
            CombinedMoment::at_phase(TransitionStyle::Blink, EdgePhase::Settled),
            None
        );
    }
}

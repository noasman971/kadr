//! # kadr-render — composing the image of a timeline
//!
//! Given the pictures visible at one moment and how each is placed, this crate
//! produces the finished frame: it stacks the layers and applies their position,
//! scale, rotation, crop and opacity, then hands the encoder YUV 4:2:0 planes in
//! BT.709.
//!
//! - [`create_renderer`] picks the [`GpuRenderer`] (wgpu) when a GPU works, the
//!   [`CpuRenderer`] otherwise; both implement [`FrameRenderer`].
//! - [`TextRasterizer`] draws text clips with their font and style (bold,
//!   italic, underline, case, spacing, outline, shadow, glow and box), still or
//!   in a [`TextPose`] of their animation, and subtitle cues with their outline
//!   or box, shadow and glow ([`TextRasterizer::rasterize_subtitle`]).
//! - [`draw_text_tile`] draws a small picture of a title at one moment of its
//!   animations, for the lists of an interface.
//! - [`bundled_fonts`] lists the fonts Kadr brings with it, Inter first.
//! - [`LayerPlacement::of_clip_at`] reads a clip's (possibly animated)
//!   placement at a given moment.
//! - [`transition_motion`] moves layers during transitions;
//!   [`text_animation_frame`] moves a text's picture and says how its letters
//!   move.
//! - [`LayerTransition`] combines the pictures of the two clips of a cut for the
//!   transitions that need both at once (wipes, blurs, light, noise…).
//! - [`ColorLookupTable`] reads `.cube` colour LUTs; a layer applies one after its
//!   colour adjustments ([`LayerColorLut`]).
//! - [`PictureEffects`]: a layer's chroma key, sharpening and vignette; its
//!   placement carries its blend mode ([`blend_channel`]).
//! - [`background_fill_layer`] makes the picture that fills the canvas behind a
//!   clip smaller than it: a blurred, enlarged copy of it, or a colour.
//! - A [`SourceCorrection`] moves, turns and enlarges the source picture inside
//!   its layer's window (video stabilisation), before the window is placed.
//! - A single video that already fills the canvas is passed through untouched.
//!
//! ## Rules for this crate
//!
//! - The same renderers serve the live preview and the export, so what the user
//!   sees is what they get.
//! - The CPU renderer is the reference: the GPU renderer must produce the same
//!   picture within rounding (checked by tests).
//! - Colour conversions use the coefficients of `kadr_media::YuvColorSpace`, on
//!   both sides.
//!
//! See `docs/rendering.md`.

pub mod background_fill;
pub mod blend_modes;
pub mod color_adjustment;
pub mod color_lookup_table;
pub mod cpu_compositor;
pub mod font_library;
pub mod gpu;
pub mod layers;
pub mod picture_effects;
pub mod region_effects;
pub mod renderer;
pub mod subtitles;
pub mod text;
mod text_drawing;
mod text_effects;
mod text_layout;
pub mod text_motion;
mod text_tile;
pub mod transition_combining;
pub mod transitions;

pub use background_fill::{BackgroundFillLayer, BackgroundFillPicture, background_fill_layer};
pub use blend_modes::blend_channel;
pub use color_adjustment::{MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER, adjust_color};
pub use color_lookup_table::{
    ColorLookupTable, CubeFileError, LayerColorLut, LookupTableShape, MAXIMUM_1D_SIZE,
    MAXIMUM_3D_SIZE, MAXIMUM_COLOR_LUTS_PER_LAYER,
};
pub use cpu_compositor::{CpuRenderer, composite_layers_to_rgba};
pub use font_library::{
    BUNDLED_FONT_FAMILY, BundledFont, FontCategory, FontFaceSupport, bundled_fonts,
    installed_font_families,
};
pub use gpu::GpuRenderer;
pub use layers::{
    CanvasDescription, CoveringWindow, LayerPlacement, LayerSizing, PictureFlip, SourceCorrection,
    SourceToCanvasMapping, VisualLayer,
};
pub use picture_effects::{PictureEffects, apply_chroma_key};
pub use region_effects::{HiddenRegion, hide_regions};
pub use renderer::{
    FrameRenderer, RenderError, RendererPreference, StartedFrame, create_renderer,
    is_drawn_as_it_is,
};
pub use subtitles::SubtitlePicture;
pub use text::TextRasterizer;
pub use text_motion::{TextPose, text_animation_frame};
pub use text_tile::draw_text_tile;
pub use transition_combining::{CombinedMoment, LayerTransition};
pub use transitions::{LayerMotion, TransitionRole, transition_motion};

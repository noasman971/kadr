//! # kadr-core — the Kadr data model
//!
//! This crate describes **what a video project is**, independently of how it is
//! decoded, rendered or displayed:
//!
//! - [`time`]: exact time in integer ticks, frame rates;
//! - [`project`]: the project settings, its media and its timeline;
//! - [`media_asset`]: the imported video, audio and image files;
//! - [`picture_orientation`]: how a file's stored pictures are turned upright;
//! - [`timeline`]: tracks stacked from bottom to top;
//! - [`clip`]: media or text placed on a track, with volume, opacity, position…;
//! - [`animation`]: keyframes that animate clip properties;
//! - [`compositing`]: blend modes, and what fills the canvas around a smaller
//!   picture;
//! - [`speed_ramp`]: speed curves and the exact time mapping they give;
//! - [`effect`]: colour adjustment, colour LUT, chroma key, sharpening,
//!   vignette, tracked blur and stabilisation;
//! - [`sound_effect`]: equaliser, echo, reverb, pitch shift and voice presets;
//! - [`beat_markers`]: the beats found in a clip's sound, by source time;
//! - [`transition`]: how videos and images enter and leave the picture;
//! - [`sound_fades`]: how a clip's sound rises at its start and falls at its end;
//! - [`text_animation`]: how texts appear, live and disappear;
//! - [`text_style`]: outline, shadow, glow, box, case and spacing of texts,
//!   and title style presets;
//! - [`subtitle`]: subtitle cues and the style a subtitle track gives them;
//! - [`srt`]: reading and writing `.srt` subtitle files;
//! - [`commands`]: every change, as a reversible command;
//! - [`history`]: the [`EditSession`](history::EditSession) applying commands
//!   with undo and redo;
//! - [`validation`]: the rules a project always respects;
//! - [`project_file`]: the versioned JSON `.kadr` file format.
//!
//! ## Rules for this crate
//!
//! - No video decoding, no GPU, no user interface, no platform-specific API.
//!   Everything here must compile for Windows, macOS, Linux and Android unchanged.
//! - Every change to a project goes through a command that can be undone,
//!   whether it comes from the mouse, the keyboard or Claude through MCP.
//! - Timeline positions use exact integer time, never `f64`.
//!
//! See `docs/data-model.md` for a guided tour.

pub mod animation;
pub mod beat_markers;
mod built_in_title_styles;
pub mod clip;
pub mod color;
pub mod commands;
pub mod compositing;
pub mod cuts;
pub mod effect;
pub mod error;
pub mod history;
pub mod ids;
pub mod media_asset;
pub mod picture_orientation;
pub mod project;
pub mod project_file;
pub mod sound_effect;
pub mod sound_fades;
pub mod speed_ramp;
pub mod srt;
pub mod subtitle;
pub mod text_animation;
pub mod text_style;
pub mod time;
pub mod timeline;
pub mod transition;
pub mod transition_style;
pub mod validation;

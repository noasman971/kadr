//! # kadr-engine — the single entry point for user interfaces
//!
//! The engine ties the other crates together. User interfaces (desktop app,
//! Android app, command line, MCP server) only talk to the engine:
//!
//! - [`project_files`]: save and open `.kadr` files (atomically);
//! - [`export`]: render a project to an MP4 file, with progress and cancellation;
//! - [`color_grading`]: read the `.cube` files of colour LUT effects;
//! - [`built_in_looks`]: Kadr's own looks, colour LUTs computed here, and
//!   [`look_tiles`], a clip's own frame with each of them, to choose from;
//! - [`clip_geometry`]: where a clip's source picture is on the canvas, for
//!   interfaces drawing on top of the preview;
//! - [`export_presets`]: the export sizes, and a project scaled to another size;
//! - [`fonts`]: the fonts Kadr brings with it and the installed ones, and
//!   whether a font's bold and italic are its own faces or made by Kadr;
//! - [`quick_assembly`]: build a simple project from a list of files;
//! - [`platform_media`]: the media backend this build was made with (FFmpeg on
//!   desktop, MediaCodec on Android);
//! - [`region_tracking`]: follow a selected region through a clip, forwards and
//!   backwards, to fill a tracked blur (the face blur);
//! - [`stabilization`]: measure a clip's camera path, and the correction that
//!   steadies each frame;
//! - [`preview`]: pictures of the timeline at any time, at an interface's size;
//! - [`proxies`]: smaller, easy-to-decode copies of heavy videos, made in the
//!   background and shown by the preview instead of the originals;
//! - [`timeline_sound`]: the mixed sound of any range of the timeline, for playback;
//! - [`media_overview`]: thumbnails and waveforms of media files;
//! - [`picture_scaling`]: shrinking pictures for display;
//! - [`still_frames`]: single pictures of a file, a clip or the timeline, and
//!   contact sheets of thumbnails;
//! - [`silence_analysis`]: the silent parts of a file's sound;
//! - [`beat_analysis`]: the beats of a clip's sound, kept as markers in source
//!   time to cut on the beat;
//! - [`silence_removal`]: the silences of a clip shortened to short pauses, in
//!   one undoable change;
//! - [`loudness`]: how loud a clip sounds (EBU R128, in LUFS), and the volume
//!   that brings it to a target;
//! - [`sound_conversion`]: a sound file turned into MP3;
//! - [`subtitle_files`]: `.srt` files read into a subtitle track, and subtitle
//!   tracks written back;
//! - [`text_templates`]: ready-made titles that already move, and
//!   [`text_tiles`], their moving pictures for the lists of an interface;
//! - [`title_style_presets`]: the built-in title looks and those the user
//!   saved, kept in the app's settings;
//! - `automatic_subtitles` (feature `speech`, on by default): subtitles made
//!   from the speech in the timeline's sound, on the computer (whisper.cpp, the
//!   model downloaded on demand).
//!
//! ## Rules for this crate
//!
//! - No user interface code and no dependency on Tauri: the engine is shared
//!   between desktop and mobile.
//! - Media access goes through a [`kadr_media::MediaBackend`], never directly
//!   through FFmpeg, so the Android backend can replace it. The backend is chosen
//!   by Cargo features: `ffmpeg` (on by default) for desktop; Android builds use
//!   `--no-default-features`.
//! - Speech recognition (whisper.cpp, built with CMake) is the `speech` feature,
//!   on by default: Android builds leave it out for now (decision record 0043).
//! - Long tasks report progress and can be cancelled from another thread.
//!
//! See `docs/architecture.md`.

#[cfg(feature = "speech")]
pub mod automatic_subtitles;
pub mod beat_analysis;
pub mod built_in_looks;
pub mod clip_geometry;
mod clip_sound;
pub mod color_grading;
pub mod export;
pub mod export_presets;
pub mod fonts;
mod frame_reading;
pub mod look_tiles;
pub mod loudness;
pub mod media_overview;
pub mod overview_cache;
pub mod picture_scaling;
pub mod platform_media;
pub mod preview;
pub mod project_files;
pub mod proxies;
pub mod quick_assembly;
pub mod region_tracking;
mod reversed_frames;
pub mod side_by_side;
pub mod silence_analysis;
pub mod silence_removal;
pub mod sound_conversion;
mod sound_parts;
pub mod stabilization;
pub mod still_frames;
pub mod subtitle_files;
#[cfg(test)]
mod test_media;
pub mod text_templates;
pub mod text_tiles;
pub mod timeline_sound;
pub mod title_style_presets;

pub use export::{
    CopySurvey, DEFAULT_GIF_FRAMES_PER_SECOND, DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS,
    ExportCancellation, ExportError, ExportProgress, ExportReport, ExportRequest, FileExport,
    GIF_FRAME_RATE_CHOICES, GIF_SHORTER_SIDE_CHOICES, GifExportRequest, MAXIMUM_GIF_DURATION,
    MAXIMUM_GIF_FRAMES_PER_SECOND, MAXIMUM_GIF_SHORTER_SIDE_IN_PIXELS,
    MINIMUM_GIF_SHORTER_SIDE_IN_PIXELS, NotCopiedPart, NotCopiedReason, PictureFileFormat,
    SoundExportRequest, StillPictureRequest, WantedEncoding, check_file_export,
    export_animated_gif, export_file, export_project, export_sound, export_still_picture,
    gif_picture_size, survey_copyable_parts, timeline_has_sound,
};
#[cfg(feature = "ffmpeg")]
pub use kadr_media::FfmpegBackend;
pub use kadr_media::{
    EncodingSpeed, ExportCapabilities, MediaBackend, MediaError, SoundFileFormat, VideoCodec,
    VideoEncoderPreference, VideoEncoderSupport, VideoQuality, VideoStreamDetails,
};
pub use kadr_render::{RendererPreference, SourceCorrection};
pub use platform_media::create_platform_media_backend;
pub use region_tracking::{
    ClipFootage, FootageChange, FramesNeverAnalysedByBlur, RegionTrackingError,
    RegionTrackingReport, RegionTrackingRequest, TrackedBlurFrameCounts, TrackingCancellation,
    TrackingProgress, corrected_tracked_blur, find_tracked_blur, track_region,
    tracked_blur_frame_counts, tracked_blur_frames_never_analysed, tracked_blur_ranges_to_check,
};
pub use stabilization::{
    CameraPathReport, FrameCorrection, StabilizationError, StabilizationRequest,
    StabilizationSummary, analyse_camera_path, stabilization_correction_at,
    stabilization_covers_clip, stabilization_summary, stabilization_with_smoothing,
};

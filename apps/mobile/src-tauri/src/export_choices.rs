//! The export sheet's choices (phase 9p, decision record 0152): the video's
//! resolution, frame rate, quality and codec, a GIF's size, frames per second
//! and stretch of the timeline, and the moment a still picture shows. Each is
//! optional: what is not chosen stays as `editor::export_settings` sets it
//! (the project's size and frame rate, the recommended quality, H.264). The
//! back end checks the whole export with `check_file_export` before starting
//! it (`ExportJobs::start`), so an HEVC the phone cannot write, or a GIF too
//! long, is refused at once, never in the background.

use kadr_app_backend::command_error::{CommandError, CommandResult};
use kadr_app_backend::copy_estimate::{CopyChoices, CopyEstimate, copy_estimate_of};
use kadr_app_backend::editing::FrameRateChoice;
use kadr_app_backend::export_job::{
    ExportFormats, ExportQuality, ExportSettings, ExportSize, ExportVideoCodec, TickRange,
    export_formats_of,
};
use serde::Deserialize;
use tauri::State;

use crate::app_state::MobileState;

/// What the export sheet chose; every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportChoices {
    /// A video's or a picture's size: the project's, or its shape at 480p to 4K.
    pub size: Option<ExportSize>,
    /// A video's frames per second.
    pub frame_rate: Option<FrameRateChoice>,
    /// A video's compression format.
    pub video_codec: Option<ExportVideoCodec>,
    /// A video's quality.
    pub quality: Option<ExportQuality>,
    /// The bit rate of the quality `custom`, in megabits per second.
    pub custom_megabits_per_second: Option<f64>,
    /// Copy the parts of the videos that nothing changes, not encoding them again
    /// (decision record 0160).
    pub copies_unchanged_parts: Option<bool>,
    /// A GIF's shorter side, in pixels.
    pub gif_shorter_side_in_pixels: Option<u32>,
    /// A GIF's frames per second.
    pub gif_frames_per_second: Option<u32>,
    /// The stretch of the timeline a GIF shows (at most a minute).
    pub gif_range: Option<TickRange>,
    /// The moment a still picture shows (the playhead), in ticks.
    pub picture_time_ticks: Option<u64>,
}

impl ExportChoices {
    /// Puts the choices into `settings`; what is not chosen stays.
    pub fn apply_to(&self, settings: &mut ExportSettings) {
        if let Some(size) = self.size {
            settings.size = size;
        }
        if let Some(frame_rate) = self.frame_rate {
            settings.frame_rate = Some(frame_rate);
        }
        if let Some(codec) = self.video_codec {
            settings.video_codec = codec;
        }
        if let Some(quality) = self.quality {
            settings.quality = quality;
        }
        if let Some(megabits) = self.custom_megabits_per_second {
            settings.custom_megabits_per_second = megabits;
        }
        if let Some(copies) = self.copies_unchanged_parts {
            settings.copies_unchanged_parts = copies;
        }
        if let Some(side) = self.gif_shorter_side_in_pixels {
            settings.gif_shorter_side_in_pixels = side;
        }
        if let Some(frames_per_second) = self.gif_frames_per_second {
            settings.gif_frames_per_second = frames_per_second;
        }
        if let Some(range) = self.gif_range {
            settings.gif_range = Some(range);
        }
        if let Some(time) = self.picture_time_ticks {
            settings.picture_time_ticks = time;
        }
    }
}

/// What the phone can export: H.264 and HEVC (with or without a hardware
/// encoder), and the sound formats. The first call starts each encoder once
/// (about a second); the media backend keeps the answer.
#[tauri::command]
pub async fn get_export_formats(state: State<'_, MobileState>) -> CommandResult<ExportFormats> {
    let backend = std::sync::Arc::clone(&state.backend);
    tauri::async_runtime::spawn_blocking(move || export_formats_of(backend.as_ref()))
        .await
        .map_err(CommandError::internal)
}

/// What an export of the project of `opening_identity` with these `choices` would copy
/// without encoding it again, for the sheet to say before it starts.
#[tauri::command]
pub async fn get_copy_estimate(
    state: State<'_, MobileState>,
    opening_identity: Option<u64>,
    choices: CopyChoices,
) -> CommandResult<CopyEstimate> {
    let project = state.editor.with_open_project(|open_project| {
        open_project.check_shown_opening(opening_identity)?;
        Ok(open_project.snapshot())
    })?;
    let backend = std::sync::Arc::clone(&state.backend);
    tauri::async_runtime::spawn_blocking(move || {
        copy_estimate_of(&project, backend.as_ref(), choices)
    })
    .await
    .map_err(CommandError::internal)?
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::editor::{MobileExportFormat, export_settings};

    #[test]
    fn choices_change_only_what_they_name() {
        let mut settings = export_settings(MobileExportFormat::Mp4, PathBuf::from("a.mp4"));
        let unchanged = settings.clone();
        ExportChoices::default().apply_to(&mut settings);
        assert_eq!(settings, unchanged);

        let choices: ExportChoices = serde_json::from_str(
            r#"{"size":"resolution720p","frameRate":"25","videoCodec":"hevc","quality":"higher","copiesUnchangedParts":true}"#,
        )
        .unwrap();
        choices.apply_to(&mut settings);
        assert_eq!(settings.size, ExportSize::Resolution720p);
        assert_eq!(settings.frame_rate, Some(FrameRateChoice::Fps25));
        assert_eq!(settings.video_codec, ExportVideoCodec::Hevc);
        assert_eq!(settings.quality, ExportQuality::Higher);
        assert!(settings.uses_hardware_encoder);
        assert!(settings.copies_unchanged_parts);
    }

    #[test]
    fn a_gif_and_a_picture_take_their_own_choices() {
        let mut gif = export_settings(MobileExportFormat::Gif, PathBuf::from("a.gif"));
        assert_eq!(
            (gif.gif_shorter_side_in_pixels, gif.gif_frames_per_second),
            (
                kadr_engine::DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS,
                kadr_engine::DEFAULT_GIF_FRAMES_PER_SECOND
            )
        );
        let choices: ExportChoices = serde_json::from_str(
            r#"{"gifShorterSideInPixels":480,"gifFramesPerSecond":10,"gifRange":{"startTicks":0,"endTicks":15360}}"#,
        )
        .unwrap();
        choices.apply_to(&mut gif);
        assert_eq!(
            (gif.gif_shorter_side_in_pixels, gif.gif_frames_per_second),
            (480, 10)
        );
        assert_eq!(
            gif.gif_range,
            Some(TickRange {
                start_ticks: 0,
                end_ticks: 15360
            })
        );

        let mut picture = export_settings(MobileExportFormat::Jpeg, PathBuf::from("a.jpg"));
        ExportChoices {
            picture_time_ticks: Some(1234),
            ..ExportChoices::default()
        }
        .apply_to(&mut picture);
        assert_eq!(picture.picture_time_ticks, 1234);
    }

    #[test]
    fn a_bit_rate_chosen_by_hand_is_kept() {
        let mut settings = export_settings(MobileExportFormat::Mp4, PathBuf::from("a.mp4"));
        let choices: ExportChoices =
            serde_json::from_str(r#"{"quality":"custom","customMegabitsPerSecond":20}"#).unwrap();
        choices.apply_to(&mut settings);
        assert_eq!(settings.quality, ExportQuality::Custom);
        assert_eq!(settings.custom_megabits_per_second, 20.0);
    }

    #[test]
    fn a_misspelt_choice_is_refused() {
        assert!(serde_json::from_str::<ExportChoices>(r#"{"sizes":"project"}"#).is_err());
    }
}

//! What an export that copies the unchanged parts of the videos would copy (decision
//! record 0160), said before it starts: the person sees whether the choice is worth it for
//! this project, and why it is not.

use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_engine::export_presets::project_at_export_size;
use kadr_engine::{
    CopySurvey, ExportCancellation, NotCopiedReason, VideoCodec, VideoEncoderPreference,
    WantedEncoding, survey_copyable_parts,
};
use kadr_media::MediaBackend;
use serde::{Deserialize, Serialize};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::FrameRateChoice;
use crate::export_job::{ExportSize, ExportVideoCodec, project_at_frame_rate};

/// The export's choices that decide what can be copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CopyChoices {
    /// The size of the video.
    pub size: ExportSize,
    /// Its frames per second; `None` for the project's own.
    #[serde(default)]
    pub frame_rate: Option<FrameRateChoice>,
    /// The compression format chosen, which decides between two that let as much be
    /// copied.
    #[serde(default)]
    pub video_codec: ExportVideoCodec,
}

/// Why a part of the timeline is encoded again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EncodedReason {
    /// Something changes it: a title, an effect, a transition, another speed…
    Edited,
    /// The video has another size than the export.
    PictureSize,
    /// The video has another frame rate than the export.
    FrameRate,
    /// It is next to a cut, or too short.
    NearCut,
    /// The video goes on for long without a picture a copy can start with.
    NoPlaceToStart,
    /// It comes from a video of another kind than those copied.
    OtherKind,
    /// Kadr cannot copy this kind of video.
    Video,
}

impl From<NotCopiedReason> for EncodedReason {
    fn from(reason: NotCopiedReason) -> Self {
        match reason {
            NotCopiedReason::Edited => Self::Edited,
            NotCopiedReason::PictureSize => Self::PictureSize,
            NotCopiedReason::FrameRate => Self::FrameRate,
            NotCopiedReason::NearCut => Self::NearCut,
            NotCopiedReason::NoPlaceToStart => Self::NoPlaceToStart,
            NotCopiedReason::OtherKind => Self::OtherKind,
            NotCopiedReason::Video(_) => Self::Video,
        }
    }
}

/// What would be copied.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyEstimate {
    /// The compression format of the file, `"h264"` or `"hevc"`: that of the videos
    /// copied. `None` when nothing can be.
    pub video_codec: Option<&'static str>,
    /// How long is copied.
    pub copied_seconds: f64,
    /// About how many bytes that adds to the file, when the videos say how heavy they are.
    pub copied_size_in_bytes: Option<u64>,
    /// How long the export lasts.
    pub duration_seconds: f64,
    /// Why most of the rest is not copied; `None` when everything is.
    pub main_reason: Option<EncodedReason>,
}

impl From<CopySurvey> for CopyEstimate {
    fn from(survey: CopySurvey) -> Self {
        // Reasons are the engine's: two obstacles of the videos are one here.
        let mut encoded: Vec<(EncodedReason, TimeSpan)> = Vec::new();
        for part in survey.not_copied {
            let reason = EncodedReason::from(part.reason);
            match encoded.iter_mut().find(|(known, _)| *known == reason) {
                Some((_, duration)) => *duration = *duration + part.duration,
                None => encoded.push((reason, part.duration)),
            }
        }
        // The first of the longest.
        let main_reason = encoded
            .into_iter()
            .rev()
            .max_by_key(|(_, duration)| *duration)
            .map(|(reason, _)| reason);
        Self {
            video_codec: survey.codec.map(|codec| match codec {
                VideoCodec::H264 => "h264",
                VideoCodec::Hevc => "hevc",
            }),
            copied_seconds: survey.copied.as_seconds(),
            copied_size_in_bytes: survey.copied_size_in_bytes,
            duration_seconds: survey.duration.as_seconds(),
            main_reason,
        }
    }
}

/// What an export of `project` with `choices` would copy. Opens each video: not for the
/// thread that answers the page.
///
/// # Errors
///
/// When the size cannot be used for this project.
pub fn copy_estimate_of(
    project: &Project,
    backend: &dyn MediaBackend,
    choices: CopyChoices,
) -> CommandResult<CopyEstimate> {
    let refused = |details: String| CommandError::new(ErrorCode::ExportFailed, details);
    let size = choices
        .size
        .picture_size(project.settings().canvas_size)
        .ok_or_else(|| refused("this size is too large for the project".to_string()))?;
    let mut project =
        project_at_export_size(project, size).map_err(|error| refused(error.to_string()))?;
    if let Some(frame_rate) = choices.frame_rate {
        project = project_at_frame_rate(project, frame_rate)?;
    }
    let wanted = WantedEncoding {
        video_codec: choices.video_codec.engine_codec(),
        encoder_preference: VideoEncoderPreference::HardwareFirst,
    };
    survey_copyable_parts(&project, backend, wanted, &ExportCancellation::new())
        .map(CopyEstimate::from)
        .map_err(|error| refused(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_engine::NotCopiedPart;
    use kadr_media::compressed_video::CopyObstacle;

    fn part(reason: NotCopiedReason, seconds: u64) -> NotCopiedPart {
        NotCopiedPart {
            reason,
            duration: TimeSpan::from_whole_seconds(seconds),
        }
    }

    #[test]
    fn the_page_is_told_the_main_reason() {
        let survey = CopySurvey {
            duration: TimeSpan::from_whole_seconds(20),
            codec: Some(VideoCodec::Hevc),
            copied: TimeSpan::from_whole_seconds(9),
            copied_size_in_bytes: Some(9_000_000),
            not_copied: vec![
                part(NotCopiedReason::Edited, 5),
                part(NotCopiedReason::Video(CopyObstacle::Colours), 3),
                part(NotCopiedReason::Video(CopyObstacle::PictureLayout), 3),
            ],
        };
        let estimate = serde_json::to_value(CopyEstimate::from(survey)).unwrap();
        assert_eq!(
            estimate,
            serde_json::json!({
                "videoCodec": "hevc",
                "copiedSeconds": 9.0,
                "copiedSizeInBytes": 9_000_000,
                "durationSeconds": 20.0,
                "mainReason": "video",
            })
        );
    }

    #[test]
    fn the_first_reason_wins_when_two_are_as_long() {
        let survey = CopySurvey {
            duration: TimeSpan::from_whole_seconds(4),
            codec: None,
            copied: TimeSpan::ZERO,
            copied_size_in_bytes: None,
            not_copied: vec![
                part(NotCopiedReason::PictureSize, 2),
                part(NotCopiedReason::NearCut, 2),
            ],
        };
        let estimate = CopyEstimate::from(survey);
        assert_eq!(estimate.main_reason, Some(EncodedReason::PictureSize));
        assert_eq!(estimate.video_codec, None);
    }
}

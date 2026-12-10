//! The project's frame rate and background colour, from the project inspector
//! (docs/ux.md, "Adjust a clip": the project when nothing is selected). The
//! canvas size has its own request, `SetCanvasSize`, which also refits titles.
//!
//! A change names only what changes ([`ProjectSettingsChanges`]); the rest is
//! read from the project when it is applied. Each change is one undo step.

use kadr_core::color::Color;
use kadr_core::commands::ChangeProjectSettings;
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::time::FrameRate;
use serde::Deserialize;

use super::EditOutcome;

/// The frame rates the project inspector offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum FrameRateChoice {
    /// 24000/1001 (cinema in NTSC countries).
    #[serde(rename = "23.976")]
    Fps23_976,
    /// 24 (cinema).
    #[serde(rename = "24")]
    Fps24,
    /// 25 (PAL countries).
    #[serde(rename = "25")]
    Fps25,
    /// 30000/1001 (NTSC).
    #[serde(rename = "29.97")]
    Fps29_97,
    /// 30.
    #[serde(rename = "30")]
    Fps30,
    /// 50.
    #[serde(rename = "50")]
    Fps50,
    /// 60000/1001.
    #[serde(rename = "59.94")]
    Fps59_94,
    /// 60.
    #[serde(rename = "60")]
    Fps60,
}

impl FrameRateChoice {
    /// The frame rate.
    pub const fn frame_rate(self) -> FrameRate {
        match self {
            Self::Fps23_976 => FrameRate::FPS_23_976,
            Self::Fps24 => FrameRate::FPS_24,
            Self::Fps25 => FrameRate::FPS_25,
            Self::Fps29_97 => FrameRate::FPS_29_97,
            Self::Fps30 => FrameRate::FPS_30,
            Self::Fps50 => FrameRate::FPS_50,
            Self::Fps59_94 => FrameRate::FPS_59_94,
            Self::Fps60 => FrameRate::FPS_60,
        }
    }
}

/// The project settings that change; the others keep their value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectSettingsChanges {
    /// Frames per second.
    pub frame_rate: Option<FrameRateChoice>,
    /// Where no clip covers the canvas: `#RRGGBB` or `#RRGGBBAA`; an unreadable
    /// colour keeps the current one.
    pub background_color: Option<String>,
}

/// Changes the frame rate or the background colour as one undo step:
/// `changeFrameRate`, `changeBackgroundColor`, or `changeProjectSettings` for
/// both; a change that leaves the settings as they are adds no step. A frame
/// rate chosen by the user ends the "Automatic" format (the first video would
/// otherwise replace it); a background colour does not.
///
/// # Errors
///
/// The engine's refusal.
pub fn set_project_settings(
    session: &mut EditSession,
    adopts_first_video_format: &mut bool,
    changes: &ProjectSettingsChanges,
) -> Result<EditOutcome, EditError> {
    let label = match (&changes.frame_rate, &changes.background_color) {
        (Some(_), None) => "changeFrameRate",
        (None, Some(_)) => "changeBackgroundColor",
        _ => "changeProjectSettings",
    };
    let current = *session.project().settings();
    let mut settings = current;
    if let Some(choice) = changes.frame_rate {
        settings.frame_rate = choice.frame_rate();
    }
    if let Some(color) = changes
        .background_color
        .as_deref()
        .and_then(|hex| Color::from_hex(hex).ok())
    {
        settings.background_color = color;
    }
    if settings != current {
        session.transaction(label, |transaction| {
            transaction.execute(ChangeProjectSettings::new(settings))?;
            Ok(())
        })?;
    }
    if changes.frame_rate.is_some() {
        *adopts_first_video_format = false;
    }
    Ok(EditOutcome::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::project::{Project, ProjectSettings};

    fn session() -> EditSession {
        EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap()
    }

    #[test]
    fn frame_rates_are_named_as_the_inspector_offers_them() {
        let choice: FrameRateChoice = serde_json::from_str("\"23.976\"").unwrap();
        assert_eq!(choice.frame_rate(), FrameRate::new(24_000, 1_001).unwrap());
        let choice: FrameRateChoice = serde_json::from_str("\"59.94\"").unwrap();
        assert_eq!(choice.frame_rate(), FrameRate::new(60_000, 1_001).unwrap());
        assert!(serde_json::from_str::<FrameRateChoice>("\"120\"").is_err());
    }

    #[test]
    fn a_frame_rate_change_is_one_step_and_ends_the_automatic_format() {
        let mut session = session();
        let mut adopts_first_video_format = true;
        set_project_settings(
            &mut session,
            &mut adopts_first_video_format,
            &ProjectSettingsChanges {
                frame_rate: Some(FrameRateChoice::Fps25),
                ..ProjectSettingsChanges::default()
            },
        )
        .unwrap();
        assert_eq!(session.project().settings().frame_rate, FrameRate::FPS_25);
        assert_eq!(session.next_undo_label(), Some("changeFrameRate"));
        assert!(!adopts_first_video_format);
        // The background colour stayed.
        assert_eq!(session.project().settings().background_color, Color::BLACK);
        session.undo().unwrap();
        assert_eq!(session.project().settings().frame_rate, FrameRate::FPS_30);
    }

    #[test]
    fn a_background_colour_keeps_the_rest_and_the_automatic_format() {
        let mut session = session();
        let mut adopts_first_video_format = true;
        set_project_settings(
            &mut session,
            &mut adopts_first_video_format,
            &ProjectSettingsChanges {
                background_color: Some("#FFFFFF".to_string()),
                ..ProjectSettingsChanges::default()
            },
        )
        .unwrap();
        let settings = session.project().settings();
        assert_eq!(settings.background_color, Color::WHITE);
        assert_eq!(settings.frame_rate, FrameRate::FPS_30);
        assert_eq!(session.next_undo_label(), Some("changeBackgroundColor"));
        assert!(adopts_first_video_format);
    }

    #[test]
    fn an_unreadable_colour_keeps_the_current_one() {
        let mut session = session();
        let mut adopts_first_video_format = false;
        set_project_settings(
            &mut session,
            &mut adopts_first_video_format,
            &ProjectSettingsChanges {
                background_color: Some("not a colour".to_string()),
                ..ProjectSettingsChanges::default()
            },
        )
        .unwrap();
        assert_eq!(session.project().settings().background_color, Color::BLACK);
        assert!(!session.can_undo());
    }
}

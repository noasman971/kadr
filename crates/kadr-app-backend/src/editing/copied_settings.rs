//! One clip's colours, look or background given to the other clips of its track
//! at once: *On every clip* (decision record 0158).
//!
//! The others become **the same** as the clip for that setting, and for nothing
//! else: what it does not have, they lose. Their blurs, stabilisation, crop,
//! speed, keyframes and chroma key are their own, and never copied. Titles,
//! sounds and the clips of other tracks (a phone's overlays among them) do not
//! change.

use kadr_core::commands::{
    AddEffect, CreatedObjectsExt, RemoveEffect, SetClipBackgroundFill, SetEffectEnabled,
};
use kadr_core::compositing::BackgroundFill;
use kadr_core::effect::{Effect, EffectKind};
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::timeline::TrackKind;
use serde::{Deserialize, Serialize};

use super::clip_settings::find_clip;
use super::{EditNotice, EditOutcome};

/// The undo label of the step.
const COPY_SETTINGS_UNDO_LABEL: &str = "copySettingsToClips";

/// What is given to the other clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CopiedSetting {
    /// The colour adjustment, the sharpening and the vignette.
    Color,
    /// The colour look and its strength.
    Look,
    /// What fills the canvas behind the clip.
    Background,
}

impl CopiedSetting {
    /// Whether `kind` is one of the effects this setting is made of.
    fn is_made_of(self, kind: &EffectKind) -> bool {
        match self {
            Self::Color => matches!(
                kind,
                EffectKind::ColorAdjustment(_) | EffectKind::Sharpen(_) | EffectKind::Vignette(_)
            ),
            Self::Look => matches!(kind, EffectKind::ColorLut(_)),
            Self::Background => false,
        }
    }

    /// The effects of `effects` this setting is made of.
    fn effects_among(self, effects: &[Effect]) -> Vec<Effect> {
        effects
            .iter()
            .filter(|effect| self.is_made_of(&effect.kind))
            .cloned()
            .collect()
    }
}

/// Gives the other clips of `clip_id`'s track that show a video or a picture its
/// `setting`, as one undo step. The notice says how many there are, and how many
/// were not like it already: with none, nothing is recorded, and an Undo offered
/// with the notice would undo the user's step before.
///
/// # Errors
///
/// When the clip does not exist.
pub fn copy_settings_to_clips(
    session: &mut EditSession,
    clip_id: ClipId,
    setting: CopiedSetting,
) -> Result<EditOutcome, EditError> {
    session.transaction(COPY_SETTINGS_UNDO_LABEL, |transaction| {
        let other_clips = other_clips_with_a_picture(transaction.project(), clip_id)?;
        let (_, source) = find_clip(transaction.project(), clip_id)?;
        let background_fill = source.background_fill;
        let effects = setting.effects_among(&source.effects);
        let mut changed_clip_count = 0;
        for &other_clip in &other_clips {
            let is_changed = if setting == CopiedSetting::Background {
                give_background(transaction, other_clip, background_fill)?
            } else {
                give_effects(transaction, other_clip, setting, &effects)?
            };
            changed_clip_count += usize::from(is_changed);
        }
        Ok(EditOutcome {
            created_clip_ids: Vec::new(),
            notices: vec![EditNotice::SettingsCopied {
                setting,
                clip_count: other_clips.len(),
                changed_clip_count,
            }],
        })
    })
}

/// The clips of `clip_id`'s track other than itself that show a file's picture.
fn other_clips_with_a_picture(
    project: &Project,
    clip_id: ClipId,
) -> Result<Vec<ClipId>, EditError> {
    let (track, _) = find_clip(project, clip_id)?;
    if track.kind != TrackKind::Video {
        return Ok(Vec::new());
    }
    let shows_a_file = |clip: &&kadr_core::clip::Clip| {
        clip.media_asset_id()
            .and_then(|media_asset_id| project.media_asset(media_asset_id))
            .is_some_and(|media_asset| media_asset.description.has_picture())
    };
    Ok(track
        .clips()
        .iter()
        .filter(|clip| clip.id != clip_id)
        .filter(shows_a_file)
        .map(|clip| clip.id)
        .collect())
}

/// Fills the canvas behind the clip with `wanted`; answers whether that changed it.
fn give_background(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    wanted: Option<BackgroundFill>,
) -> Result<bool, EditError> {
    let (_, clip) = find_clip(transaction.project(), clip_id)?;
    if clip.background_fill == wanted {
        return Ok(false);
    }
    transaction.execute(SetClipBackgroundFill::new(clip_id, wanted))?;
    Ok(true)
}

/// Puts `wanted` in place of the clip's effects `setting` is made of; answers
/// whether that changed it.
fn give_effects(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    setting: CopiedSetting,
    wanted: &[Effect],
) -> Result<bool, EditError> {
    let (_, clip) = find_clip(transaction.project(), clip_id)?;
    let current = setting.effects_among(&clip.effects);
    let is_same = current.len() == wanted.len()
        && current
            .iter()
            .zip(wanted)
            .all(|(own, given)| own.kind == given.kind && own.is_enabled == given.is_enabled);
    if is_same {
        return Ok(false);
    }
    for effect in &current {
        transaction.execute(RemoveEffect::new(clip_id, effect.id))?;
    }
    for effect in wanted {
        let created = transaction.execute(AddEffect::new(clip_id, effect.kind.clone()))?;
        if !effect.is_enabled
            && let Some(added) = created.first_effect_id()
        {
            transaction.execute(SetEffectEnabled::new(clip_id, added, false))?;
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kadr_core::clip::Clip;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;

    use super::*;
    use crate::editing::{
        BackgroundFillChanges, BackgroundFillKindChoice, ColorChanges, EditRequest, LutChanges,
        MediaPlacement, TitleStyle, add_media, apply_edit_request, import_media_files,
    };

    fn picture(name: &str) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/pictures/{name}")),
            display_name: name.to_string(),
            kind: MediaKind::Image,
            duration: None,
            picture_size: Some(PictureSize {
                width_in_pixels: 4000,
                height_in_pixels: 3000,
            }),
            frame_rate: None,
            audio_format: None,
        }
    }

    fn ask(session: &mut EditSession, request: EditRequest) -> EditOutcome {
        apply_edit_request(session, &mut false, &request).unwrap()
    }

    /// Three pictures on one track, one on a track above, and a title.
    struct Arranged {
        session: EditSession,
        on_track: Vec<ClipId>,
        above: ClipId,
        title: ClipId,
    }

    fn project() -> Arranged {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let files = ["a.png", "b.png", "c.png", "d.png"].map(picture).to_vec();
        let media_ids = import_media_files(&mut session, files).unwrap();
        let on_track = media_ids[..3]
            .iter()
            .map(|&media_id| {
                ask(&mut session, EditRequest::AddMediaAtEnd { media_id }).created_clip_ids[0]
            })
            .collect();
        let on_a_new_track = MediaPlacement::At {
            track_id: None,
            start_ticks: 0,
        };
        let above = add_media(&mut session, &mut false, media_ids[3], on_a_new_track)
            .unwrap()
            .created_clip_ids[0];
        let title = EditRequest::AddTitle {
            start_ticks: 0,
            text: "Hello".to_string(),
            style: TitleStyle::Title,
        };
        let title = ask(&mut session, title).created_clip_ids[0];
        Arranged {
            session,
            on_track,
            above,
            title,
        }
    }

    fn clip(session: &EditSession, clip_id: ClipId) -> &Clip {
        session.project().timeline().find_clip(clip_id).unwrap().1
    }

    fn kinds(session: &EditSession, clip_id: ClipId) -> Vec<&'static str> {
        clip(session, clip_id)
            .effects
            .iter()
            .map(|effect| effect.kind.display_name())
            .collect()
    }

    fn give_everything(session: &mut EditSession, clip_id: ClipId) {
        let changes = ColorChanges {
            exposure: Some(0.5),
            vignette: Some(0.3),
            ..ColorChanges::default()
        };
        ask(session, EditRequest::SetClipColor { clip_id, changes });
        let changes = LutChanges {
            file_path: Some("C:/looks/film.cube".into()),
            strength: Some(0.6),
        };
        ask(session, EditRequest::SetClipLut { clip_id, changes });
        let changes = BackgroundFillChanges {
            kind: Some(BackgroundFillKindChoice::Color),
            color: Some("#102030".to_string()),
            ..BackgroundFillChanges::default()
        };
        ask(
            session,
            EditRequest::SetClipBackgroundFill { clip_id, changes },
        );
    }

    #[test]
    fn each_setting_goes_alone_to_the_other_clips_of_the_track_in_one_step() {
        let Arranged {
            mut session,
            on_track,
            above,
            title,
        } = project();
        give_everything(&mut session, on_track[1]);
        let before = session.project().clone();
        let mut copy = |setting| {
            let request = EditRequest::CopySettingsToClips {
                clip_id: on_track[1],
                setting,
            };
            let outcome = ask(&mut session, request);
            assert_eq!(
                outcome.notices,
                [EditNotice::SettingsCopied {
                    setting,
                    clip_count: 2,
                    changed_clip_count: 2
                }]
            );
            assert_eq!(session.next_undo_label(), Some("copySettingsToClips"));
            for untouched in [on_track[1], above, title] {
                let was = before.timeline().find_clip(untouched).unwrap().1;
                assert_eq!(clip(&session, untouched), was);
            }
            let others = [on_track[0], on_track[2]];
            let seen = others.map(|other| {
                let background_fill = clip(&session, other).background_fill;
                (kinds(&session, other), background_fill)
            });
            assert_eq!(seen[0], seen[1]);
            session.undo().unwrap();
            assert_eq!(session.project(), &before, "one step");
            seen[0].clone()
        };

        let color = vec!["colour adjustment", "vignette"];
        assert_eq!(copy(CopiedSetting::Color), (color, None));
        let look = vec!["colour LUT"];
        assert_eq!(copy(CopiedSetting::Look), (look, None));
        let (effects, fill) = copy(CopiedSetting::Background);
        assert!(effects.is_empty());
        assert!(matches!(fill, Some(BackgroundFill::Color { .. })));
    }

    #[test]
    fn what_the_clip_does_not_have_the_others_lose() {
        let Arranged {
            mut session,
            on_track,
            ..
        } = project();
        give_everything(&mut session, on_track[1]);
        for setting in [
            CopiedSetting::Color,
            CopiedSetting::Look,
            CopiedSetting::Background,
        ] {
            let clip_id = on_track[0];
            ask(
                &mut session,
                EditRequest::CopySettingsToClips { clip_id, setting },
            );
        }
        assert!(kinds(&session, on_track[1]).is_empty());
        assert_eq!(clip(&session, on_track[1]).background_fill, None);
    }

    #[test]
    fn clips_already_like_this_one_are_said_and_leave_nothing_to_undo() {
        let Arranged {
            mut session,
            on_track,
            ..
        } = project();
        give_everything(&mut session, on_track[1]);
        for setting in [
            CopiedSetting::Color,
            CopiedSetting::Look,
            CopiedSetting::Background,
        ] {
            let clip_id = on_track[1];
            ask(
                &mut session,
                EditRequest::CopySettingsToClips { clip_id, setting },
            );
            let steps = session.undo_history_labels().len();
            let outcome = ask(
                &mut session,
                EditRequest::CopySettingsToClips { clip_id, setting },
            );
            assert_eq!(
                outcome.notices,
                [EditNotice::SettingsCopied {
                    setting,
                    clip_count: 2,
                    changed_clip_count: 0
                }]
            );
            assert_eq!(session.undo_history_labels().len(), steps, "{setting:?}");
        }
    }

    #[test]
    fn a_title_has_no_track_of_pictures_to_change() {
        let Arranged {
            mut session, title, ..
        } = project();
        let request = EditRequest::CopySettingsToClips {
            clip_id: title,
            setting: CopiedSetting::Color,
        };
        let outcome = ask(&mut session, request);
        assert_eq!(
            outcome.notices,
            [EditNotice::SettingsCopied {
                setting: CopiedSetting::Color,
                clip_count: 0,
                changed_clip_count: 0
            }]
        );
    }
}

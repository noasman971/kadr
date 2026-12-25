//! Kadr's own looks in the apps' picture tools (decision record 0158): the clip's
//! own frame with each of them, to choose from, and the one chosen put on the clip.
//!
//! A ready look is an ordinary colour LUT (`kadr_engine::built_in_looks`). Its file
//! goes into the app's looks folder the first time it is chosen, for other
//! programs and older versions: this one computes the look when the file is gone.

use std::path::Path;

use kadr_core::effect::{ColorLut, EffectKind};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::built_in_looks::ReadyLook;
use kadr_engine::look_tiles::look_tiles_of_clip;
use kadr_engine::proxies::ReadyProxies;
use kadr_media::MediaBackend;

use crate::binary_messages::encode_rgba_picture;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::{EditOutcome, EditRequest, LutChanges, apply_edit_request};

/// The folder of the desktop app's looks, in its configuration folder (the phone
/// keeps its own beside its media).
pub const LOOKS_FOLDER_NAME: &str = "looks";

/// The strength a LUT chosen from a file starts with.
const STRENGTH_OF_A_NEW_FILE: f32 = 1.0;

/// The frame clip `clip_id` shows at `time_ticks`, plain and then with each look of
/// [`ReadyLook::ALL`]: one message, each picture as [`encode_rgba_picture`] writes it.
/// A video with a proxy in `proxies` is read from it, as the preview does.
///
/// # Errors
///
/// When the clip does not exist or shows no picture, or its file cannot be read.
pub fn draw_look_tiles(
    project: &Project,
    backend: &dyn MediaBackend,
    proxies: &ReadyProxies,
    clip_id: ClipId,
    time_ticks: u64,
) -> CommandResult<Vec<u8>> {
    let moment = Timestamp::from_ticks(time_ticks);
    let tiles = look_tiles_of_clip(project, backend, proxies, clip_id, moment)
        .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error))?;
    Ok(tiles
        .iter()
        .flat_map(|tile| encode_rgba_picture(tile.width(), tile.height(), tile.as_raw()))
        .collect())
}

/// The look a front end names.
///
/// # Errors
///
/// When Kadr has no look of that name.
pub fn ready_look_named(id: &str) -> CommandResult<ReadyLook> {
    ReadyLook::with_id(id).ok_or_else(|| {
        CommandError::new(
            ErrorCode::LutUnreadable,
            format!("Kadr has no look called {id}"),
        )
    })
}

/// Gives clip `clip_id` the look `look`, its file in `looks_folder`, as one undo step.
/// It starts at its own strength, unless the user had set one for the look before it:
/// that one stays.
///
/// # Errors
///
/// When the clip does not exist or shows no picture.
pub fn give_ready_look(
    session: &mut EditSession,
    clip_id: ClipId,
    look: ReadyLook,
    looks_folder: &Path,
) -> Result<EditOutcome, EditError> {
    let strength_set = color_lut_of(session.project(), clip_id)
        .filter(|current| {
            let starting_strength = ReadyLook::of_file(&current.file_path)
                .map_or(STRENGTH_OF_A_NEW_FILE, ReadyLook::default_strength);
            current.strength_fraction != starting_strength
        })
        .map(|current| current.strength_fraction);
    let request = EditRequest::SetClipLut {
        clip_id,
        changes: LutChanges {
            file_path: Some(looks_folder.join(look.file_name())),
            strength: Some(strength_set.unwrap_or_else(|| look.default_strength())),
        },
    };
    apply_edit_request(session, &mut false, &request)
}

/// Writes the look's file into `looks_folder`, if it is not there yet. A disk that
/// refuses it stops nothing: the look is computed from its name.
pub fn keep_look_file(look: ReadyLook, looks_folder: &Path) {
    let _ = look.write_cube_file(looks_folder);
}

fn color_lut_of(project: &Project, clip_id: ClipId) -> Option<&ColorLut> {
    let (_, clip) = project.timeline().find_clip(clip_id)?;
    clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::ColorLut(color_lut) => Some(color_lut),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_engine::look_tiles::LOOK_TILE_COUNT;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaError, VideoFrame,
        VideoFrameSource,
    };

    use super::*;
    use crate::editing::import_media_files;

    /// Files of one flat colour.
    struct FlatPictures;

    impl VideoFrameSource for FlatPictures {
        fn frame_at(&mut self, _: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
            let color = image::Rgba([200, 120, 60, 255]);
            let picture = image::RgbaImage::from_pixel(400, 300, color);
            Ok(Arc::new(VideoFrame::Rgba(picture)))
        }
    }

    impl MediaBackend for FlatPictures {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("the files are described by hand")
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            Ok(Box::new(Self))
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("no sound is asked for")
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is written")
        }
    }

    /// A project showing one picture.
    fn session_with_a_picture() -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let picture = MediaAssetDescription {
            file_path: PathBuf::from("C:/pictures/a.png"),
            display_name: "a.png".to_string(),
            kind: MediaKind::Image,
            duration: None,
            picture_size: Some(PictureSize {
                width_in_pixels: 400,
                height_in_pixels: 300,
            }),
            frame_rate: None,
            audio_format: None,
        };
        let media_id = import_media_files(&mut session, vec![picture]).unwrap()[0];
        let outcome = apply_edit_request(
            &mut session,
            &mut false,
            &EditRequest::AddMediaAtEnd { media_id },
        );
        (session, outcome.unwrap().created_clip_ids[0])
    }

    fn change_lut(session: &mut EditSession, clip_id: ClipId, changes: LutChanges) {
        let request = EditRequest::SetClipLut { clip_id, changes };
        apply_edit_request(session, &mut false, &request).unwrap();
    }

    #[test]
    fn a_look_starts_at_its_own_strength_and_keeps_one_set_by_hand() {
        let (mut session, clip_id) = session_with_a_picture();
        let folder = Path::new("C:/Kadr/looks");
        let steps_before = session.undo_history_labels().len();
        let strength_after = |session: &mut EditSession, look: ReadyLook| {
            give_ready_look(session, clip_id, look, folder).unwrap();
            let color_lut = color_lut_of(session.project(), clip_id).unwrap();
            assert_eq!(ReadyLook::of_file(&color_lut.file_path), Some(look));
            color_lut.strength_fraction
        };
        // Never touched by hand: each look brings its own.
        assert_eq!(strength_after(&mut session, ReadyLook::Night), 0.7);
        assert_eq!(session.undo_history_labels().len(), steps_before + 1);
        assert_eq!(session.next_undo_label(), Some("chooseLut"));
        assert_eq!(strength_after(&mut session, ReadyLook::BlackAndWhite), 1.0);
        assert_eq!(strength_after(&mut session, ReadyLook::Night), 0.7);
        change_lut(
            &mut session,
            clip_id,
            LutChanges {
                strength: Some(0.4),
                ..LutChanges::default()
            },
        );
        assert_eq!(strength_after(&mut session, ReadyLook::BlackAndWhite), 0.4);

        // After a file of the user's, at its full strength.
        change_lut(
            &mut session,
            clip_id,
            LutChanges {
                file_path: Some("C:/mine/teal.cube".into()),
                strength: Some(1.0),
            },
        );
        assert_eq!(strength_after(&mut session, ReadyLook::Forest), 0.7);
    }

    #[test]
    fn thirteen_tiles_come_in_one_message() {
        let (session, clip_id) = session_with_a_picture();
        let draw = |clip_id| {
            let proxies = ReadyProxies::new();
            draw_look_tiles(session.project(), &FlatPictures, &proxies, clip_id, 0)
        };
        let message = draw(clip_id).unwrap();
        // 400 × 300 shrunk to 240 × 180, with its size before each.
        assert_eq!(message.len(), LOOK_TILE_COUNT * (8 + 240 * 180 * 4));
        assert_eq!(
            message[8..12],
            [200, 120, 60, 255],
            "the plain picture first"
        );

        assert!(draw(ClipId::from_raw(99)).is_err());
    }

    /// `readyLooks.ts` names the looks for both apps' front ends, in this order.
    #[test]
    fn the_front_ends_list_the_same_looks() {
        let listed = include_str!("../../../apps/desktop/src/lib/color/readyLooks.ts");
        let start = listed.find("READY_LOOKS = [").expect("the list of looks");
        let end = start + listed[start..].find(']').expect("its end");
        let found: Vec<&str> = listed[start..end].split('"').skip(1).step_by(2).collect();
        let expected: Vec<&str> = ReadyLook::ALL.iter().map(|look| look.id()).collect();
        assert_eq!(found, expected);
        assert!(ready_look_named("night").is_ok() && ready_look_named("day").is_err());
    }
}

//! The picture tool's commands (phase 9n, decision record 0153): steadying a
//! clip in the background, giving it a colour look (one of Kadr's own, decision
//! record 0158, or a `.cube` file chosen with the system's file picker), and
//! replacing its video with one from the photo picker. Everything else the tool changes (colour, crop, position,
//! mirror, background, chroma key, blend mode) is an edit request.
//!
//! The stabilisation is the desktop's work (`kadr_app_backend::stabilization_job`
//! and `stabilization_results`): one analysis at a time on its own thread, its
//! result added as one undo step only to the opening it started on, and only
//! while the clip still shows what was analysed. Opening, creating or closing
//! a project stops it (`MobileState::replace_project`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::editing::{EditOutcome, EditRequest, EditResponse, LutChanges};
use kadr_app_backend::open_project::OpenProject;
use kadr_app_backend::ready_looks::{
    draw_look_tiles, give_ready_look, keep_look_file, ready_look_named,
};
use kadr_app_backend::stabilization_job::StabilizationEvent;
use kadr_app_backend::stabilization_results::{add_stabilization_result, prepare_stabilization};
use kadr_core::commands::{CreatedObjectsExt, ImportMedia, MediaReplacement, ReplaceClipMedia};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::{MediaAssetDescription, MediaKind};
use kadr_core::time::Timestamp;
use kadr_engine::color_grading::load_color_lookup_table;
use kadr_engine::still_frames::clip_color_around;
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Manager, Runtime, State};

use crate::app_state::MobileState;
use crate::media_picker::PickedKind;

/// The folder of the app's colour looks, beside its media.
pub const LOOKS_FOLDER_NAME: &str = "Looks";
/// A colour look's extension.
const LOOK_EXTENSION: &str = "cube";
/// The undo label of a clip given another video.
const REPLACE_CLIP_MEDIA_UNDO_LABEL: &str = "replaceClipMedia";

/// Starts measuring the camera's motion through clip `clip_id` (plus a second
/// on each side, when the file has it). When it ends, the stabilisation is
/// added to the clip, or the clip's existing one replaced, as one undo step;
/// progress and the result come through `on_event`. It starts only on the
/// project of `opening_identity`, the view the tap was made on.
#[tauri::command]
pub async fn start_clip_stabilization<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    clip_id: ClipId,
    opening_identity: Option<u64>,
    on_event: Channel<StabilizationEvent>,
) -> CommandResult<()> {
    let prepared = state.editor.with_open_project(|open_project| {
        let (project, project_identity) =
            open_project.snapshot_of_shown_opening(opening_identity)?;
        prepare_stabilization(&project, project_identity, clip_id)
    })?;
    let backend = Arc::clone(&state.backend);
    let request = prepared.request.clone();
    state.stabilization.start(
        backend,
        request,
        move |event| {
            // The sheet may have closed meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        },
        move |report| {
            let state = app.state::<MobileState>();
            let mut open_project = state.editor.lock();
            let event = add_stabilization_result(open_project.as_mut(), &prepared, &report)
                .unwrap_or_else(StabilizationEvent::failed);
            if let (StabilizationEvent::Finished { .. }, Some(open_project)) =
                (&event, open_project.as_ref())
            {
                // The preview steadies the clip from now on.
                state
                    .engine
                    .show_project(Some(open_project.snapshot()), false);
            }
            event
        },
    )
}

/// Stops the running stabilisation, if any; nothing is added.
#[tauri::command]
pub async fn cancel_clip_stabilization(state: State<'_, MobileState>) -> CommandResult<()> {
    state.stabilization.cancel();
    Ok(())
}

/// The colour of clip `clip_id`'s own picture around (`source_x`, `source_y`),
/// in its source pixels, at `time_ticks` (5 × 5 pixels, before any key):
/// what the chroma key's eyedropper takes, `#RRGGBB`.
#[tauri::command]
pub async fn pick_clip_color(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    time_ticks: u64,
    source_x: f32,
    source_y: f32,
) -> CommandResult<String> {
    let project = state
        .editor
        .with_open_project(|open_project| Ok(open_project.snapshot()))?;
    let backend = Arc::clone(&state.backend);
    run_blocking(move || {
        clip_color_around(
            &project,
            backend.as_ref(),
            clip_id,
            Timestamp::from_ticks(time_ticks),
            (source_x, source_y),
        )
        .map(|color| format!("#{:02X}{:02X}{:02X}", color.red, color.green, color.blue))
        .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error))
    })
    .await
}

/// Opens the system's file picker and copies the chosen `.cube` file into the
/// app's looks folder (Android): answers its name there, which
/// [`choose_clip_lut_file`] takes, or `None` when the user closed the picker.
/// Changes no project, so edits go on while the picker is open. A file that is not
/// a colour look is refused, and its copy deleted. Refused with `superseded` when
/// the project was left before the copy was done: the page says that the look was
/// not added.
#[tauri::command]
pub async fn pick_look_file<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
) -> CommandResult<Option<String>> {
    let looks_folder = state.folders.root().join(LOOKS_FOLDER_NAME);
    run_blocking(move || {
        crate::media_picker::pick_file(&app, &looks_folder)?
            .map(|copy| name_of_copied_look(&copy))
            .transpose()
    })
    .await
}

/// Gives clip `clip_id` the colour look of the `.cube` file `file_name` of the
/// app's looks folder, as one undo step: the clip's look takes this file and keeps
/// its strength, or a look is added at full strength. Only in the project of
/// `opening_identity`.
#[tauri::command]
pub async fn choose_clip_lut_file(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    file_name: String,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    let looks_folder = state.folders.root().join(LOOKS_FOLDER_NAME);
    let file_path = run_blocking(move || {
        let file_path = look_file_in(&looks_folder, &file_name)?;
        check_look(&file_path)?;
        Ok(file_path)
    })
    .await?;
    let request = EditRequest::SetClipLut {
        clip_id,
        changes: LutChanges {
            file_path: Some(file_path),
            strength: None,
        },
    };
    edit_and_show(&state, opening_identity, |session, adopts_format| {
        kadr_app_backend::editing::apply_edit_request(session, adopts_format, &request)
    })
}

/// The clip's own frame at `time_ticks`, plain and with each of Kadr's looks, to
/// choose from: one binary message (`kadr_app_backend::ready_looks`). Refused when
/// another project was opened since the view the page shows.
#[tauri::command]
pub async fn get_look_tiles(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    time_ticks: u64,
    opening_identity: Option<u64>,
) -> CommandResult<Response> {
    let (project, _) = state.editor.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let backend = Arc::clone(&state.backend);
    let proxies = state.proxies.ready_proxies();
    run_blocking(move || draw_look_tiles(&project, backend.as_ref(), &proxies, clip_id, time_ticks))
        .await
        .map(Response::new)
}

/// Gives the clip one of Kadr's own looks as one undo step, writing its file beside
/// the looks the user chose the first time. Only in the project of
/// `opening_identity`.
#[tauri::command]
pub async fn choose_ready_look(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    look_id: String,
    opening_identity: Option<u64>,
) -> CommandResult<EditResponse> {
    let look = ready_look_named(&look_id)?;
    let looks_folder = state.folders.root().join(LOOKS_FOLDER_NAME);
    let folder = looks_folder.clone();
    run_blocking(move || {
        keep_look_file(look, &folder);
        Ok(())
    })
    .await?;
    edit_and_show(&state, opening_identity, |session, _| {
        give_ready_look(session, clip_id, look, &looks_folder)
    })
}

/// Replaces the video clip `clip_id` shows with another, as one undo step:
/// `media_file_name` of the app's media folder when given (the computer,
/// scripts), otherwise one chosen with the photo picker (copied into the media
/// folder first). The clip keeps its place, length when the new video is long
/// enough, colour and picture settings; its blurs and stabilisation, measured
/// on the old pictures, are removed, and the answer's notice says so. Answers
/// `None` when the user closed the picker. Only in the project of
/// `opening_identity`.
#[tauri::command]
pub async fn replace_clip_video<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    clip_id: ClipId,
    media_file_name: Option<String>,
    opening_identity: Option<u64>,
) -> CommandResult<Option<EditResponse>> {
    state
        .editor
        .with_open_project(|open_project| open_project.check_shown_opening(opening_identity))?;
    let video_path = match media_file_name {
        Some(name) => Some(state.folders.media_video_path(&name)?),
        None => {
            let media_folder = state.folders.media_folder();
            run_blocking(move || {
                crate::media_picker::pick_media(&app, &media_folder, PickedKind::Video)
            })
            .await?
        }
    };
    let Some(video_path) = video_path else {
        return Ok(None);
    };
    let backend = Arc::clone(&state.backend);
    let shown_video = video_path.clone();
    let description = run_blocking(move || {
        let description = backend.probe(&video_path).map_err(|error| {
            CommandError::new(ErrorCode::MediaUnreadable, error).about_file(&video_path)
        })?;
        if description.kind != MediaKind::Video || description.picture_size.is_none() {
            return Err(CommandError::new(
                ErrorCode::MediaUnreadable,
                format!("{} has no pictures to show", video_path.display()),
            )
            .about_file(&video_path));
        }
        Ok(description)
    })
    .await?;
    edit_and_show(&state, opening_identity, |session, _| {
        let outcome = import_and_replace_clip_media(session, clip_id, description)?;
        // Now, while no other project can take this one's place.
        state.proxies.make_proxies_of_too(&[shown_video]);
        Ok(outcome)
    })
    .map(Some)
}

/// Imports `description` (unless the project has its file already) and makes
/// clip `clip_id` show it, as one undo step.
///
/// # Errors
///
/// The engine's refusal (the clip is not a media clip, the media's kind does
/// not fit its track); nothing changes then.
pub fn import_and_replace_clip_media(
    session: &mut EditSession,
    clip_id: ClipId,
    description: MediaAssetDescription,
) -> Result<EditOutcome, EditError> {
    session.transaction(REPLACE_CLIP_MEDIA_UNDO_LABEL, |transaction| {
        let existing = transaction
            .project()
            .media_assets()
            .iter()
            .find(|media_asset| media_asset.description.file_path == description.file_path)
            .map(|media_asset| media_asset.id);
        let media_id = match existing {
            Some(media_id) => media_id,
            None => transaction
                .execute(ImportMedia::new(description))?
                .first_media_asset_id()
                .ok_or_else(|| EditError::InternalInconsistency {
                    details: "the imported video was not reported".to_string(),
                })?,
        };
        let replacement =
            MediaReplacement::plan(transaction.project(), clip_id, media_id, Timestamp::ZERO)?;
        transaction.execute(ReplaceClipMedia::new(clip_id, media_id))?;
        let removed_effect_count = replacement.removed_effects.len();
        let was_shortened = replacement.shortened_from.is_some();
        Ok(EditOutcome {
            created_clip_ids: Vec::new(),
            notices: if removed_effect_count > 0 || was_shortened {
                vec![kadr_app_backend::editing::EditNotice::MediaReplaced {
                    removed_effect_count,
                    was_shortened,
                }]
            } else {
                Vec::new()
            },
        })
    })
}

/// Applies `change` to the project of `opening_identity` and shows it on the
/// preview.
fn edit_and_show(
    state: &MobileState,
    opening_identity: Option<u64>,
    change: impl FnOnce(&mut EditSession, &mut bool) -> Result<EditOutcome, EditError>,
) -> CommandResult<EditResponse> {
    state
        .editor
        .with_open_project(|open_project: &mut OpenProject| {
            open_project.check_shown_opening(opening_identity)?;
            let outcome = open_project.edit(change)?;
            state
                .engine
                .show_project(Some(open_project.snapshot()), false);
            Ok(EditResponse {
                view: open_project.view(),
                outcome,
            })
        })
}

/// The look `file_name` of the looks folder: a plain name, of a file there.
fn look_file_in(folder: &Path, file_name: &str) -> CommandResult<PathBuf> {
    let is_plain_name = Path::new(file_name)
        .file_name()
        .is_some_and(|name| name == file_name);
    let path = folder.join(file_name);
    if !is_plain_name || !path.is_file() {
        return Err(CommandError::new(
            ErrorCode::LutUnreadable,
            format!("no look called {file_name} in the app's looks folder"),
        ));
    }
    Ok(path)
}

/// The name of `copy`, just copied into the looks folder; a file that is not a
/// colour look is deleted instead: nothing would ever use it.
fn name_of_copied_look(copy: &Path) -> CommandResult<String> {
    if let Err(refusal) = check_look(copy) {
        // At worst it stays there, unused.
        let _ = std::fs::remove_file(copy);
        return Err(refusal);
    }
    copy.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or_else(|| CommandError::internal("the copied look has no readable name"))
}

/// Refuses a file that is not a colour look Kadr can read (the picker shows every
/// file).
fn check_look(file_path: &Path) -> CommandResult<()> {
    let is_named_as_one = file_path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(LOOK_EXTENSION));
    let refusal = if is_named_as_one {
        match load_color_lookup_table(file_path) {
            Ok(_) => return Ok(()),
            Err(error) => CommandError::new(ErrorCode::LutUnreadable, error),
        }
    } else {
        CommandError::new(
            ErrorCode::LutUnreadable,
            "a colour look is a .cube file: this one is not",
        )
    };
    Err(refusal.about_file(file_path))
}

/// Runs `work` off the async threads.
async fn run_blocking<Output: Send + 'static>(
    work: impl FnOnce() -> CommandResult<Output> + Send + 'static,
) -> CommandResult<Output> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(CommandError::internal)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_app_backend::editing::{EditNotice, apply_edit_request, import_media_files};
    use kadr_core::media_asset::PictureSize;
    use kadr_core::project::{Project, ProjectSettings};
    use kadr_core::time::{FrameRate, TimeSpan};

    fn video(name: &str, seconds: u64) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/videos/{name}")),
            display_name: name.to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(seconds)),
            picture_size: Some(PictureSize {
                width_in_pixels: 1080,
                height_in_pixels: 1920,
            }),
            frame_rate: Some(FrameRate::FPS_30),
            audio_format: None,
        }
    }

    /// A project showing `a.mp4` (5 s) as its one clip.
    fn session_with_one_clip() -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_ids = import_media_files(&mut session, vec![video("a.mp4", 5)]).unwrap();
        let outcome = apply_edit_request(
            &mut session,
            &mut false,
            &EditRequest::AddMediaAtEnd {
                media_id: media_ids[0],
            },
        )
        .unwrap();
        (session, outcome.created_clip_ids[0])
    }

    fn media_of(session: &EditSession, clip_id: ClipId) -> Option<String> {
        let (_, clip) = session.project().require_clip(clip_id).ok()?;
        let media_id = clip.media_asset_id()?;
        let media = session.project().media_asset(media_id)?;
        Some(media.description.display_name.clone())
    }

    #[test]
    fn a_replaced_video_is_imported_and_shown_as_one_undo_step() {
        let (mut session, clip_id) = session_with_one_clip();
        let outcome =
            import_and_replace_clip_media(&mut session, clip_id, video("b.mp4", 2)).unwrap();
        assert_eq!(media_of(&session, clip_id).as_deref(), Some("b.mp4"));
        assert_eq!(session.project().media_assets().len(), 2);
        assert_eq!(
            outcome.notices,
            vec![EditNotice::MediaReplaced {
                removed_effect_count: 0,
                was_shortened: true,
            }]
        );
        assert_eq!(
            session.next_undo_label(),
            Some(REPLACE_CLIP_MEDIA_UNDO_LABEL)
        );
        session.undo().unwrap();
        assert_eq!(media_of(&session, clip_id).as_deref(), Some("a.mp4"));
        assert_eq!(session.project().media_assets().len(), 1);
    }

    #[test]
    fn a_video_already_imported_is_not_imported_again() {
        let (mut session, clip_id) = session_with_one_clip();
        import_media_files(&mut session, vec![video("b.mp4", 9)]).unwrap();
        let outcome =
            import_and_replace_clip_media(&mut session, clip_id, video("b.mp4", 9)).unwrap();
        assert_eq!(session.project().media_assets().len(), 2);
        assert!(outcome.notices.is_empty());
        assert_eq!(media_of(&session, clip_id).as_deref(), Some("b.mp4"));
    }

    #[test]
    fn only_a_plain_name_of_the_looks_folder_is_a_look() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("Warm.cube"), "LUT_3D_SIZE 2\n").unwrap();
        assert!(look_file_in(folder.path(), "Warm.cube").is_ok());
        assert!(look_file_in(folder.path(), "Cold.cube").is_err());
        assert!(look_file_in(folder.path(), "../Warm.cube").is_err());
    }

    #[test]
    fn a_picked_look_keeps_its_name_and_the_copy_of_another_file_is_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let identity = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let copied = |name: &str, content: &str| {
            let copy = folder.path().join(name);
            std::fs::write(&copy, content).unwrap();
            copy
        };
        let look = copied("Warm.CUBE", identity);
        assert_eq!(name_of_copied_look(&look).unwrap(), "Warm.CUBE");
        assert!(look.is_file());
        // Not named as a look, then named as one but unreadable.
        for (name, content) in [("Warm.png", identity), ("Broken.cube", "LUT_3D_SIZE 2\n")] {
            let copy = copied(name, content);
            let refusal = name_of_copied_look(&copy).unwrap_err();
            assert_eq!(refusal.code, ErrorCode::LutUnreadable);
            assert!(!copy.exists(), "{name} is of no use to the app");
        }
    }
}

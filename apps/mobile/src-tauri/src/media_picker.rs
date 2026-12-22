//! Files from the phone (decision records 0048 and 0141): the system's photo
//! picker for videos and photos, and its file picker for sounds (music) and
//! subtitle files,
//! opened by the app's own Kotlin plugin (`MediaPickerPlugin.kt`), which copies
//! the chosen file into the app's media folder and answers the copy's path.
//! Several videos and photos can be chosen at once, in the order the user taps
//! them (decision 0146); the copies are reported one by one.
//! A user who leaves stops the copies ([`stop_copies`]), and files chosen while
//! Android closed the app are said to be lost ([`take_lost_pick`]).
//! No permission is needed. On the computer there is no picker: the app offers
//! the videos of its media folder instead. The same plugin opens the system's
//! file picker for other files, such as a colour look (phase 9n), and tells how
//! much room is left where the app's folders are.

use std::path::{Path, PathBuf};

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use serde::{Deserialize, Serialize};
use tauri::plugin::{PluginApi, TauriPlugin};
use tauri::{AppHandle, Runtime};

/// The Kotlin plugin's package and class (registered in [`register`]).
#[cfg(target_os = "android")]
const PLUGIN_PACKAGE: &str = "org.kadr.mobile";
#[cfg(target_os = "android")]
const PLUGIN_CLASS: &str = "MediaPickerPlugin";
/// The plugin's name for Tauri.
pub const PLUGIN_NAME: &str = "media-picker";

/// What kind of file the user chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(target_os = "android", derive(Serialize))]
#[serde(rename_all = "camelCase")]
pub enum PickedKind {
    /// A video, in the photo picker (*Replace*).
    Video,
    /// A video or a photo, in the photo picker.
    Visual,
    /// A sound, in the file picker (*Music*).
    Sound,
    /// An `.srt` subtitle file, in the file picker (decision record 0143).
    Subtitles,
}

/// What the plugin is asked.
#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickVideoArguments<'folder> {
    destination_folder: &'folder str,
    kind: PickedKind,
}

/// How far the copies of the chosen files are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickProgress {
    /// Files copied so far (0: the user has just closed the picker).
    pub copied: u32,
    /// Files chosen.
    pub total: u32,
}

/// What `pickSeveral` is asked.
#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickSeveralArguments<'folder> {
    destination_folder: &'folder str,
    /// Hears a [`PickProgress`] when the picker closes, then after each copy.
    on_progress: tauri::ipc::Channel<PickProgress>,
}

/// What choosing several files gives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PickedFiles {
    /// The copies' names in the folder, in the order chosen; none when the
    /// user cancelled.
    pub names: Vec<String>,
    /// How many of the chosen files could not be copied.
    pub failed_count: u32,
}

/// What `pickFile` is asked.
#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickFileArguments<'folder> {
    destination_folder: &'folder str,
}

/// What it answers: the copy's path, none when the user cancelled.
#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct PickedVideo {
    #[serde(default)]
    path: Option<String>,
}

/// The code the plugin refuses a call with once its copies were stopped.
#[cfg(target_os = "android")]
const COPY_STOPPED_CODE: &str = "copyStopped";

/// What `takeLostPick` answers.
#[cfg(target_os = "android")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LostPick {
    is_lost: bool,
}

/// How long the free space is waited for.
#[cfg(target_os = "android")]
const LONGEST_FREE_SPACE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// What `freeSpace` is asked: a folder that exists.
#[cfg(target_os = "android")]
#[derive(Serialize)]
struct FreeSpaceArguments<'folder> {
    folder: &'folder str,
}

/// What it answers.
#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct FreeSpace {
    bytes: u64,
}

/// The app's plugin, which registers the Kotlin side on Android.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new(PLUGIN_NAME)
        .setup(register_picker)
        .build()
}

/// What a plugin's set-up answers.
type SetupResult = Result<(), Box<dyn std::error::Error>>;

#[cfg(target_os = "android")]
fn register_picker<R: Runtime>(app: &AppHandle<R>, api: PluginApi<R, ()>) -> SetupResult {
    use tauri::Manager;
    let handle = api.register_android_plugin(PLUGIN_PACKAGE, PLUGIN_CLASS)?;
    app.manage(MediaPicker(handle));
    Ok(())
}

/// Elsewhere there is no photo picker to register.
#[cfg(not(target_os = "android"))]
#[allow(clippy::unnecessary_wraps)] // The plugin's set-up has this signature.
fn register_picker<R: Runtime>(_app: &AppHandle<R>, _api: PluginApi<R, ()>) -> SetupResult {
    Ok(())
}

/// The registered Kotlin plugin.
#[cfg(target_os = "android")]
struct MediaPicker<R: Runtime>(tauri::plugin::PluginHandle<R>);

#[cfg(target_os = "android")]
fn registered_picker<R: Runtime>(
    app: &AppHandle<R>,
) -> CommandResult<tauri::State<'_, MediaPicker<R>>> {
    use tauri::Manager;
    app.try_state::<MediaPicker<R>>()
        .ok_or_else(|| CommandError::internal("the photo picker plugin is not registered"))
}

/// The error of a refused pick: `code`, or [`ErrorCode::Superseded`] when its
/// copies were stopped ([`stop_copies`]), which is no failure.
#[cfg(target_os = "android")]
fn refused_pick(error: tauri::plugin::mobile::PluginInvokeError, code: ErrorCode) -> CommandError {
    use tauri::plugin::mobile::PluginInvokeError;
    match &error {
        PluginInvokeError::InvokeRejected(refusal)
            if refusal.code.as_deref() == Some(COPY_STOPPED_CODE) =>
        {
            CommandError::new(ErrorCode::Superseded, error)
        }
        _ => CommandError::new(code, error),
    }
}

/// What `picked` answers, `None` as when the user closed the picker once its
/// copies were stopped: for a change of a project that is being left, where
/// nobody waits for an explanation.
///
/// # Errors
///
/// `picked`'s own error, when the copy failed.
pub fn nothing_once_stopped<Picked>(
    picked: CommandResult<Option<Picked>>,
) -> CommandResult<Option<Picked>> {
    match picked {
        Err(error) if error.code == ErrorCode::Superseded => Ok(None),
        picked => picked,
    }
}

/// Stops the copies of the files chosen, for a project the user left: what is
/// copied already is deleted, and the call that waits for them fails with
/// [`ErrorCode::Superseded`]. Nothing happens when none is under way, nor on the
/// computer. Blocks: call it from a blocking task.
///
/// # Errors
///
/// When the plugin cannot be reached.
pub fn stop_copies<R: Runtime>(app: &AppHandle<R>) -> CommandResult<()> {
    #[cfg(target_os = "android")]
    {
        let _: serde::de::IgnoredAny = registered_picker(app)?
            .0
            .run_mobile_plugin("stopCopies", ())
            .map_err(CommandError::internal)?;
    }
    #[cfg(not(target_os = "android"))]
    let _ = app;
    Ok(())
}

/// Whether files were being chosen or copied for a page that is gone, since
/// Android closed Kadr or made its page again meanwhile: they reached no
/// project. Said once; copies still under way stop. Blocks: call it from a
/// blocking task.
pub fn take_lost_pick<R: Runtime>(app: &AppHandle<R>) -> bool {
    #[cfg(target_os = "android")]
    {
        registered_picker(app).is_ok_and(|picker| {
            picker
                .0
                .run_mobile_plugin::<LostPick>("takeLostPick", ())
                .is_ok_and(|pick| pick.is_lost)
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        false
    }
}

/// Opens the photo picker, where several videos and photos can be chosen, and
/// waits for them to be copied into `media_folder`; answers the copies in the
/// order the user chose them, none when they cancelled. `on_progress` hears
/// when the picker closes with files chosen, then each copy made. Blocks: call
/// it from a blocking task.
///
/// # Errors
///
/// When the picker cannot open or no file could be copied, on platforms without
/// a photo picker, and with [`ErrorCode::Superseded`] once [`stop_copies`] gave
/// the copies up.
pub fn pick_several<R: Runtime>(
    app: &AppHandle<R>,
    media_folder: &Path,
    on_progress: impl Fn(PickProgress) + Send + Sync + 'static,
) -> CommandResult<PickedFiles> {
    #[cfg(target_os = "android")]
    {
        let folder = media_folder.to_string_lossy();
        registered_picker(app)?
            .0
            .run_mobile_plugin(
                "pickSeveral",
                PickSeveralArguments {
                    destination_folder: &folder,
                    on_progress: tauri::ipc::Channel::new(move |body| {
                        if let Ok(progress) = body.deserialize::<PickProgress>() {
                            on_progress(progress);
                        }
                        Ok(())
                    }),
                },
            )
            .map_err(|error| refused_pick(error, ErrorCode::MediaUnreadable))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, media_folder, on_progress);
        Err(CommandError::new(
            ErrorCode::MediaUnreadable,
            "this platform has no photo picker: put videos in the app's media folder",
        ))
    }
}

/// Opens the picker for `kind` and waits for the chosen file to be copied into
/// `media_folder`; answers the copy's path, `None` when the user cancelled.
/// Blocks: call it from a blocking task.
///
/// # Errors
///
/// When the picker cannot open or the copy fails, on platforms without a picker,
/// and with [`ErrorCode::Superseded`] once [`stop_copies`] gave the copy up.
pub fn pick_media<R: Runtime>(
    app: &AppHandle<R>,
    media_folder: &Path,
    kind: PickedKind,
) -> CommandResult<Option<PathBuf>> {
    #[cfg(target_os = "android")]
    {
        let folder = media_folder.to_string_lossy();
        let picked: PickedVideo = registered_picker(app)?
            .0
            .run_mobile_plugin(
                "pickVideo",
                PickVideoArguments {
                    destination_folder: &folder,
                    kind,
                },
            )
            .map_err(|error| refused_pick(error, ErrorCode::MediaUnreadable))?;
        Ok(picked.path.map(PathBuf::from))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, media_folder, kind);
        Err(CommandError::new(
            ErrorCode::MediaUnreadable,
            "this platform has no photo picker: put videos in the app's media folder",
        ))
    }
}

/// The bytes the app can still write on the storage `folder` is on; `None` when
/// the phone does not say in time, and on the computer, where nobody asks.
/// Blocks for a moment: call it off the interface's thread, which answers.
pub fn free_space_in<R: Runtime>(app: &AppHandle<R>, folder: &Path) -> Option<u64> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let app = app.clone();
        let folder = folder.to_string_lossy().into_owned();
        let (answer, free_space) = std::sync::mpsc::channel();
        tauri::async_runtime::spawn(async move {
            let Some(picker) = app.try_state::<MediaPicker<R>>() else {
                return;
            };
            let read = picker
                .0
                .run_mobile_plugin_async::<FreeSpace>(
                    "freeSpace",
                    FreeSpaceArguments { folder: &folder },
                )
                .await;
            let _ = answer.send(read);
        });
        // No answer ever comes once the activity is gone: whoever waits for the
        // caller's thread to end must not wait for it.
        let read = free_space.recv_timeout(LONGEST_FREE_SPACE_WAIT).ok()?;
        read.ok().map(|free_space| free_space.bytes)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, folder);
        None
    }
}

/// Opens the system's file picker (any file) and waits for the chosen file to
/// be copied into `folder`; answers the copy's path, `None` when the user
/// cancelled. Blocks: call it from a blocking task.
///
/// # Errors
///
/// When the picker cannot open or the copy fails, on platforms without a file
/// picker, and with [`ErrorCode::Superseded`] once [`stop_copies`] gave the copy
/// up.
pub fn pick_file<R: Runtime>(app: &AppHandle<R>, folder: &Path) -> CommandResult<Option<PathBuf>> {
    #[cfg(target_os = "android")]
    {
        let destination = folder.to_string_lossy();
        let picked: PickedVideo = registered_picker(app)?
            .0
            .run_mobile_plugin(
                "pickFile",
                PickFileArguments {
                    destination_folder: &destination,
                },
            )
            .map_err(|error| refused_pick(error, ErrorCode::LutUnreadable))?;
        Ok(picked.path.map(PathBuf::from))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, folder);
        Err(CommandError::new(
            ErrorCode::LutUnreadable,
            "this platform has no file picker: put the file in the app's folder",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_given_up_is_a_picker_closed_and_a_failed_one_is_told() {
        assert_eq!(nothing_once_stopped(Ok(Some(3))).unwrap(), Some(3));
        let stopped = CommandError::new(ErrorCode::Superseded, "the copy was stopped");
        assert_eq!(nothing_once_stopped::<u32>(Err(stopped)).unwrap(), None);
        let failed = CommandError::new(ErrorCode::MediaUnreadable, "no space left");
        assert_eq!(
            nothing_once_stopped::<u32>(Err(failed)).unwrap_err().code,
            ErrorCode::MediaUnreadable
        );
    }
}

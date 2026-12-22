//! Files from the phone (decision records 0048 and 0141): the system's photo
//! picker for videos and photos, and its file picker for sounds (music) and
//! subtitle files,
//! opened by the app's own Kotlin plugin (`MediaPickerPlugin.kt`), which copies
//! the chosen file into the app's media folder and answers the copy's path.
//! No permission is needed. On the computer there is no picker: the app offers
//! the videos of its media folder instead. The same plugin opens the system's
//! file picker for other files, such as a colour look (phase 9n).

use std::path::{Path, PathBuf};

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use serde::Deserialize;
use tauri::plugin::{PluginApi, TauriPlugin};
use tauri::{AppHandle, Runtime};

#[cfg(target_os = "android")]
use serde::Serialize;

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
    /// A video, in the photo picker (a new project's).
    Video,
    /// A video or a photo, in the photo picker (*Add*).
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

/// Opens the photo picker and waits for the chosen video to be copied into
/// `media_folder`; answers the copy's path, `None` when the user cancelled.
/// Blocks: call it from a blocking task.
///
/// # Errors
///
/// When the picker cannot open or the copy fails, and on platforms without a
/// photo picker.
pub fn pick_video<R: Runtime>(
    app: &AppHandle<R>,
    media_folder: &Path,
) -> CommandResult<Option<PathBuf>> {
    pick_media(app, media_folder, PickedKind::Video)
}

/// Opens the picker for `kind` and waits for the chosen file to be copied into
/// `media_folder`; answers the copy's path, `None` when the user cancelled.
/// Blocks: call it from a blocking task.
///
/// # Errors
///
/// When the picker cannot open or the copy fails, and on platforms without a
/// picker.
pub fn pick_media<R: Runtime>(
    app: &AppHandle<R>,
    media_folder: &Path,
    kind: PickedKind,
) -> CommandResult<Option<PathBuf>> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let picker = app
            .try_state::<MediaPicker<R>>()
            .ok_or_else(|| CommandError::internal("the photo picker plugin is not registered"))?;
        let folder = media_folder.to_string_lossy();
        let picked: PickedVideo = picker
            .0
            .run_mobile_plugin(
                "pickVideo",
                PickVideoArguments {
                    destination_folder: &folder,
                    kind,
                },
            )
            .map_err(|error| CommandError::new(ErrorCode::MediaUnreadable, error))?;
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

/// Opens the system's file picker (any file) and waits for the chosen file to
/// be copied into `folder`; answers the copy's path, `None` when the user
/// cancelled. Blocks: call it from a blocking task.
///
/// # Errors
///
/// When the picker cannot open or the copy fails, and on platforms without a
/// file picker.
pub fn pick_file<R: Runtime>(app: &AppHandle<R>, folder: &Path) -> CommandResult<Option<PathBuf>> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let picker = app
            .try_state::<MediaPicker<R>>()
            .ok_or_else(|| CommandError::internal("the file picker plugin is not registered"))?;
        let destination = folder.to_string_lossy();
        let picked: PickedVideo = picker
            .0
            .run_mobile_plugin(
                "pickFile",
                PickFileArguments {
                    destination_folder: &destination,
                },
            )
            .map_err(|error| CommandError::new(ErrorCode::LutUnreadable, error))?;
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

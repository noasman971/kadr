//! Videos from the phone (decision record 0048): the system's photo picker,
//! opened by the app's own Kotlin plugin (`MediaPickerPlugin.kt`), which copies
//! the chosen video into the app's media folder and answers the copy's path.
//! No permission is needed. On the computer there is no picker: the app offers
//! the videos of its media folder instead.

use std::path::{Path, PathBuf};

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use tauri::{AppHandle, Runtime};

#[cfg(target_os = "android")]
use serde::{Deserialize, Serialize};

/// The Kotlin plugin's package and class (registered in [`register`]).
#[cfg(target_os = "android")]
const PLUGIN_PACKAGE: &str = "org.kadr.mobile";
#[cfg(target_os = "android")]
const PLUGIN_CLASS: &str = "MediaPickerPlugin";
/// The plugin's name for Tauri.
pub const PLUGIN_NAME: &str = "media-picker";

/// What the plugin is asked.
#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickVideoArguments<'folder> {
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
pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new(PLUGIN_NAME)
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let handle = _api.register_android_plugin(PLUGIN_PACKAGE, PLUGIN_CLASS)?;
                _app.manage(MediaPicker(handle));
            }
            Ok(())
        })
        .build()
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
                },
            )
            .map_err(|error| CommandError::new(ErrorCode::MediaUnreadable, error))?;
        Ok(picked.path.map(PathBuf::from))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, media_folder);
        Err(CommandError::new(
            ErrorCode::MediaUnreadable,
            "this platform has no photo picker: put videos in the app's media folder",
        ))
    }
}

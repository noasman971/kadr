//! Exports where the phone's user finds them (decision record 0049): the
//! gallery, and the system's share sheet, through the app's own Kotlin plugin
//! (`GalleryPlugin.kt`).
//!
//! From Android 10 on, a finished export is moved into the gallery's
//! `Movies/Kadr` folder, `Music/Kadr` for a sound exported alone (an MP3), or
//! `Pictures/Kadr` for a GIF or a still picture (decision record 0152)
//! (`MediaStore`: no permission is needed for the app's own files), and
//! deleted from the app's folder. On Android 9, writing there needs a storage
//! permission, asked for at the first export (decision record 0144): when the
//! user refuses it, the export stays in the app's folder and is shared from
//! there. On the computer there is no gallery and no share sheet: the export
//! stays in the app's folder.

use std::path::{Path, PathBuf};

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use serde::{Deserialize, Serialize};
use tauri::plugin::{PluginApi, TauriPlugin};
use tauri::{AppHandle, Runtime};

/// The Kotlin plugin's package and class (registered in [`plugin`]).
#[cfg(target_os = "android")]
const PLUGIN_PACKAGE: &str = "org.kadr.mobile";
#[cfg(target_os = "android")]
const PLUGIN_CLASS: &str = "GalleryPlugin";
/// The plugin's name for Tauri.
pub const PLUGIN_NAME: &str = "gallery";
/// How the gallery's videos are addressed: only such addresses are shared.
const GALLERY_ADDRESS_PREFIX: &str = "content://media/";

/// An export moved into the gallery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryVideo {
    /// The gallery's address of the video (`content://media/...`), which
    /// sharing it takes.
    pub uri: String,
    /// The gallery's folder, as the phone's file apps show it (`Movies/Kadr`,
    /// or `Music/Kadr` for a sound).
    pub folder: String,
    /// The video's name there: the gallery adds a number when it is taken.
    pub name: String,
}

/// What is shared: a video of the gallery, or one of the app's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedVideo {
    /// A video of the gallery, by its address.
    InGallery(String),
    /// A file of the app's folder (an export that stayed there).
    InAppFolder(PathBuf),
}

impl SharedVideo {
    /// The gallery's video `gallery_uri` when given, else the app's file
    /// `export_path`.
    ///
    /// # Errors
    ///
    /// When `gallery_uri` is not the address of a gallery video, or neither is
    /// given.
    pub fn chosen(
        gallery_uri: Option<String>,
        export_path: Option<PathBuf>,
    ) -> CommandResult<Self> {
        match (gallery_uri, export_path) {
            (Some(uri), _) if uri.starts_with(GALLERY_ADDRESS_PREFIX) => Ok(Self::InGallery(uri)),
            (Some(uri), _) => Err(CommandError::internal(format!(
                "{uri} is not the address of a video of the gallery"
            ))),
            (None, Some(path)) => Ok(Self::InAppFolder(path)),
            (None, None) => Err(CommandError::internal("there is no video to share")),
        }
    }
}

/// Whether Android 9's question about the storage permission may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionQuestion {
    /// The user has just exported: they expect it.
    Asked,
    /// Nobody waits for the export: it stays in the app's folder instead.
    LeftForLater,
}

/// What `publishVideo` is asked.
#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublishVideoArguments<'path> {
    file_path: &'path str,
    asks_permission: bool,
}

/// What it answers: the gallery's video, or nothing on Android 9 when the user
/// refused the storage permission: the export stays in the app's folder.
#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct PublishedVideo {
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

/// What `shareVideo` is asked.
#[cfg(target_os = "android")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareVideoArguments<'video> {
    gallery_uri: Option<&'video str>,
    file_path: Option<String>,
    chooser_title: &'video str,
}

/// The app's plugin, which registers the Kotlin side on Android.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new(PLUGIN_NAME)
        .setup(register_gallery)
        .build()
}

/// What a plugin's set-up answers.
type SetupResult = Result<(), Box<dyn std::error::Error>>;

#[cfg(target_os = "android")]
fn register_gallery<R: Runtime>(app: &AppHandle<R>, api: PluginApi<R, ()>) -> SetupResult {
    use tauri::Manager;
    let handle = api.register_android_plugin(PLUGIN_PACKAGE, PLUGIN_CLASS)?;
    app.manage(Gallery(handle));
    Ok(())
}

/// Elsewhere there is no gallery to register.
#[cfg(not(target_os = "android"))]
#[allow(clippy::unnecessary_wraps)] // The plugin's set-up has this signature.
fn register_gallery<R: Runtime>(_app: &AppHandle<R>, _api: PluginApi<R, ()>) -> SetupResult {
    Ok(())
}

/// The registered Kotlin plugin.
#[cfg(target_os = "android")]
struct Gallery<R: Runtime>(tauri::plugin::PluginHandle<R>);

/// Whether this platform has a gallery and a share sheet.
pub const fn has_gallery() -> bool {
    cfg!(target_os = "android")
}

/// Moves the finished export `export_path` into the gallery and answers where
/// it went; `None` when it stays in the app's folder (the computer, and Android
/// 9 without the storage permission). Blocks while the user answers Android 9's
/// question and while the video is copied: call it from a blocking task.
///
/// # Errors
///
/// When the gallery refuses the video or the copy fails: the export then
/// stays in the app's folder.
pub fn publish_video<R: Runtime>(
    app: &AppHandle<R>,
    export_path: &Path,
    permission_question: PermissionQuestion,
) -> CommandResult<Option<GalleryVideo>> {
    #[cfg(target_os = "android")]
    {
        let gallery = registered_gallery(app)?;
        let file_path = export_path.to_string_lossy();
        let published: PublishedVideo = gallery
            .0
            .run_mobile_plugin(
                "publishVideo",
                PublishVideoArguments {
                    file_path: &file_path,
                    asks_permission: permission_question == PermissionQuestion::Asked,
                },
            )
            .map_err(|error| {
                CommandError::new(ErrorCode::ExportFailed, error).about_file(export_path)
            })?;
        Ok(match (published.uri, published.folder, published.name) {
            (Some(uri), Some(folder), Some(name)) => Some(GalleryVideo { uri, folder, name }),
            _ => None,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (
            app,
            export_path,
            permission_question,
            ErrorCode::ExportFailed,
        );
        Ok(None)
    }
}

/// Opens the system's share sheet on `video`, titled `chooser_title`. Returns
/// once the sheet is open.
///
/// # Errors
///
/// When the sheet cannot open, and on platforms without one.
pub fn share_video<R: Runtime>(
    app: &AppHandle<R>,
    video: &SharedVideo,
    chooser_title: &str,
) -> CommandResult<()> {
    #[cfg(target_os = "android")]
    {
        let gallery = registered_gallery(app)?;
        let (gallery_uri, file_path) = match video {
            SharedVideo::InGallery(uri) => (Some(uri.as_str()), None),
            SharedVideo::InAppFolder(path) => (None, Some(path.to_string_lossy().into_owned())),
        };
        let _: serde::de::IgnoredAny = gallery
            .0
            .run_mobile_plugin(
                "shareVideo",
                ShareVideoArguments {
                    gallery_uri,
                    file_path,
                    chooser_title,
                },
            )
            .map_err(CommandError::internal)?;
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, video, chooser_title);
        Err(CommandError::internal(
            "this platform has no share sheet: the export is in the app's folder",
        ))
    }
}

#[cfg(target_os = "android")]
fn registered_gallery<R: Runtime>(
    app: &AppHandle<R>,
) -> CommandResult<tauri::State<'_, Gallery<R>>> {
    use tauri::Manager;
    app.try_state::<Gallery<R>>()
        .ok_or_else(|| CommandError::internal("the gallery plugin is not registered"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gallery_s_video_is_shared_before_the_app_s_file() {
        let path = PathBuf::from("Exports/Holidays.mp4");
        assert_eq!(
            SharedVideo::chosen(
                Some("content://media/external/video/media/42".to_string()),
                Some(path.clone())
            )
            .unwrap(),
            SharedVideo::InGallery("content://media/external/video/media/42".to_string())
        );
        assert_eq!(
            SharedVideo::chosen(None, Some(path.clone())).unwrap(),
            SharedVideo::InAppFolder(path)
        );
    }

    #[test]
    fn only_the_gallery_s_addresses_are_shared() {
        for uri in [
            "file:///sdcard/secret.mp4",
            "content://org.other.app.provider/video.mp4",
            "",
        ] {
            assert_eq!(
                SharedVideo::chosen(Some(uri.to_string()), None)
                    .unwrap_err()
                    .code,
                ErrorCode::Internal,
                "{uri}"
            );
        }
        assert!(SharedVideo::chosen(None, None).is_err());
    }
}

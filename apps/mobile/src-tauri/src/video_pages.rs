//! The pages of YouTube's videos, read by the app itself (decision record 0162):
//! Android runs no program that was downloaded, so yt-dlp, which the computer
//! uses, is not possible on a phone. The app's own Kotlin plugin
//! (`VideoPagePlugin.kt`) reads a page with the library NewPipeExtractor, and
//! this file gives what it answers to `kadr_sounds::VideoPages`, which chooses the
//! sound and receives it.
//!
//! On the computer, the same app uses yt-dlp, as the desktop does.

#[cfg(any(target_os = "android", test))]
use kadr_app_backend::video_sounds::VideoSoundError;
use tauri::Runtime;
use tauri::plugin::TauriPlugin;

/// The plugin's name for Tauri.
pub const PLUGIN_NAME: &str = "video-page";

/// The app's plugin, which registers the Kotlin side on Android.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    let plugin = tauri::plugin::Builder::new(PLUGIN_NAME);
    #[cfg(target_os = "android")]
    let plugin = plugin.setup(|app, api| {
        use tauri::Manager;
        let handle = api.register_android_plugin("org.kadr.mobile", "VideoPagePlugin")?;
        app.manage(on_phone::VideoPagePlugin(handle));
        Ok(())
    });
    plugin.build()
}

/// What a page refused with the plugin's `code` is for the user. The codes are
/// those of `VideoPageFailure.kt`.
#[cfg(any(target_os = "android", test))]
fn error_of_refused_page(code: Option<&str>, message: String) -> VideoSoundError {
    match code {
        Some("offline") => VideoSoundError::Offline(message),
        Some("busy") => VideoSoundError::Busy(message),
        Some("live") => VideoSoundError::Live,
        Some("unavailable") => VideoSoundError::Unavailable(message),
        _ => VideoSoundError::NotUnderstood(message),
    }
}

#[cfg(target_os = "android")]
pub use on_phone::PhoneVideoPages;

#[cfg(target_os = "android")]
mod on_phone {
    use std::sync::mpsc::Sender;

    use kadr_app_backend::video_sounds::{
        VIDEO_PAGE_USER_AGENT, VideoLink, VideoPage, VideoPageReader, VideoSoundError,
    };
    use serde::Serialize;
    use tauri::plugin::PluginHandle;
    use tauri::plugin::mobile::PluginInvokeError;
    use tauri::{AppHandle, Manager, Runtime};

    use super::error_of_refused_page;

    /// The registered Kotlin plugin.
    pub(super) struct VideoPagePlugin<R: Runtime>(pub(super) PluginHandle<R>);

    /// What `readPage` is asked.
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ReadPageArguments {
        page_url: String,
        /// How Kadr names itself to YouTube, as it does to the sound sites.
        user_agent: &'static str,
    }

    /// Reads the pages with the app's plugin.
    pub struct PhoneVideoPages<R: Runtime>(AppHandle<R>);

    impl<R: Runtime> PhoneVideoPages<R> {
        /// Reads them through the plugin registered in `app`.
        pub fn new(app: &AppHandle<R>) -> Self {
            Self(app.clone())
        }
    }

    impl<R: Runtime> VideoPageReader for PhoneVideoPages<R> {
        /// Answers from a task of its own: no answer ever comes once the
        /// activity is gone, and whoever waits gives up by itself.
        fn read_page(&self, link: &VideoLink, answer: Sender<Result<VideoPage, VideoSoundError>>) {
            let app = self.0.clone();
            let arguments = ReadPageArguments {
                page_url: link.page_url(),
                user_agent: VIDEO_PAGE_USER_AGENT,
            };
            tauri::async_runtime::spawn(async move {
                let Some(plugin) = app.try_state::<VideoPagePlugin<R>>() else {
                    return;
                };
                let page = plugin
                    .0
                    .run_mobile_plugin_async::<VideoPage>("readPage", arguments)
                    .await
                    .map_err(|error| match error {
                        PluginInvokeError::InvokeRejected(refusal) => error_of_refused_page(
                            refusal.code.as_deref(),
                            refusal.message.unwrap_or_default(),
                        ),
                        error => VideoSoundError::NotUnderstood(error.to_string()),
                    });
                // Nobody waits any more once the user stopped it.
                let _ = answer.send(page);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_of_the_plugin_is_said_for_what_it_is() {
        let error = |code| error_of_refused_page(code, "why".to_string());
        assert!(matches!(
            error(Some("offline")),
            VideoSoundError::Offline(_)
        ));
        assert!(matches!(error(Some("busy")), VideoSoundError::Busy(_)));
        assert!(matches!(error(Some("live")), VideoSoundError::Live));
        assert!(matches!(
            error(Some("unavailable")),
            VideoSoundError::Unavailable(_)
        ));
        for other in [Some("notUnderstood"), Some("somethingNew"), None] {
            assert!(matches!(error(other), VideoSoundError::NotUnderstood(_)));
        }
    }
}

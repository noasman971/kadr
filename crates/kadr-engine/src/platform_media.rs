//! The media backend of the platform this build of Kadr targets.
//!
//! Interfaces do not pick a media library themselves: they ask the engine for the
//! backend it was built with. Desktop builds use FFmpeg (feature `ffmpeg`, on by
//! default); Android builds are made with `--no-default-features --features
//! mediacodec` and use the phone's own codecs through MediaCodec. See
//! `docs/decisions/0040-media-backend-features.md` and `docs/android.md`.

use kadr_media::{MediaBackend, MediaError};

/// Creates the media backend this build of Kadr was made with.
///
/// # Errors
///
/// Fails when the backend cannot start (for example when the FFmpeg libraries
/// cannot be initialised), or when the engine was built without any media
/// backend for its platform.
pub fn create_platform_media_backend() -> Result<Box<dyn MediaBackend>, MediaError> {
    create_compiled_in_backend()
}

/// The MediaCodec backend: Android phones and the Android emulator.
#[cfg(all(feature = "mediacodec", target_os = "android"))]
fn create_compiled_in_backend() -> Result<Box<dyn MediaBackend>, MediaError> {
    Ok(Box::new(kadr_media::MediaCodecBackend::new()))
}

/// The FFmpeg backend: Windows, macOS and Linux.
#[cfg(all(
    feature = "ffmpeg",
    not(all(feature = "mediacodec", target_os = "android"))
))]
fn create_compiled_in_backend() -> Result<Box<dyn MediaBackend>, MediaError> {
    Ok(Box::new(kadr_media::FfmpegBackend::new()?))
}

/// No backend for this platform was compiled in (MediaCodec only exists on
/// Android): every media operation would fail, so say so at once.
#[cfg(not(any(feature = "ffmpeg", all(feature = "mediacodec", target_os = "android"))))]
fn create_compiled_in_backend() -> Result<Box<dyn MediaBackend>, MediaError> {
    Err(MediaError::InvalidRequest {
        reason: "this build of Kadr contains no media backend: build kadr-engine with \
                 the `ffmpeg` feature (desktop, on by default) or, for Android, with the \
                 `mediacodec` feature"
            .to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asking for a missing file shows that a real backend answered.
    #[cfg(any(feature = "ffmpeg", all(feature = "mediacodec", target_os = "android")))]
    #[test]
    fn builds_with_a_backend_for_their_platform_get_a_working_one() {
        let backend = create_platform_media_backend().unwrap();
        let missing_file = std::path::Path::new("no such file.mp4");

        let error = backend.probe(missing_file).unwrap_err();

        assert!(matches!(error, MediaError::CannotOpenFile { .. }));
    }

    #[cfg(not(any(feature = "ffmpeg", all(feature = "mediacodec", target_os = "android"))))]
    #[test]
    fn builds_without_backend_explain_which_feature_is_missing() {
        let Err(error) = create_platform_media_backend() else {
            panic!("a build without media backend must not return one");
        };

        let message = error.to_string();
        assert!(message.contains("kadr-engine with the `ffmpeg` feature"));
        assert!(message.contains("`mediacodec` feature"));
    }
}

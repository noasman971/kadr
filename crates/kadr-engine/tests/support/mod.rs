//! Shared by the integration tests: the media backend they read and write files
//! with, the one Kadr uses on the platform the tests run on (decision record
//! 0045).
//!
//! - On the development machine (Windows, macOS, Linux): FFmpeg, always, whatever
//!   features the engine is built with (a dev-dependency).
//! - On Android: the phone's own codecs (MediaCodec), with the engine's
//!   `mediacodec` feature. `scripts/run-android-tests.ps1` builds the tests that
//!   way and runs them on a phone or the emulator (`docs/android.md`).
//!
//! The tests make their own videos with this backend (barcodes, beeps, synthetic
//! scenes) and read the exported files back with it, so the same checks prove
//! the engine on both.

// Each test file uses a different part of this module.
#![allow(dead_code)]
// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::expect_used)]

#[cfg(all(target_os = "android", not(feature = "mediacodec")))]
compile_error!(
    "the engine's tests need a media backend on Android: build them with \
     `--no-default-features --features kadr-engine/mediacodec` (docs/android.md)"
);

/// The media backend the tests use: FFmpeg on the development machine.
#[cfg(not(target_os = "android"))]
pub use kadr_media::FfmpegBackend as TestMediaBackend;

/// The media backend the tests use: MediaCodec on Android.
#[cfg(all(target_os = "android", feature = "mediacodec"))]
pub use kadr_media::MediaCodecBackend as TestMediaBackend;

/// A media backend for a test: FFmpeg on the development machine.
#[cfg(not(target_os = "android"))]
pub fn test_media_backend() -> TestMediaBackend {
    TestMediaBackend::new().expect("FFmpeg can be started")
}

/// A media backend for a test: MediaCodec on Android.
#[cfg(all(target_os = "android", feature = "mediacodec"))]
pub fn test_media_backend() -> TestMediaBackend {
    TestMediaBackend::new()
}

/// Whether an export report names the platform's software H.264 encoder, the one
/// `VideoEncoderPreference::SoftwareOnly` asks for: x264 with FFmpeg, Android's
/// own with MediaCodec (`OMX.google.…` before Codec 2, Android 10).
pub fn is_software_h264_encoder(encoder_name: &str) -> bool {
    if cfg!(target_os = "android") {
        ["c2.android.avc.encoder", "OMX.google.h264.encoder"].contains(&encoder_name)
    } else {
        encoder_name == "libx264"
    }
}

/// The variable naming a folder where tests keep a copy of the files they
/// export, to look at them after the run (their own folder is deleted).
const KEPT_EXPORTS_VARIABLE: &str = "KADR_KEEP_TEST_EXPORTS";

/// Copies an exported file into the folder `KADR_KEEP_TEST_EXPORTS` names, as
/// `file_name`, when it is set; does nothing otherwise. On a phone,
/// `scripts/run-android-tests.ps1 -KeepExportsIn <folder>` sets it and brings the
/// files back to the computer, to check them with FFmpeg (`docs/android.md`).
pub fn keep_export_for_inspection(exported: &std::path::Path, file_name: &str) {
    let Some(folder) = std::env::var_os(KEPT_EXPORTS_VARIABLE) else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("the folder for kept exports can be made");
    std::fs::copy(exported, folder.join(file_name)).expect("an exported file can be kept");
}

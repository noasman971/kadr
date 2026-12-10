//! The media backend the engine's unit tests read and write files with, the one
//! Kadr uses on the platform the tests run on (decision record 0045): FFmpeg on
//! the development machine (a dev-dependency, whatever features the engine is
//! built with), MediaCodec on Android (the `mediacodec` feature). The integration
//! tests make the same choice in `tests/support/mod.rs`.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::expect_used)]

/// The media backend the unit tests use: FFmpeg on the development machine.
#[cfg(not(target_os = "android"))]
pub(crate) use kadr_media::FfmpegBackend as TestMediaBackend;

/// The media backend the unit tests use: MediaCodec on Android.
#[cfg(all(target_os = "android", feature = "mediacodec"))]
pub(crate) use kadr_media::MediaCodecBackend as TestMediaBackend;

/// A media backend for a test: FFmpeg on the development machine.
#[cfg(not(target_os = "android"))]
pub(crate) fn test_media_backend() -> TestMediaBackend {
    TestMediaBackend::new().expect("FFmpeg can be started")
}

/// A media backend for a test: MediaCodec on Android.
#[cfg(all(target_os = "android", feature = "mediacodec"))]
pub(crate) fn test_media_backend() -> TestMediaBackend {
    TestMediaBackend::new()
}

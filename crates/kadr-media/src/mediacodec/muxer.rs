//! A safe wrapper around Android's `AMediaMuxer`, which writes compressed video
//! and sound into an MP4 file.
//!
//! Like the extractor, the muxer is not wrapped by the `ndk` crate, so this
//! module calls `libmediandk` itself and opts out of the workspace's `unsafe`
//! ban for those calls only (see `extractor.rs` and decision record 0042). The
//! rules every `unsafe` block relies on:
//!
//! - the muxer pointer comes from `AMediaMuxer_new`, is checked non-null, is owned
//!   by one [`Mp4Muxer`] and deleted once, in `Drop`;
//! - the file descriptor belongs to a [`File`] kept alive in the same struct;
//! - formats and sample data are borrowed for the duration of the call only, and
//!   the muxer copies what it keeps.
//!
//! The module also reads the phone's Android version ([`device_api_level`]):
//! older MP4 writers stop the whole app on a sample before zero (`aac_timing`).

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::ptr::NonNull;

use ndk::media::media_format::MediaFormat;
use ndk_sys as ffi;

use super::aac_timing::mp4_writer_takes_times_before_zero;
use super::extractor::check_status;

/// `PROP_VALUE_MAX`: the longest system property value, its final NUL included.
const PROPERTY_VALUE_MAXIMUM_SIZE: usize = 92;
/// The system property holding the Android version's API level.
const API_LEVEL_PROPERTY: &CStr = c"ro.build.version.sdk";

unsafe extern "C" {
    /// Bionic's system property reader (`<sys/system_properties.h>`), in every
    /// Android version. `android_get_device_api_level` only became a function
    /// in API 29; before, the NDK's header defines it with this call.
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
}

/// The Android version the device runs, as an API level (Java's
/// `Build.VERSION.SDK_INT`), or `None` when it cannot be read.
pub(crate) fn device_api_level() -> Option<u32> {
    let mut value = [0_u8; PROPERTY_VALUE_MAXIMUM_SIZE];
    // SAFETY: the name is a NUL-terminated string; `value` has room for the
    // longest value the function writes (`PROP_VALUE_MAX` bytes, NUL included).
    let length =
        unsafe { __system_property_get(API_LEVEL_PROPERTY.as_ptr(), value.as_mut_ptr().cast()) };
    if length <= 0 {
        return None;
    }
    CStr::from_bytes_until_nul(&value)
        .ok()?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|level| *level > 0)
}

/// Writes an MP4 file from compressed samples.
pub(crate) struct Mp4Muxer {
    muxer: NonNull<ffi::AMediaMuxer>,
    /// Kept open while the muxer writes to its descriptor.
    file: File,
    is_started: bool,
    /// Whether this Android's writer takes samples before zero (`aac_timing`).
    takes_times_before_zero: bool,
}

impl Mp4Muxer {
    /// Creates (or empties) `output_path` and prepares to write an MP4 file in it.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be created.
    pub(crate) fn create(output_path: &Path) -> Result<Self, String> {
        // The muxer reads back what it wrote (to move the index to the front), so
        // the file is opened for reading too.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(output_path)
            .map_err(|error| format!("creating the file failed: {error}"))?;
        // SAFETY: the descriptor is open and stays open as long as the muxer, since
        // both live in the returned struct; null (failure) is checked just below.
        let muxer = unsafe {
            ffi::AMediaMuxer_new(
                file.as_raw_fd(),
                ffi::OutputFormat::AMEDIAMUXER_OUTPUT_FORMAT_MPEG_4,
            )
        };
        let muxer = NonNull::new(muxer).ok_or("Android could not create an MP4 writer")?;
        Ok(Self {
            muxer,
            file,
            is_started: false,
            takes_times_before_zero: mp4_writer_takes_times_before_zero(device_api_level()),
        })
    }

    /// Whether samples may be written at negative times: Android 11 and later
    /// turn them into an edit list, older versions would stop the app.
    pub(crate) fn takes_times_before_zero(&self) -> bool {
        self.takes_times_before_zero
    }

    /// Makes this writer refuse samples before zero, as on Android 9 and 10, to
    /// test the export there on a newer device.
    #[cfg(test)]
    pub(crate) fn refusing_times_before_zero(mut self) -> Self {
        self.takes_times_before_zero = false;
        self
    }

    /// Adds a track described by an encoder's output format (which carries the
    /// codec's set-up data), and returns its index. Only before [`Self::start`].
    ///
    /// # Errors
    ///
    /// Fails when the muxer refuses the format.
    pub(crate) fn add_track(&mut self, format: &MediaFormat) -> Result<usize, String> {
        // SAFETY: the muxer and the format are valid for the duration of the call;
        // the muxer copies the format.
        let track_index =
            unsafe { ffi::AMediaMuxer_addTrack(self.muxer.as_ptr(), format.as_ptr()) };
        usize::try_from(track_index)
            .map_err(|_| format!("adding a track failed (status {track_index})"))
    }

    /// Writes the file header. Tracks can no longer be added.
    ///
    /// # Errors
    ///
    /// Fails when the header cannot be written.
    pub(crate) fn start(&mut self) -> Result<(), String> {
        // SAFETY: the muxer is valid.
        let status = unsafe { ffi::AMediaMuxer_start(self.muxer.as_ptr()) };
        check_status(status, "starting the MP4 writer")?;
        self.is_started = true;
        Ok(())
    }

    /// Whether [`Self::start`] succeeded.
    pub(crate) fn is_started(&self) -> bool {
        self.is_started
    }

    /// Writes one compressed sample of track `track_index`.
    ///
    /// # Errors
    ///
    /// Fails when the muxer is not started or cannot write, and when the time
    /// is negative on an Android whose writer would stop the app on it.
    pub(crate) fn write_sample(
        &mut self,
        track_index: usize,
        data: &[u8],
        presentation_time_in_microseconds: i64,
        flags: u32,
    ) -> Result<(), String> {
        if presentation_time_in_microseconds < 0 && !self.takes_times_before_zero {
            return Err(format!(
                "a sample at {presentation_time_in_microseconds} µs, before zero, which this \
                 Android's MP4 writer does not take"
            ));
        }
        let size = i32::try_from(data.len())
            .map_err(|_| "a compressed sample is too large".to_string())?;
        let information = ffi::AMediaCodecBufferInfo {
            offset: 0,
            size,
            presentationTimeUs: presentation_time_in_microseconds,
            flags,
        };
        // SAFETY: the muxer is valid; `data` holds exactly `size` bytes from
        // offset 0 and is only read during the call.
        let status = unsafe {
            ffi::AMediaMuxer_writeSampleData(
                self.muxer.as_ptr(),
                track_index,
                data.as_ptr(),
                &information,
            )
        };
        check_status(status, "writing a sample")
    }

    /// Writes the end of the file (its index). Nothing can be written afterwards.
    ///
    /// # Errors
    ///
    /// Fails when the end of the file cannot be written.
    pub(crate) fn stop(mut self) -> Result<(), String> {
        // SAFETY: the muxer is valid.
        let status = unsafe { ffi::AMediaMuxer_stop(self.muxer.as_ptr()) };
        self.is_started = false;
        check_status(status, "finishing the MP4 file")?;
        self.file
            .sync_all()
            .map_err(|error| format!("saving the file failed: {error}"))
    }
}

impl Drop for Mp4Muxer {
    fn drop(&mut self) {
        // SAFETY: the muxer was created by `AMediaMuxer_new`, is owned by `self`
        // only, and is deleted exactly once, here (deleting a started muxer stops
        // it first). The status is ignored: nothing is left to do on failure.
        unsafe {
            ffi::AMediaMuxer_delete(self.muxer.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_android_version_decides_whether_samples_may_come_before_zero() {
        let directory = tempfile::tempdir().unwrap();
        let muxer = Mp4Muxer::create(&directory.path().join("empty.mp4")).unwrap();

        let api_level = device_api_level().unwrap();

        // Kadr's oldest Android is API 28 (decision record 0041).
        assert!(api_level >= 28, "API level {api_level}");
        assert_eq!(muxer.takes_times_before_zero(), api_level >= 30);
    }

    #[test]
    fn a_writer_refusing_samples_before_zero_reports_them_instead_of_stopping_the_app() {
        let directory = tempfile::tempdir().unwrap();
        let mut muxer = Mp4Muxer::create(&directory.path().join("empty.mp4"))
            .unwrap()
            .refusing_times_before_zero();

        // Refused before reaching Android, even with no track and no start.
        let error = muxer.write_sample(0, &[0; 8], -21_334, 0).unwrap_err();

        assert!(error.contains("before zero"), "{error}");
    }
}

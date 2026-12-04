//! The binary answer to a preview frame request: the engine's timings, then the
//! frame.
//!
//! Large data never goes through JSON: the command answers raw bytes
//! (`tauri::ipc::Response`), which the front end reads as an `ArrayBuffer`. Every
//! number is little-endian. The decoder is
//! `apps/mobile/src/lib/api/timedPreviewFrame.ts` and must match.
//!
//! | Bytes | Content |
//! |---|---|
//! | 0–3 | `u32` microseconds the request waited for the preview thread |
//! | 4–7 | `u32` microseconds the engine took to make the frame (decode, compose, convert, shrink) |
//! | 8–11 | `u32` microseconds spent writing the frame into this message |
//! | 12–19 | `f64` when the back end received the request, in milliseconds since the Unix epoch on the device's clock |
//! | 20– | The desktop app's preview frame: `u32` width, `u32` height, Y plane, U plane, V plane (4:2:0, BT.709 limited range) |
//!
//! The frame part is the desktop's layout
//! (`apps/desktop/src-tauri/src/binary_messages.rs`), so the front end draws it
//! with the desktop's decoder and WebGL renderer. The timings let the front end
//! tell the engine's time from the transfer's, and the arrival time splits the
//! transfer into its two legs: the web view's clock (`performance.timeOrigin`)
//! and the back end's are the same device clock.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kadr_media::YuvPicture;

/// Bytes of the timings that come before the frame.
pub const TIMINGS_LENGTH: usize = 20;
/// Bytes of the width and height header of the frame.
const SIZE_HEADER_LENGTH: usize = 8;
/// Where the encoding time is written, once known.
const ENCODING_TIME_OFFSET: usize = 8;

/// When the back end received a frame request, on both of its clocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestArrival {
    /// The monotonic clock, for the durations measured in the back end.
    pub instant: Instant,
    /// The device's wall clock, which the web view's clock counts from too.
    pub wall_clock: SystemTime,
}

impl RequestArrival {
    /// Now, on both clocks.
    pub fn now() -> Self {
        Self {
            instant: Instant::now(),
            wall_clock: SystemTime::now(),
        }
    }
}

/// How long the engine's side of a frame took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineFrameTimes {
    /// When the command received the request (device clock).
    pub received_at: SystemTime,
    /// From the command receiving the request to the preview thread starting it.
    pub waiting: Duration,
    /// The engine making the frame.
    pub rendering: Duration,
}

/// The answer to a preview frame request: `times`, how long writing it took,
/// then `picture`.
pub fn encode_timed_preview_frame(picture: &YuvPicture, times: EngineFrameTimes) -> Vec<u8> {
    let encoding_started = Instant::now();
    let planes = [picture.y_plane(), picture.u_plane(), picture.v_plane()];
    let mut bytes = Vec::with_capacity(
        TIMINGS_LENGTH + SIZE_HEADER_LENGTH + planes.iter().map(|plane| plane.len()).sum::<usize>(),
    );
    bytes.extend_from_slice(&microseconds_of(times.waiting).to_le_bytes());
    bytes.extend_from_slice(&microseconds_of(times.rendering).to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&epoch_milliseconds_of(times.received_at).to_le_bytes());
    bytes.extend_from_slice(&picture.width().to_le_bytes());
    bytes.extend_from_slice(&picture.height().to_le_bytes());
    for plane in planes {
        bytes.extend_from_slice(plane);
    }
    let encoding = microseconds_of(encoding_started.elapsed()).to_le_bytes();
    bytes[ENCODING_TIME_OFFSET..ENCODING_TIME_OFFSET + 4].copy_from_slice(&encoding);
    bytes
}

/// `duration` in whole microseconds, `u32::MAX` (71 minutes) at most.
fn microseconds_of(duration: Duration) -> u32 {
    u32::try_from(duration.as_micros()).unwrap_or(u32::MAX)
}

/// `time` in milliseconds since the Unix epoch (0 for a clock set before 1970).
fn epoch_milliseconds_of(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0.0, |since_epoch| since_epoch.as_secs_f64() * 1_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_media::YuvColorSpace;

    fn read_u32(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn the_timings_come_first_then_the_desktop_frame_layout() {
        let picture = YuvPicture::from_planes(
            4,
            2,
            vec![1; 8],
            vec![2; 2],
            vec![3; 2],
            YuvColorSpace::BT709_LIMITED,
        )
        .unwrap();
        let bytes = encode_timed_preview_frame(
            &picture,
            EngineFrameTimes {
                received_at: UNIX_EPOCH + Duration::from_micros(1_796_390_322_081_500),
                waiting: Duration::from_micros(250),
                rendering: Duration::from_millis(12),
            },
        );

        assert_eq!(read_u32(&bytes, 0), 250);
        assert_eq!(read_u32(&bytes, 4), 12_000);
        assert!(read_u32(&bytes, 8) < 1_000_000, "writing 12 bytes is quick");
        let received_at = f64::from_le_bytes(bytes[12..20].try_into().unwrap());
        assert!((received_at - 1_796_390_322_081.5).abs() < 0.001);
        assert_eq!(
            &bytes[TIMINGS_LENGTH..TIMINGS_LENGTH + 8],
            &[4, 0, 0, 0, 2, 0, 0, 0]
        );
        assert_eq!(
            &bytes[TIMINGS_LENGTH + 8..],
            &[1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 3, 3]
        );
    }

    #[test]
    fn very_long_times_are_capped() {
        assert_eq!(microseconds_of(Duration::from_secs(5 * 3_600)), u32::MAX);
        assert_eq!(microseconds_of(Duration::from_micros(7)), 7);
    }

    #[test]
    fn a_clock_before_1970_reads_as_zero() {
        assert_eq!(
            epoch_milliseconds_of(UNIX_EPOCH - Duration::from_secs(1)),
            0.0
        );
        assert_eq!(
            epoch_milliseconds_of(UNIX_EPOCH + Duration::from_millis(3)),
            3.0
        );
    }
}

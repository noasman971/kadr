//! Android's own decoders, which run on the processor: for the videos the phone's
//! decoder does not give (decision record 0072).
//!
//! A phone's decoder can refuse a video another one reads: a 10-bit profile it
//! announces badly, a size over its limit, or simply no room left when several
//! videos are open. Android ships a decoder of its own for the usual codecs since
//! version 10. It is slower, so it is only the second choice: without it the clip
//! stays black and an export that contains it fails.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use super::ten_bit_decoding::VideoKind;

/// Who gives a video's decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DecoderChoice {
    /// The one Android chooses for the codec: the phone's own, almost always.
    Phone,
    /// Android's software decoder.
    Software,
}

/// The names of Android's software decoders for a codec type, the best first. Not
/// all of them exist on every version.
pub(crate) fn software_decoder_names(mime_type: &str) -> &'static [&'static str] {
    match mime_type {
        "video/hevc" => &["c2.android.hevc.decoder", "OMX.google.hevc.decoder"],
        "video/avc" => &["c2.android.avc.decoder", "OMX.google.h264.decoder"],
        "video/av01" => &[
            "c2.android.av1-dav1d.decoder",
            "c2.android.av1.decoder",
            "c2.android.av1-aom.decoder",
        ],
        "video/x-vnd.on2.vp9" => &["c2.android.vp9.decoder", "OMX.google.vp9.decoder"],
        "video/x-vnd.on2.vp8" => &["c2.android.vp8.decoder", "OMX.google.vp8.decoder"],
        _ => &[],
    }
}

/// Videos alike enough for a phone's decoder to read or to fail on all of them: a
/// codec type, a profile and a stored size.
type FailedVideos = BTreeSet<(VideoKind, (u32, u32))>;

/// The videos the phone's decoder failed on, and Android's read, since Kadr
/// started: the preview, the thumbnails, the proxy maker and the export each open
/// a file again, and would each wait for the same failure.
static VIDEOS_READ_IN_SOFTWARE: Mutex<FailedVideos> = Mutex::new(BTreeSet::new());

/// The videos the phone's decoder has given a picture of since Kadr started: it can
/// read them, so a later failure only means that it was busy.
static VIDEOS_THE_PHONE_READS: Mutex<FailedVideos> = Mutex::new(BTreeSet::new());

/// Remembers, until Kadr closes, that the phone's decoder reads such a video.
pub(crate) fn remember_the_phone_reads(kind: &VideoKind, stored_size: (u32, u32)) {
    VIDEOS_THE_PHONE_READS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert((kind.clone(), stored_size));
}

/// The decoder to start with for a video.
pub(crate) fn first_decoder_choice(kind: &VideoKind, stored_size: (u32, u32)) -> DecoderChoice {
    let is_known_to_fail = VIDEOS_READ_IN_SOFTWARE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&(kind.clone(), stored_size));
    if is_known_to_fail {
        DecoderChoice::Software
    } else {
        DecoderChoice::Phone
    }
}

/// Remembers, until Kadr closes, that the phone's decoder gives no picture of such
/// a video when Android's does. Not when it has read one before: it was only busy
/// this time, and Android's decoder is far too slow for 4K to be kept for that.
pub(crate) fn remember_software_is_needed(kind: &VideoKind, stored_size: (u32, u32)) {
    let the_phone_reads_them = VIDEOS_THE_PHONE_READS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&(kind.clone(), stored_size));
    if the_phone_reads_them {
        return;
    }
    VIDEOS_READ_IN_SOFTWARE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert((kind.clone(), stored_size));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_codecs_have_a_software_decoder() {
        for mime_type in [
            "video/hevc",
            "video/avc",
            "video/av01",
            "video/x-vnd.on2.vp9",
        ] {
            assert!(!software_decoder_names(mime_type).is_empty(), "{mime_type}");
        }
        assert!(software_decoder_names("video/dolby-vision").is_empty());
    }

    #[test]
    fn a_phone_that_was_only_busy_is_asked_again() {
        let kind = VideoKind {
            mime_type: "video/busy-phone-test".to_string(),
            profile: Some(2),
        };
        remember_the_phone_reads(&kind, (3840, 2160));
        for (size, choice) in [
            ((3840, 2160), DecoderChoice::Phone),
            ((7680, 4320), DecoderChoice::Software),
        ] {
            remember_software_is_needed(&kind, size);
            assert_eq!(first_decoder_choice(&kind, size), choice);
        }
    }

    #[test]
    fn only_videos_alike_start_in_software_after_a_failure() {
        // A codec type of its own: the memory lasts as long as the program.
        let kind = |profile| VideoKind {
            mime_type: "video/software-test".to_string(),
            profile: Some(profile),
        };
        remember_software_is_needed(&kind(2), (3840, 2160));
        for (profile, size, choice) in [
            (2, (3840, 2160), DecoderChoice::Software),
            (2, (1920, 1080), DecoderChoice::Phone),
            (1, (3840, 2160), DecoderChoice::Phone),
        ] {
            assert_eq!(first_decoder_choice(&kind(profile), size), choice);
        }
    }
}

//! Whether a video's pictures are asked of the phone's decoder with their 10 bits
//! (decision record 0072), and what Kadr remembers of the decoders that fail with
//! them.
//!
//! Each clip, the thumbnails, the proxy maker and the export open the same file
//! again: without this memory, each would first start a decoder that fails.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use super::color_tags::{ColorEntries, is_decoded_with_ten_bits};

/// The sample depth pictures are asked of the decoder with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestedDepth {
    /// 8 bits, in any layout the decoder describes.
    EightBits,
    /// 10 bits (P010), for the pictures to convert to SDR.
    TenBits,
}

impl fmt::Display for RequestedDepth {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::EightBits => "8 bits",
            Self::TenBits => "10 bits",
        })
    }
}

/// What a phone's decoder depends on: a track's codec type and profile.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct VideoKind {
    /// The codec type, for example `video/hevc`.
    pub(crate) mime_type: String,
    /// `MediaCodecInfo.CodecProfileLevel`'s number, when the file gives it.
    pub(crate) profile: Option<i32>,
}

/// The depth a video's pictures need, from its track's `colors`: 10 bits for those
/// to convert to SDR, when the video has them or may have them.
pub(crate) fn needed_depth(video_kind: &VideoKind, colors: ColorEntries) -> RequestedDepth {
    if is_decoded_with_ten_bits(&video_kind.mime_type, video_kind.profile, colors) {
        RequestedDepth::TenBits
    } else {
        RequestedDepth::EightBits
    }
}

/// The kinds of videos whose decoder failed with 10 bits, then gave pictures with
/// 8, and why.
#[derive(Debug, Default)]
struct TenBitFailures {
    reasons: BTreeMap<VideoKind, String>,
}

impl TenBitFailures {
    /// No failure yet.
    const fn new() -> Self {
        Self {
            reasons: BTreeMap::new(),
        }
    }

    /// Adds a failure. The first reason seen is kept: later videos of the kind are
    /// no longer asked for 10 bits.
    fn add(&mut self, video_kind: &VideoKind, reason: &str) {
        self.reasons
            .entry(video_kind.clone())
            .or_insert_with(|| reason.to_string());
    }

    /// Why videos of this kind failed, when they did.
    fn reason_for(&self, video_kind: &VideoKind) -> Option<String> {
        self.reasons.get(video_kind).cloned()
    }
}

/// What this phone's decoders failed at since Kadr started.
static FAILURES_SINCE_START: Mutex<TenBitFailures> = Mutex::new(TenBitFailures::new());

/// Why this phone's decoder already failed with 10 bits for a video of this kind,
/// if it did since Kadr started: 8 bits are then asked for at once.
pub(crate) fn known_ten_bit_failure(video_kind: &VideoKind) -> Option<String> {
    FAILURES_SINCE_START
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .reason_for(video_kind)
}

/// Remembers, until Kadr closes, that videos of this kind failed with 10 bits.
pub(crate) fn remember_ten_bit_failure(video_kind: &VideoKind, reason: &str) {
    FAILURES_SINCE_START
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .add(video_kind, reason);
}

#[cfg(test)]
mod tests {
    use super::super::color_tags::{COLOR_RANGE_LIMITED, COLOR_TRANSFER_HLG};
    use super::*;

    const HLG: ColorEntries = ColorEntries {
        standard: Some(6),
        range: Some(COLOR_RANGE_LIMITED),
        transfer: Some(COLOR_TRANSFER_HLG),
    };

    fn hevc(profile: Option<i32>) -> VideoKind {
        VideoKind {
            mime_type: "video/hevc".to_string(),
            profile,
        }
    }

    #[test]
    fn ten_bits_are_asked_for_hdr_videos_that_may_have_them() {
        let (main, main_10) = (Some(0x1), Some(0x2));
        for (profile, colors, depth) in [
            (main_10, HLG, RequestedDepth::TenBits),
            (None, HLG, RequestedDepth::TenBits),
            // Encoded again with 8 bits, its HDR tags kept.
            (main, HLG, RequestedDepth::EightBits),
            (main_10, ColorEntries::default(), RequestedDepth::EightBits),
        ] {
            assert_eq!(
                needed_depth(&hevc(profile), colors),
                depth,
                "{profile:?} {colors:?}"
            );
        }
    }

    #[test]
    fn a_failure_is_remembered_for_videos_of_the_same_kind_only() {
        let mut failures = TenBitFailures::new();
        failures.add(&hevc(Some(0x2)), "setting up the decoder");
        failures.add(&hevc(Some(0x2)), "a later reason");
        assert_eq!(
            failures.reason_for(&hevc(Some(0x2))).as_deref(),
            Some("setting up the decoder")
        );
        assert_eq!(failures.reason_for(&hevc(Some(0x1000))), None);
        assert_eq!(failures.reason_for(&hevc(None)), None);
    }

    #[test]
    fn the_memory_lasts_as_long_as_the_program() {
        // A kind no other test uses.
        let video_kind = VideoKind {
            mime_type: "video/x-vnd.on2.vp9".to_string(),
            profile: Some(0x8000),
        };
        assert_eq!(known_ten_bit_failure(&video_kind), None);
        remember_ten_bit_failure(&video_kind, "no picture came");
        assert_eq!(
            known_ten_bit_failure(&video_kind).as_deref(),
            Some("no picture came")
        );
    }
}

//! Whether a video's pictures are asked of the phone's decoder with their 10 bits
//! (decision record 0072), when 8 are taken instead, and what Kadr remembers of
//! the decoders that fail with 10.
//!
//! Each clip, the thumbnails, the proxy maker and the export open the same file
//! again: without this memory, each would first start a decoder that fails.
//!
//! A decoder also fails because the phone is busy with other videos, which passes
//! within a moment. Taken for the depth's fault, it would leave every video alike
//! with 8 bits (bands in the skies, in proxies that are kept). So 10 bits are
//! asked for twice before 8 ([`start_with_depth`]), and a kind of video that gave
//! pictures with 10 bits is never remembered as failing with them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::codec_waiting::{StartFailure, start_with_retries};
use super::color_tags::{ColorEntries, is_decoded_with_ten_bits};
use super::software_decoding::DecoderChoice;

/// How many times a decoder is asked for 10 bits before 8 are taken instead. The
/// phone may have been busy the first time, and free a moment later: 8 bits would
/// then be accepted for that reason alone.
const TEN_BIT_REFUSALS_BEFORE_EIGHT_BITS: usize = 2;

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

/// A decoder that runs, for a video track.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StartedDecoder<Decoder> {
    pub(crate) decoder: Decoder,
    /// The depth it was asked for.
    pub(crate) depth: RequestedDepth,
    /// Why it is not the one of 10 bits that was wanted.
    pub(crate) ten_bit_failure: Option<String>,
}

/// Starts a decoder with `start`, asked for pictures of `wanted_depth`, or of 8
/// bits once it has refused 10 [`TEN_BIT_REFUSALS_BEFORE_EIGHT_BITS`] times. When
/// everything is refused, the phone may have too many codecs open: all is asked
/// again a little later, as [`start_with_retries`] does. `wait` waits.
///
/// # Errors
///
/// Returns why the last try failed.
pub(crate) fn start_with_depth<Decoder>(
    wanted_depth: RequestedDepth,
    mut start: impl FnMut(RequestedDepth) -> Result<Decoder, StartFailure>,
    wait: impl FnMut(Duration),
) -> Result<StartedDecoder<Decoder>, String> {
    let mut ten_bit_refusals = 0;
    let start_once = || {
        let mut ten_bit_failure = None;
        if wanted_depth == RequestedDepth::TenBits {
            match start(RequestedDepth::TenBits) {
                Ok(decoder) => {
                    return Ok(StartedDecoder {
                        decoder,
                        depth: RequestedDepth::TenBits,
                        ten_bit_failure: None,
                    });
                }
                Err(StartFailure::Refused(reason)) => {
                    ten_bit_refusals += 1;
                    if ten_bit_refusals < TEN_BIT_REFUSALS_BEFORE_EIGHT_BITS {
                        return Err(StartFailure::Refused(reason));
                    }
                    ten_bit_failure = Some(reason);
                }
                Err(no_such_codec) => return Err(no_such_codec),
            }
        }
        start(RequestedDepth::EightBits).map(|decoder| StartedDecoder {
            decoder,
            depth: RequestedDepth::EightBits,
            ten_bit_failure,
        })
    };
    start_with_retries(start_once, wait)
}

/// What the decoders did with 10 bits, for each kind of video: the phone's and
/// Android's own (`software_decoding`) are told apart, since each has its limits.
#[derive(Debug, Default)]
struct TenBitMemory {
    /// Those that failed, then gave pictures with 8 bits, and why.
    failures: BTreeMap<(DecoderChoice, VideoKind), String>,
    /// Those that gave a picture.
    successes: BTreeSet<(DecoderChoice, VideoKind)>,
}

impl TenBitMemory {
    /// Nothing known yet.
    const fn new() -> Self {
        Self {
            failures: BTreeMap::new(),
            successes: BTreeSet::new(),
        }
    }

    /// Adds a failure, unless the decoder can: it was only busy. The first reason
    /// seen is kept: later videos of the kind are no longer asked for 10 bits.
    fn add_failure(&mut self, choice: DecoderChoice, video_kind: &VideoKind, reason: &str) {
        let decoder_and_video = (choice, video_kind.clone());
        if !self.successes.contains(&decoder_and_video) {
            self.failures
                .entry(decoder_and_video)
                .or_insert_with(|| reason.to_string());
        }
    }

    /// Adds a success, which takes back a failure.
    fn add_success(&mut self, choice: DecoderChoice, video_kind: &VideoKind) {
        let decoder_and_video = (choice, video_kind.clone());
        self.failures.remove(&decoder_and_video);
        self.successes.insert(decoder_and_video);
    }

    /// Why videos of this kind failed with this decoder, when they did.
    fn failure_of(&self, choice: DecoderChoice, video_kind: &VideoKind) -> Option<String> {
        self.failures.get(&(choice, video_kind.clone())).cloned()
    }
}

/// What this phone's decoders did since Kadr started.
static MEMORY_SINCE_START: Mutex<TenBitMemory> = Mutex::new(TenBitMemory::new());

fn memory_since_start() -> MutexGuard<'static, TenBitMemory> {
    MEMORY_SINCE_START
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Why this decoder already failed with 10 bits for a video of this kind, if it
/// did since Kadr started: 8 bits are then asked for at once.
pub(crate) fn known_ten_bit_failure(
    choice: DecoderChoice,
    video_kind: &VideoKind,
) -> Option<String> {
    memory_since_start().failure_of(choice, video_kind)
}

/// Remembers, until Kadr closes, that this decoder failed with 10 bits for a video
/// of this kind and read it with 8, unless it has read one with 10.
pub(crate) fn remember_ten_bit_failure(
    choice: DecoderChoice,
    video_kind: &VideoKind,
    reason: &str,
) {
    memory_since_start().add_failure(choice, video_kind, reason);
}

/// Remembers, until Kadr closes, that this decoder gives videos of this kind with
/// 10 bits: it fails later only because the phone is busy.
pub(crate) fn remember_ten_bits_work(choice: DecoderChoice, video_kind: &VideoKind) {
    memory_since_start().add_success(choice, video_kind);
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

    /// Starts a decoder with the answers of `answer`, given how many times it was
    /// asked before and the depth asked. Returns what started and the depths asked.
    fn started_with(
        wanted_depth: RequestedDepth,
        answer: impl Fn(usize, RequestedDepth) -> Result<(), StartFailure>,
    ) -> (Result<StartedDecoder<()>, String>, Vec<RequestedDepth>) {
        let mut asked = Vec::new();
        let started = start_with_depth(
            wanted_depth,
            |depth| {
                asked.push(depth);
                answer(asked.len() - 1, depth)
            },
            |_| {},
        );
        (started, asked)
    }

    fn refused() -> Result<(), StartFailure> {
        Err(StartFailure::Refused("setting up the decoder".to_string()))
    }

    use RequestedDepth::{EightBits, TenBits};

    #[test]
    fn a_phone_busy_for_a_moment_still_gives_ten_bits() {
        // Refused once, while another decoder was closing.
        let (started, asked) = started_with(
            TenBits,
            |tries, _| if tries == 0 { refused() } else { Ok(()) },
        );
        assert_eq!(
            started,
            Ok(StartedDecoder {
                decoder: (),
                depth: TenBits,
                ten_bit_failure: None
            })
        );
        assert_eq!(asked, [TenBits, TenBits], "8 bits are not taken meanwhile");
    }

    #[test]
    fn eight_bits_are_taken_from_a_decoder_that_refuses_ten_twice() {
        let (started, asked) = started_with(TenBits, |_, depth| match depth {
            TenBits => refused(),
            EightBits => Ok(()),
        });
        assert_eq!(
            started,
            Ok(StartedDecoder {
                decoder: (),
                depth: EightBits,
                ten_bit_failure: Some("setting up the decoder".to_string())
            })
        );
        assert_eq!(asked, [TenBits, TenBits, EightBits]);
    }

    #[test]
    fn a_full_phone_is_asked_for_ten_bits_first_each_time() {
        let (started, asked) = started_with(
            TenBits,
            |tries, _| if tries < 3 { refused() } else { Ok(()) },
        );
        assert_eq!(started.unwrap().depth, TenBits);
        assert_eq!(asked, [TenBits, TenBits, EightBits, TenBits]);
        let (started, _) = started_with(TenBits, |_, _| refused());
        assert_eq!(started, Err("setting up the decoder".to_string()));
    }

    #[test]
    fn an_ordinary_video_and_a_missing_decoder_ask_once() {
        let (started, asked) = started_with(EightBits, |_, _| Ok(()));
        assert_eq!(started.unwrap().ten_bit_failure, None);
        assert_eq!(asked, [EightBits]);
        let (started, asked) = started_with(TenBits, |_, _| {
            Err(StartFailure::NoSuchCodec("no decoder".to_string()))
        });
        assert_eq!(started, Err("no decoder".to_string()));
        assert_eq!(asked, [TenBits]);
    }

    #[test]
    fn a_failure_is_remembered_for_that_decoder_and_kind_of_video_only() {
        let mut memory = TenBitMemory::new();
        memory.add_failure(DecoderChoice::Phone, &hevc(Some(0x2)), "setting it up");
        memory.add_failure(DecoderChoice::Phone, &hevc(Some(0x2)), "a later reason");
        let failure_of = |choice, profile| memory.failure_of(choice, &hevc(profile));
        assert_eq!(
            failure_of(DecoderChoice::Phone, Some(0x2)).as_deref(),
            Some("setting it up")
        );
        assert_eq!(failure_of(DecoderChoice::Software, Some(0x2)), None);
        assert_eq!(failure_of(DecoderChoice::Phone, Some(0x1000)), None);
        assert_eq!(failure_of(DecoderChoice::Phone, None), None);
    }

    #[test]
    fn a_decoder_that_gave_ten_bits_is_never_said_to_fail_with_them() {
        let mut memory = TenBitMemory::new();
        let video_kind = hevc(Some(0x2));
        memory.add_failure(DecoderChoice::Phone, &video_kind, "busy");
        memory.add_success(DecoderChoice::Phone, &video_kind);
        assert_eq!(memory.failure_of(DecoderChoice::Phone, &video_kind), None);
        memory.add_failure(DecoderChoice::Phone, &video_kind, "busy again");
        assert_eq!(memory.failure_of(DecoderChoice::Phone, &video_kind), None);
        // It says nothing of the other decoder.
        memory.add_failure(DecoderChoice::Software, &video_kind, "8 bits only");
        assert!(
            memory
                .failure_of(DecoderChoice::Software, &video_kind)
                .is_some()
        );
    }

    #[test]
    fn the_memory_lasts_as_long_as_the_program() {
        // A kind no other test uses.
        let video_kind = VideoKind {
            mime_type: "video/x-vnd.on2.vp9".to_string(),
            profile: Some(0x8000),
        };
        let choice = DecoderChoice::Phone;
        assert_eq!(known_ten_bit_failure(choice, &video_kind), None);
        remember_ten_bit_failure(choice, &video_kind, "no picture came");
        assert_eq!(
            known_ten_bit_failure(choice, &video_kind).as_deref(),
            Some("no picture came")
        );
        remember_ten_bits_work(choice, &video_kind);
        assert_eq!(known_ten_bit_failure(choice, &video_kind), None);
    }
}

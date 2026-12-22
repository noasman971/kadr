//! How a video track's pictures are stored, as far as decoding cost goes
//! ([`VideoStreamDetails`](crate::VideoStreamDetails)), from what Android's
//! `MediaExtractor` says about the track: its codec type, profile and transfer
//! curve.
//!
//! The FFmpeg backend reads the bit depth and colour subsampling from the pixel
//! format it decodes to. Android's decoders hand over 4:2:0 pictures whatever
//! the file stores, so the Android backend reads them from the profile instead:
//! the 10-bit profiles of H.264, HEVC, VP9 and AV1, and Dolby Vision, are 10 bits
//! per sample, and so is an HDR transfer curve when the profile does not tell the
//! depth; H.264's 4:2:2 and 4:4:4 profiles keep more colour (their depth is not
//! told, and counted as 8 bits). Anything else is counted as 8-bit 4:2:0, the
//! common case, so missing information never makes a file look heavy. Codec names
//! are FFmpeg's, so both backends describe a file alike.
//!
//! [`video_track_to_read`] also chooses which video track of a file is read.

use super::color_tags::{COLOR_TRANSFER_HLG, COLOR_TRANSFER_ST2084};
use crate::backend::ChromaSubsampling;

/// `MediaCodecInfo.CodecProfileLevel.AVCProfileHigh10`.
const AVC_PROFILE_HIGH_10: i32 = 0x10;
/// `MediaCodecInfo.CodecProfileLevel.AVCProfileHigh422`.
const AVC_PROFILE_HIGH_422: i32 = 0x20;
/// `MediaCodecInfo.CodecProfileLevel.AVCProfileHigh444`.
const AVC_PROFILE_HIGH_444: i32 = 0x40;
/// `HEVCProfileMain10`, `HEVCProfileMain10HDR10` and `HEVCProfileMain10HDR10Plus`.
const HEVC_10_BIT_PROFILES: [i32; 3] = [0x2, 0x1000, 0x2000];
/// `VP9Profile2`, `VP9Profile3` and their HDR and HDR10+ variants.
const VP9_10_BIT_PROFILES: [i32; 6] = [0x4, 0x8, 0x1000, 0x2000, 0x4000, 0x8000];
/// `AV1ProfileMain10`, `AV1ProfileMain10HDR10` and `AV1ProfileMain10HDR10Plus`.
const AV1_10_BIT_PROFILES: [i32; 3] = [0x2, 0x1000, 0x2000];

/// `AVCProfileBaseline`, `AVCProfileMain`, `AVCProfileExtended`, `AVCProfileHigh`,
/// `AVCProfileConstrainedBaseline` and `AVCProfileConstrainedHigh`.
const AVC_8_BIT_PROFILES: [i32; 6] = [0x1, 0x2, 0x4, 0x8, 0x1_0000, 0x8_0000];
/// `HEVCProfileMain` and `HEVCProfileMainStill`.
const HEVC_8_BIT_PROFILES: [i32; 2] = [0x1, 0x4];
/// `VP9Profile0` and `VP9Profile1`.
const VP9_8_BIT_PROFILES: [i32; 2] = [0x1, 0x2];
/// `AV1ProfileMain8`.
const AV1_8_BIT_PROFILES: [i32; 1] = [0x1];

/// The codec type of Dolby Vision tracks.
const DOLBY_VISION_MIME_TYPE: &str = "video/dolby-vision";
/// The codec types a Dolby Vision file's second track, for other players, may have.
const PLAIN_MIME_TYPES_BESIDE_DOLBY_VISION: [&str; 3] = ["video/hevc", "video/avc", "video/av01"];

/// Bits per sample of most videos.
const EIGHT_BITS: u8 = 8;
/// Bits per sample of HDR videos and 10-bit profiles.
pub(crate) const TEN_BITS: u8 = 10;

/// FFmpeg's short name for an Android codec type: `"h264"` for `video/avc`,
/// `"hevc"` for `video/hevc`… An unknown type is named without its `video/`.
pub(crate) fn codec_name_for(mime_type: &str) -> String {
    let name = match mime_type {
        "video/avc" => "h264",
        "video/hevc" => "hevc",
        "video/av01" => "av1",
        "video/x-vnd.on2.vp9" => "vp9",
        "video/x-vnd.on2.vp8" => "vp8",
        "video/mp4v-es" => "mpeg4",
        "video/3gpp" => "h263",
        "video/mpeg2" => "mpeg2video",
        DOLBY_VISION_MIME_TYPE => "hevc",
        other => other.strip_prefix("video/").unwrap_or(other),
    };
    name.to_string()
}

/// Which of a file's tracks is its video, from the codec type of each track in
/// order: the first video one. When that is a Dolby Vision track followed by a
/// plain one of HEVC, H.264 or AV1, the plain one is read: Android lists such a
/// file's pictures twice, and few phones decode Dolby Vision. The plain track is
/// ordinary HLG or PQ, which Kadr converts (decision record 0072).
pub(crate) fn video_track_to_read(mime_types: &[Option<String>]) -> Option<usize> {
    let position_of = |is_wanted: &dyn Fn(&str) -> bool| {
        mime_types
            .iter()
            .position(|mime_type| mime_type.as_deref().is_some_and(is_wanted))
    };
    let first_video = position_of(&|mime_type| mime_type.starts_with("video/"))?;
    if mime_types[first_video].as_deref() != Some(DOLBY_VISION_MIME_TYPE) {
        return Some(first_video);
    }
    let plain_video =
        position_of(&|mime_type| PLAIN_MIME_TYPES_BESIDE_DOLBY_VISION.contains(&mime_type));
    plain_video.or(Some(first_video))
}

/// Bits per colour sample a track's `profile` entry tells; `None` when it is
/// missing or does not tell.
pub(crate) fn profile_bit_depth(mime_type: &str, profile: Option<i32>) -> Option<u8> {
    let (eight_bit_profiles, ten_bit_profiles): (&[i32], &[i32]) = match mime_type {
        DOLBY_VISION_MIME_TYPE => return Some(TEN_BITS),
        "video/avc" => (&AVC_8_BIT_PROFILES, &[AVC_PROFILE_HIGH_10]),
        "video/hevc" => (&HEVC_8_BIT_PROFILES, &HEVC_10_BIT_PROFILES),
        "video/x-vnd.on2.vp9" => (&VP9_8_BIT_PROFILES, &VP9_10_BIT_PROFILES),
        "video/av01" => (&AV1_8_BIT_PROFILES, &AV1_10_BIT_PROFILES),
        _ => return None,
    };
    let profile = profile?;
    if ten_bit_profiles.contains(&profile) {
        Some(TEN_BITS)
    } else if eight_bit_profiles.contains(&profile) {
        Some(EIGHT_BITS)
    } else {
        None
    }
}

/// Bits per colour sample and colour subsampling of a track, from its codec
/// type, its `profile` entry and its `color-transfer` entry, when present.
pub(crate) fn sample_layout_for(
    mime_type: &str,
    profile: Option<i32>,
    color_transfer: Option<i32>,
) -> (u8, ChromaSubsampling) {
    let is_hdr = matches!(
        color_transfer,
        Some(COLOR_TRANSFER_ST2084 | COLOR_TRANSFER_HLG)
    );
    let assumed_depth = if is_hdr { TEN_BITS } else { EIGHT_BITS };
    let bits_per_sample = profile_bit_depth(mime_type, profile).unwrap_or(assumed_depth);
    let chroma_subsampling = match (mime_type, profile) {
        ("video/avc", Some(AVC_PROFILE_HIGH_422)) => ChromaSubsampling::Yuv422,
        ("video/avc", Some(AVC_PROFILE_HIGH_444)) => ChromaSubsampling::Yuv444,
        _ => ChromaSubsampling::Yuv420,
    };
    (bits_per_sample, chroma_subsampling)
}

/// A file's average bit rate: its size over its duration.
pub(crate) fn average_bit_rate(
    file_size_in_bytes: u64,
    duration_in_microseconds: i64,
) -> Option<u64> {
    const BITS_PER_BYTE: u128 = 8;
    const MICROSECONDS_PER_SECOND: u128 = 1_000_000;
    let duration = u128::try_from(duration_in_microseconds)
        .ok()
        .filter(|duration| *duration > 0)?;
    let bits_per_second =
        u128::from(file_size_in_bytes) * BITS_PER_BYTE * MICROSECONDS_PER_SECOND / duration;
    u64::try_from(bits_per_second).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_names_are_ffmpegs() {
        assert_eq!(codec_name_for("video/avc"), "h264");
        assert_eq!(codec_name_for("video/hevc"), "hevc");
        assert_eq!(codec_name_for("video/av01"), "av1");
        assert_eq!(codec_name_for("video/x-vnd.on2.vp9"), "vp9");
        assert_eq!(codec_name_for("video/dolby-vision"), "hevc");
        assert_eq!(codec_name_for("video/something-new"), "something-new");
    }

    #[test]
    fn ten_bit_profiles_are_ten_bits_and_so_are_hdr_curves_without_a_profile() {
        let hevc_main = 0x1;
        assert_eq!(
            sample_layout_for("video/hevc", Some(hevc_main), None),
            (8, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_for("video/hevc", Some(0x2), None),
            (10, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_for("video/hevc", None, Some(COLOR_TRANSFER_HLG)),
            (10, ChromaSubsampling::Yuv420)
        );
        // An HDR video encoded again with 8 bits, its tags kept.
        assert_eq!(
            sample_layout_for("video/hevc", Some(hevc_main), Some(COLOR_TRANSFER_HLG)),
            (8, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_for("video/x-vnd.on2.vp9", Some(0x4), None).0,
            10
        );
        assert_eq!(sample_layout_for("video/av01", Some(0x2), None).0, 10);
        assert_eq!(sample_layout_for("video/dolby-vision", None, None).0, 10);
        // The same number means another profile for another codec: AV1's
        // Main 8 is 0x1, H.264's Baseline is 0x1, VP9's Profile 1 (8-bit) is 0x2.
        assert_eq!(sample_layout_for("video/av01", Some(0x1), None).0, 8);
        assert_eq!(
            sample_layout_for("video/x-vnd.on2.vp9", Some(0x2), None).0,
            8
        );
    }

    #[test]
    fn a_dolby_vision_files_plain_track_is_read() {
        let track_read = |mime_types: &[&str]| {
            let mime_types: Vec<Option<String>> = mime_types
                .iter()
                .map(|mime_type| (!mime_type.is_empty()).then(|| (*mime_type).to_string()))
                .collect();
            video_track_to_read(&mime_types)
        };
        let dolby_vision = "video/dolby-vision";
        assert_eq!(track_read(&["audio/mp4a-latm", "video/hevc"]), Some(1));
        assert_eq!(track_read(&["", "video/avc", "video/hevc"]), Some(1));
        // An iPhone's file, as Android lists it.
        assert_eq!(
            track_read(&[dolby_vision, "audio/mp4a-latm", "video/hevc"]),
            Some(2)
        );
        assert_eq!(track_read(&[dolby_vision, "video/avc"]), Some(1));
        assert_eq!(track_read(&[dolby_vision, "video/av01"]), Some(1));
        // Nothing else to read: the phone may decode Dolby Vision.
        assert_eq!(track_read(&[dolby_vision, "audio/mp4a-latm"]), Some(0));
        assert_eq!(track_read(&[dolby_vision, dolby_vision]), Some(0));
        assert_eq!(track_read(&["audio/mp4a-latm"]), None);
    }

    #[test]
    fn h264_profiles_tell_the_colour_subsampling() {
        let high = 0x8;
        assert_eq!(
            sample_layout_for("video/avc", Some(high), None),
            (8, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_for("video/avc", Some(AVC_PROFILE_HIGH_10), None),
            (10, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_for("video/avc", Some(AVC_PROFILE_HIGH_422), None),
            (8, ChromaSubsampling::Yuv422)
        );
        assert_eq!(
            sample_layout_for("video/avc", Some(AVC_PROFILE_HIGH_444), None),
            (8, ChromaSubsampling::Yuv444)
        );
        assert_eq!(
            sample_layout_for("video/avc", None, None),
            (8, ChromaSubsampling::Yuv420)
        );
    }

    #[test]
    fn the_average_bit_rate_is_the_size_over_the_duration() {
        assert_eq!(average_bit_rate(1_000_000, 2_000_000), Some(4_000_000));
        assert_eq!(average_bit_rate(1_000, 0), None);
        assert_eq!(average_bit_rate(1_000, -5), None);
    }
}

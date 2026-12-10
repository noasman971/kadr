//! What an export can be written as: the video codec, how much the pictures
//! are compressed, the sound-only formats, and what a backend can write on
//! this machine (decision records 0100 and 0102).

use kadr_core::time::FrameRate;

use crate::backend::VideoEncoderPreference;

/// The compression format of an exported video's pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoCodec {
    /// H.264 (AVC): plays everywhere. The default.
    #[default]
    H264,
    /// HEVC (H.265): about 40 % smaller than H.264 for the same pictures;
    /// plays on recent phones, computers and televisions.
    Hevc,
}

/// Bits HEVC needs for the pictures H.264 writes in one bit.
const HEVC_BITS_PER_H264_BIT: f64 = 0.6;

impl VideoCodec {
    /// Every codec, the default first.
    pub const ALL: [Self; 2] = [Self::H264, Self::Hevc];

    /// Its usual name, for messages: `"H.264"`, `"HEVC"`.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
        }
    }

    /// How many bits it spends on what H.264 writes in one.
    pub const fn bits_per_h264_bit(self) -> f64 {
        match self {
            Self::H264 => 1.0,
            Self::Hevc => HEVC_BITS_PER_H264_BIT,
        }
    }
}

/// How much an export's pictures are compressed.
///
/// The named levels are a bit rate per pixel for the encoders driven by bit
/// rate (hardware ones, MediaCodec), and a constant quality for the software
/// encoders that have one (libx264, libx265); a custom bit rate drives every
/// encoder by bit rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoQuality {
    /// A smaller file, softer pictures: for messages and quick sharing.
    Smaller,
    /// The balance most videos need. The default.
    #[default]
    Recommended,
    /// Sharper pictures in a larger file: to keep, or to edit again.
    Higher,
    /// An average bit rate chosen by the user.
    CustomBitRate {
        /// The video's average bit rate, in bits per second (sound not included).
        bits_per_second: u64,
    },
}

/// H.264 bits per pixel and frame of each named level: about 3, 6 and
/// 12 Mbit/s for 1080p at 30 fps.
const SMALLER_BITS_PER_PIXEL: f64 = 0.05;
const RECOMMENDED_BITS_PER_PIXEL: f64 = 0.1;
const HIGHER_BITS_PER_PIXEL: f64 = 0.2;
/// The lowest bit rate a named level gives (tiny pictures still need some).
const MINIMUM_NAMED_LEVEL_BITS_PER_SECOND: f64 = 500_000.0;

impl VideoQuality {
    /// The lowest custom bit rate: 0.1 Mbit/s.
    pub const MINIMUM_CUSTOM_BITS_PER_SECOND: u64 = 100_000;
    /// The highest custom bit rate: 200 Mbit/s, past what hardware encoders take.
    pub const MAXIMUM_CUSTOM_BITS_PER_SECOND: u64 = 200_000_000;

    /// The video's average bit rate at this quality, in bits per second, for
    /// pictures of `width_in_pixels` × `height_in_pixels` at `frame_rate`: what
    /// encoders driven by bit rate are given, and an estimate of what the
    /// others write.
    pub fn video_bits_per_second(
        self,
        codec: VideoCodec,
        width_in_pixels: u32,
        height_in_pixels: u32,
        frame_rate: FrameRate,
    ) -> u64 {
        let bits_per_pixel = match self {
            Self::Smaller => SMALLER_BITS_PER_PIXEL,
            Self::Recommended => RECOMMENDED_BITS_PER_PIXEL,
            Self::Higher => HIGHER_BITS_PER_PIXEL,
            Self::CustomBitRate { bits_per_second } => return bits_per_second,
        };
        let pixels_per_second = f64::from(width_in_pixels)
            * f64::from(height_in_pixels)
            * frame_rate.as_frames_per_second();
        let bits_per_second = (pixels_per_second * bits_per_pixel * codec.bits_per_h264_bit())
            .max(MINIMUM_NAMED_LEVEL_BITS_PER_SECOND);
        bits_per_second.round() as u64
    }

    /// Whether this is a bit rate chosen by the user.
    pub const fn is_custom_bit_rate(self) -> bool {
        matches!(self, Self::CustomBitRate { .. })
    }

    /// Why a custom bit rate is refused, in plain words; `None` when it is
    /// accepted (named levels always are).
    pub fn problem(self) -> Option<String> {
        let Self::CustomBitRate { bits_per_second } = self else {
            return None;
        };
        let accepted = Self::MINIMUM_CUSTOM_BITS_PER_SECOND..=Self::MAXIMUM_CUSTOM_BITS_PER_SECOND;
        (!accepted.contains(&bits_per_second)).then(|| {
            format!(
                "a video bit rate of {} Mbit/s is outside what Kadr exports (from {} to {} Mbit/s)",
                megabits(bits_per_second),
                megabits(Self::MINIMUM_CUSTOM_BITS_PER_SECOND),
                megabits(Self::MAXIMUM_CUSTOM_BITS_PER_SECOND)
            )
        })
    }
}

/// Bits per second in megabits, for messages.
fn megabits(bits_per_second: u64) -> f64 {
    bits_per_second as f64 / 1_000_000.0
}

/// A file holding only the sound of an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundFileFormat {
    /// AAC in an MPEG-4 audio file (`.m4a`): small, plays everywhere.
    AacInM4a,
    /// Uncompressed 16-bit PCM in a WAV file (`.wav`): the exact sound, about
    /// eight times larger.
    Wav,
    /// MP3 (`.mp3`), when the FFmpeg build has an MP3 encoder (libmp3lame).
    Mp3,
}

/// AAC bit rate for stereo, as in exported videos.
pub const AAC_BITS_PER_SECOND: u64 = 192_000;
/// MP3 bit rate for stereo: MP3 needs more than AAC for the same sound.
pub const MP3_BITS_PER_SECOND: u64 = 256_000;
/// Bits per sample of each channel in WAV files.
pub const WAV_BITS_PER_SAMPLE: u16 = 16;

impl SoundFileFormat {
    /// Every format, the default first.
    pub const ALL: [Self; 3] = [Self::AacInM4a, Self::Wav, Self::Mp3];

    /// The file name extension, without the dot.
    pub const fn file_extension(self) -> &'static str {
        match self {
            Self::AacInM4a => "m4a",
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
        }
    }

    /// Its usual name, for messages.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AacInM4a => "AAC (.m4a)",
            Self::Wav => "WAV",
            Self::Mp3 => "MP3",
        }
    }

    /// The sound's bit rate in stereo at `sample_rate_in_hertz`, for size estimates.
    pub fn bits_per_second(self, sample_rate_in_hertz: u32) -> u64 {
        match self {
            Self::AacInM4a => AAC_BITS_PER_SECOND,
            Self::Mp3 => MP3_BITS_PER_SECOND,
            Self::Wav => u64::from(sample_rate_in_hertz) * 2 * u64::from(WAV_BITS_PER_SAMPLE),
        }
    }
}

/// Which encoders of one video codec work on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoEncoderSupport {
    /// The codec.
    pub codec: VideoCodec,
    /// The encoders that started here, in the order exports try them
    /// (hardware ones first).
    pub working_encoder_names: Vec<String>,
    /// The software encoder among them, used when hardware encoding is off.
    pub software_encoder_name: Option<String>,
    /// What is missing, in plain words, when no software encoder works (for
    /// example "this FFmpeg build has no libx265").
    pub missing_software_encoder: Option<String>,
}

impl VideoEncoderSupport {
    /// The encoder an export with `preference` would use, if any.
    pub fn encoder_name_for(&self, preference: VideoEncoderPreference) -> Option<&str> {
        match preference {
            VideoEncoderPreference::HardwareFirst => {
                self.working_encoder_names.first().map(String::as_str)
            }
            VideoEncoderPreference::SoftwareOnly => self.software_encoder_name.as_deref(),
        }
    }

    /// Why an export in this codec with `preference` cannot be written here,
    /// in plain words; `None` when it can.
    pub fn unavailability_reason(&self, preference: VideoEncoderPreference) -> Option<String> {
        if self.encoder_name_for(preference).is_some() {
            return None;
        }
        let codec = self.codec.display_name();
        let missing = self
            .missing_software_encoder
            .clone()
            .unwrap_or_else(|| format!("no software {codec} encoder works"));
        Some(match preference {
            VideoEncoderPreference::HardwareFirst => format!(
                "{codec} is not available here: no hardware {codec} encoder works, and {missing}"
            ),
            VideoEncoderPreference::SoftwareOnly => format!(
                "{codec} has no software encoder here ({missing}); turn hardware encoding \
                 back on to use {}",
                self.working_encoder_names.join(", ")
            ),
        })
    }
}

/// What a media backend can export on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportCapabilities {
    /// One entry per video codec.
    pub video_encoders: Vec<VideoEncoderSupport>,
    /// The sound-only formats it writes, the others being refused.
    pub sound_file_formats: Vec<SoundFileFormat>,
}

impl ExportCapabilities {
    /// What a backend that says nothing more can write: H.264 with its own
    /// encoder, and WAV sound (written in Rust by every backend).
    pub fn h264_only(encoder_name: &str) -> Self {
        Self {
            video_encoders: vec![
                VideoEncoderSupport {
                    codec: VideoCodec::H264,
                    working_encoder_names: vec![encoder_name.to_string()],
                    software_encoder_name: Some(encoder_name.to_string()),
                    missing_software_encoder: None,
                },
                VideoEncoderSupport {
                    codec: VideoCodec::Hevc,
                    working_encoder_names: Vec::new(),
                    software_encoder_name: None,
                    missing_software_encoder: Some(
                        "this media backend cannot write HEVC".to_string(),
                    ),
                },
            ],
            sound_file_formats: vec![SoundFileFormat::Wav],
        }
    }

    /// The encoders of `codec`.
    pub fn video_encoder_support(&self, codec: VideoCodec) -> Option<&VideoEncoderSupport> {
        self.video_encoders
            .iter()
            .find(|support| support.codec == codec)
    }

    /// Why a video in `codec` with `preference` cannot be exported here, or
    /// `None` when it can.
    pub fn video_unavailability_reason(
        &self,
        codec: VideoCodec,
        preference: VideoEncoderPreference,
    ) -> Option<String> {
        match self.video_encoder_support(codec) {
            Some(support) => support.unavailability_reason(preference),
            None => Some(format!(
                "{} is not available here: this media backend cannot write it",
                codec.display_name()
            )),
        }
    }

    /// Why sound alone cannot be written as `format` here, or `None` when it can.
    pub fn sound_unavailability_reason(&self, format: SoundFileFormat) -> Option<String> {
        if self.sound_file_formats.contains(&format) {
            return None;
        }
        Some(match format {
            SoundFileFormat::Mp3 => "MP3 is not available here: Kadr has no MP3 encoder on \
                                     this device (an FFmpeg build without libmp3lame, or \
                                     Android, which has none); choose AAC (.m4a) or WAV"
                .to_string(),
            other => format!(
                "{} is not available here: this media backend cannot write it",
                other.display_name()
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_levels_scale_with_the_picture_and_the_codec() {
        let recommended = VideoQuality::Recommended.video_bits_per_second(
            VideoCodec::H264,
            1920,
            1080,
            FrameRate::FPS_30,
        );
        assert_eq!(recommended, 6_220_800);
        let smaller = VideoQuality::Smaller.video_bits_per_second(
            VideoCodec::H264,
            1920,
            1080,
            FrameRate::FPS_30,
        );
        let higher = VideoQuality::Higher.video_bits_per_second(
            VideoCodec::H264,
            1920,
            1080,
            FrameRate::FPS_30,
        );
        assert!(smaller < recommended && recommended < higher);
        let hevc = VideoQuality::Recommended.video_bits_per_second(
            VideoCodec::Hevc,
            1920,
            1080,
            FrameRate::FPS_30,
        );
        assert_eq!(hevc, 3_732_480);
        let tiny = VideoQuality::Smaller.video_bits_per_second(
            VideoCodec::Hevc,
            64,
            64,
            FrameRate::FPS_30,
        );
        assert_eq!(tiny, 500_000);
    }

    #[test]
    fn a_custom_bit_rate_is_used_as_it_is_within_bounds() {
        let custom = VideoQuality::CustomBitRate {
            bits_per_second: 8_000_000,
        };
        assert_eq!(
            custom.video_bits_per_second(VideoCodec::Hevc, 3840, 2160, FrameRate::FPS_60),
            8_000_000
        );
        assert_eq!(custom.problem(), None);
        let too_high = VideoQuality::CustomBitRate {
            bits_per_second: 500_000_000,
        };
        let problem = too_high.problem().unwrap();
        assert!(problem.contains("500 Mbit/s"), "{problem}");
        assert_eq!(VideoQuality::Higher.problem(), None);
    }

    #[test]
    fn sound_bit_rates_give_file_size_estimates() {
        assert_eq!(SoundFileFormat::Wav.bits_per_second(48_000), 1_536_000);
        assert_eq!(SoundFileFormat::AacInM4a.bits_per_second(48_000), 192_000);
        assert_eq!(SoundFileFormat::Mp3.file_extension(), "mp3");
    }

    #[test]
    fn a_missing_codec_says_why_and_what_to_do() {
        let capabilities = ExportCapabilities {
            video_encoders: vec![VideoEncoderSupport {
                codec: VideoCodec::Hevc,
                working_encoder_names: vec!["hevc_nvenc".to_string()],
                software_encoder_name: None,
                missing_software_encoder: Some("this FFmpeg build has no libx265".to_string()),
            }],
            sound_file_formats: vec![SoundFileFormat::Wav],
        };
        assert_eq!(
            capabilities.video_unavailability_reason(
                VideoCodec::Hevc,
                VideoEncoderPreference::HardwareFirst
            ),
            None
        );
        let software_only = capabilities
            .video_unavailability_reason(VideoCodec::Hevc, VideoEncoderPreference::SoftwareOnly)
            .unwrap();
        assert!(software_only.contains("libx265"), "{software_only}");
        assert!(software_only.contains("hevc_nvenc"), "{software_only}");
        let mp3 = capabilities
            .sound_unavailability_reason(SoundFileFormat::Mp3)
            .unwrap();
        assert!(mp3.contains("libmp3lame"), "{mp3}");
        assert_eq!(
            capabilities.sound_unavailability_reason(SoundFileFormat::Wav),
            None
        );
    }
}

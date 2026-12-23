//! What the log says of each video opened: what the file and the phone's decoder
//! announce, and how Kadr reads the pictures.
//!
//! Whether a video's colours are right cannot be told from the picture alone: an
//! ordinary video, an HDR one decoded with 8 bits, and a decoder that announces
//! other colours than the file look alike. One line per opened video tells them
//! apart, for the app to log
//! ([`MediaBackend::report_opened_videos_to`](crate::MediaBackend::report_opened_videos_to)).
//! It holds no file name and nothing else about the user's files than their format.
//!
//! The numbers are Android's own (`MediaFormat`, `MediaCodecInfo`), 0 or `-` when
//! not said.

use std::fmt;
use std::sync::OnceLock;

use super::color_tags::{ColorEntries, PictureColors};
use super::ten_bit_decoding::{RequestedDepth, VideoKind};
use crate::error::MediaError;

/// What a decoder's format says of the pictures it gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DescribedOutput {
    /// `color-format`.
    pub(crate) color_format: Option<i32>,
    /// `android._color-format`.
    pub(crate) byte_buffer_color_format: Option<i32>,
    /// Whether an `image-data` structure describes the layout.
    pub(crate) has_image_data: bool,
    /// The colour entries.
    pub(crate) colors: ColorEntries,
}

/// How one opened video is read.
#[derive(Debug, Clone)]
pub(crate) struct ReadingReport {
    /// Whether the file is a proxy Kadr made.
    pub(crate) is_proxy: bool,
    /// The track's codec type and profile.
    pub(crate) video_kind: VideoKind,
    /// The size the track says.
    pub(crate) stored_size: (u32, u32),
    /// The track's colour entries.
    pub(crate) track_colors: ColorEntries,
    /// The depth the decoder was first asked for.
    pub(crate) first_depth_asked: RequestedDepth,
    /// The depth it was last asked for: the one the pictures come from.
    pub(crate) depth_used: RequestedDepth,
    /// Why 10 bits were given up, when they were: here, or for an earlier video of
    /// the same kind when 8 were asked for first.
    pub(crate) ten_bit_failure: Option<String>,
    /// Why the phone's decoder was given up for Android's own, when it was.
    pub(crate) phone_decoder_failure: Option<String>,
    /// The decoder's name, when Android gives it.
    pub(crate) decoder_name: Option<String>,
    /// What the decoder said of its pictures, if it got that far.
    pub(crate) output: Option<DescribedOutput>,
    /// Whether the GPU reads the pictures where the decoder leaves them.
    pub(crate) is_read_by_the_gpu: bool,
    /// Why it does not, when it was asked to.
    pub(crate) gpu_failure: Option<String>,
    /// What Kadr takes the pictures' values for, if a picture came.
    pub(crate) picture_colors: Option<PictureColors>,
    /// Why no picture came, when none did.
    pub(crate) failure: Option<String>,
}

impl fmt::Display for ReadingReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (width, height) = self.stored_size;
        write!(
            formatter,
            "{} opened: {}, profile {}, {width}x{height}, {}",
            if self.is_proxy { "proxy" } else { "video" },
            self.video_kind.mime_type,
            NumberOrDash(self.video_kind.profile),
            DisplayedColors(self.track_colors),
        )?;
        write!(
            formatter,
            "; decoder {}, asked for {}, read with {}",
            self.decoder_name.as_deref().unwrap_or("-"),
            self.first_depth_asked,
            self.depth_used,
        )?;
        if let Some(reason) = &self.ten_bit_failure {
            write!(formatter, " (10 bits given up: {reason})")?;
        }
        if let Some(reason) = &self.phone_decoder_failure {
            write!(formatter, " (the phone's decoder given up: {reason})")?;
        }
        if let Some(output) = &self.output {
            write!(
                formatter,
                "; pictures: color-format {}, android._color-format {}, image-data {}, {}",
                NumberOrDash(output.color_format),
                NumberOrDash(output.byte_buffer_color_format),
                if output.has_image_data { "yes" } else { "no" },
                DisplayedColors(output.colors),
            )?;
        }
        if self.is_read_by_the_gpu {
            write!(formatter, "; read by the GPU")?;
        }
        if let Some(reason) = &self.gpu_failure {
            write!(formatter, "; not read by the GPU: {reason}")?;
        }
        match self.picture_colors {
            Some(PictureColors {
                to_convert: Some(colors),
                ..
            }) => write!(
                formatter,
                "; converted to SDR from {:?}, matrix {:?}, primaries {:?}, {:?}",
                colors.transfer, colors.matrix, colors.primaries, colors.range
            )?,
            Some(PictureColors { color_space, .. }) => write!(
                formatter,
                "; shown as {:?}, {:?}",
                color_space.matrix, color_space.range
            )?,
            None => {}
        }
        if let Some(reason) = &self.failure {
            write!(formatter, "; failed: {reason}")?;
        }
        Ok(())
    }
}

/// An entry's number, or a dash when it is missing.
struct NumberOrDash(Option<i32>);

impl fmt::Display for NumberOrDash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(number) => write!(formatter, "{number}"),
            None => formatter.write_str("-"),
        }
    }
}

/// Colour entries as the report writes them.
struct DisplayedColors(ColorEntries);

impl fmt::Display for DisplayedColors {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "standard {}, range {}, transfer {}",
            NumberOrDash(self.0.standard),
            NumberOrDash(self.0.range),
            NumberOrDash(self.0.transfer),
        )
    }
}

/// Why `error` happened, without the file it names: a path tells who the user is.
pub(crate) fn reason_without_path(error: &MediaError) -> String {
    match error {
        MediaError::DecodingFailed { reason, .. } | MediaError::CannotOpenFile { reason, .. } => {
            reason.clone()
        }
        _ => "another error".to_string(),
    }
}

/// Where the reports go: nowhere until the app says so.
static REPORT_LISTENER: OnceLock<fn(&str)> = OnceLock::new();

/// Gives the report of every video opened from now on to `write_line`, for the
/// whole program. Only the first call counts.
pub(crate) fn send_reports_to(write_line: fn(&str)) {
    // A second listener would only repeat the lines.
    let _ = REPORT_LISTENER.set(write_line);
}

/// Sends `report` to the app's log, if it asked for the reports.
pub(crate) fn send(report: &ReadingReport) {
    send_line(&report.to_string());
}

/// Sends a line about the videos read to the app's log, if it asked for the
/// reports. It never names a file.
pub(crate) fn send_line(line: &str) {
    if let Some(write_line) = REPORT_LISTENER.get() {
        write_line(line);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::color_tags::picture_colors_for;
    use super::*;

    const HLG_TRACK: ColorEntries = ColorEntries {
        standard: Some(6),
        range: Some(2),
        transfer: Some(7),
    };

    fn hdr_report() -> ReadingReport {
        let output = DescribedOutput {
            color_format: Some(54),
            byte_buffer_color_format: None,
            has_image_data: true,
            colors: HLG_TRACK,
        };
        ReadingReport {
            is_proxy: false,
            video_kind: VideoKind {
                mime_type: "video/hevc".to_string(),
                profile: Some(2),
            },
            stored_size: (3840, 2160),
            track_colors: HLG_TRACK,
            first_depth_asked: RequestedDepth::TenBits,
            depth_used: RequestedDepth::TenBits,
            ten_bit_failure: None,
            phone_decoder_failure: None,
            decoder_name: Some("c2.qti.hevc.decoder".to_string()),
            output: Some(output),
            is_read_by_the_gpu: false,
            gpu_failure: None,
            picture_colors: Some(picture_colors_for(
                output.colors,
                HLG_TRACK,
                true,
                (3840, 2160),
            )),
            failure: None,
        }
    }

    #[test]
    fn an_hdr_video_is_told_from_the_track_to_the_conversion() {
        assert_eq!(
            hdr_report().to_string(),
            "video opened: video/hevc, profile 2, 3840x2160, standard 6, range 2, transfer 7; \
             decoder c2.qti.hevc.decoder, asked for 10 bits, read with 10 bits; \
             pictures: color-format 54, android._color-format -, image-data yes, \
             standard 6, range 2, transfer 7; \
             converted to SDR from Hlg, matrix Bt2020, primaries Bt2020, Limited"
        );
    }

    #[test]
    fn an_attempt_given_up_says_why() {
        let silent = ColorEntries::default();
        let report = ReadingReport {
            is_proxy: true,
            stored_size: (640, 480),
            track_colors: silent,
            depth_used: RequestedDepth::EightBits,
            ten_bit_failure: Some("starting the decoder: Unknown".to_string()),
            decoder_name: None,
            output: Some(DescribedOutput::default()),
            is_read_by_the_gpu: false,
            gpu_failure: None,
            picture_colors: Some(picture_colors_for(silent, silent, false, (640, 480))),
            ..hdr_report()
        };
        assert_eq!(
            report.to_string(),
            "proxy opened: video/hevc, profile 2, 640x480, standard -, range -, transfer -; \
             decoder -, asked for 10 bits, read with 8 bits \
             (10 bits given up: starting the decoder: Unknown); \
             pictures: color-format -, android._color-format -, image-data no, \
             standard -, range -, transfer -; shown as Bt601, Limited"
        );
        let failed = ReadingReport {
            output: None,
            is_read_by_the_gpu: false,
            gpu_failure: None,
            picture_colors: None,
            failure: Some("the codec stopped responding".to_string()),
            ..hdr_report()
        };
        assert!(
            failed
                .to_string()
                .ends_with("read with 10 bits; failed: the codec stopped responding")
        );
    }

    #[test]
    fn a_video_read_in_software_says_why() {
        let report = ReadingReport {
            phone_decoder_failure: Some("waiting for the decoder: ErrorUnknown".to_string()),
            decoder_name: Some("c2.android.hevc.decoder".to_string()),
            ..hdr_report()
        };
        assert!(report.to_string().contains(
            "decoder c2.android.hevc.decoder, asked for 10 bits, read with 10 bits \
             (the phone's decoder given up: waiting for the decoder: ErrorUnknown); pictures:"
        ));
    }

    #[test]
    fn errors_are_told_without_the_file() {
        let error = MediaError::DecodingFailed {
            file_path: PathBuf::from("/storage/emulated/0/Someone's holiday.mp4"),
            reason: "starting the decoder".to_string(),
        };
        assert_eq!(reason_without_path(&error), "starting the decoder");
        let error = MediaError::NoVideoStream {
            file_path: PathBuf::from("/storage/emulated/0/Someone's holiday.mp4"),
        };
        assert!(!reason_without_path(&error).contains("holiday"));
    }
}

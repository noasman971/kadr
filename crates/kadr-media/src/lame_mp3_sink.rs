//! Writing sound into an MP3 file with LAME, compiled into Kadr (decision
//! record 0126): the MediaCodec backend's MP3, since Android has no MP3
//! encoder.
//!
//! The file is MP3 frames and nothing else, as FFmpeg's `mp3` muxer writes
//! them with libmp3lame: 256 kbit/s constant bit rate in joint stereo, and a
//! first frame holding LAME's "Info" tag. That tag gives players the exact
//! length and LAME's delay and padding, so the sound starts and ends where
//! the timeline's does (gapless playback). Its frame is a placeholder while
//! encoding, filled in by [`SoundExportSink::finish`].

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use mp3lame_encoder::{
    Bitrate, Builder, Encoder, FlushGap, InterleavedPcm, Mode, Quality, max_required_buffer_size,
};

use crate::audio_buffer::{AudioBuffer, STEREO_CHANNEL_COUNT};
use crate::backend::{SoundExportSink, SoundExportSinkSettings};
use crate::error::MediaError;
use crate::export_formats::MP3_BITS_PER_SECOND;

/// The name reported as the encoder.
const LAME_ENCODER_NAME: &str = "lame";
/// MP3's sample rates, the highest first: MPEG-1 (32 kbit/s to 320 kbit/s),
/// then MPEG-2 and MPEG-2.5 (8 kbit/s to 160 kbit/s).
const MPEG_1_SAMPLE_RATES_IN_HERTZ: [u32; 3] = [48_000, 44_100, 32_000];
const LOWER_SAMPLE_RATES_IN_HERTZ: [u32; 6] = [24_000, 22_050, 16_000, 12_000, 11_025, 8_000];
/// The highest bit rate MPEG-2 and MPEG-2.5 allow.
const LOWER_SAMPLE_RATES_BIT_RATE: Bitrate = Bitrate::Kbps160;
/// LAME's quality setting: 2 is its "high quality" (`-h`), FFmpeg's
/// libmp3lame default is 3; at 256 kbit/s the difference is in the encoding
/// time, a few times faster than real time on a phone.
const LAME_QUALITY: Quality = Quality::NearBest;

/// An MP3 file being written.
pub(crate) struct LameMp3SoundSink {
    output_path: PathBuf,
    writer: BufWriter<File>,
    encoder: Encoder,
    sample_rate_in_hertz: u32,
    encoded_bytes: Vec<u8>,
}

fn writing_failure(output_path: &Path, error: impl std::fmt::Display) -> MediaError {
    MediaError::EncodingFailed {
        file_path: output_path.to_path_buf(),
        reason: error.to_string(),
    }
}

/// The sample rate the MP3 file is written at for sound at
/// `input_rate_in_hertz`: the same when MP3 has it, otherwise the MPEG-1 rate
/// it divides into (88.2 kHz and 176.4 kHz give 44.1 kHz, 96 kHz and 192 kHz
/// give 48 kHz), which LAME resamples to.
fn mp3_sample_rate_for(input_rate_in_hertz: u32) -> u32 {
    if MPEG_1_SAMPLE_RATES_IN_HERTZ.contains(&input_rate_in_hertz)
        || LOWER_SAMPLE_RATES_IN_HERTZ.contains(&input_rate_in_hertz)
    {
        return input_rate_in_hertz;
    }
    MPEG_1_SAMPLE_RATES_IN_HERTZ
        .into_iter()
        .find(|rate| input_rate_in_hertz.is_multiple_of(*rate))
        .unwrap_or(MPEG_1_SAMPLE_RATES_IN_HERTZ[0])
}

/// The bit rate of an MP3 file at `mp3_rate_in_hertz`: Kadr's 256 kbit/s,
/// or the most the lower rates allow.
fn bit_rate_for(mp3_rate_in_hertz: u32) -> Bitrate {
    if MPEG_1_SAMPLE_RATES_IN_HERTZ.contains(&mp3_rate_in_hertz) {
        debug_assert_eq!(MP3_BITS_PER_SECOND, 256_000);
        Bitrate::Kbps256
    } else {
        LOWER_SAMPLE_RATES_BIT_RATE
    }
}

/// LAME set up for stereo sound at `sample_rate_in_hertz`.
fn start_encoder(sample_rate_in_hertz: u32) -> Result<Encoder, String> {
    let mp3_rate = mp3_sample_rate_for(sample_rate_in_hertz);
    let mut builder = Builder::new().ok_or("LAME could not be started (out of memory)")?;
    let describe = |step: &str, error: mp3lame_encoder::BuildError| format!("{step}: {error}");
    builder
        .set_num_channels(STEREO_CHANNEL_COUNT as u8)
        .map_err(|error| describe("setting two channels", error))?;
    builder
        .set_sample_rate(sample_rate_in_hertz)
        .map_err(|error| describe("setting the sample rate", error))?;
    builder
        .set_output_sample_rate(NonZeroU32::new(mp3_rate))
        .map_err(|error| describe("setting the MP3 sample rate", error))?;
    builder
        .set_brate(bit_rate_for(mp3_rate))
        .map_err(|error| describe("setting the bit rate", error))?;
    builder
        .set_mode(Mode::JointStereo)
        .map_err(|error| describe("setting joint stereo", error))?;
    builder
        .set_quality(LAME_QUALITY)
        .map_err(|error| describe("setting the quality", error))?;
    builder
        .set_to_write_vbr_tag(true)
        .map_err(|error| describe("asking for the Info tag", error))?;
    builder
        .build()
        .map_err(|error| describe("starting LAME", error))
}

impl LameMp3SoundSink {
    /// Creates the file and starts LAME.
    pub(crate) fn create(settings: &SoundExportSinkSettings) -> Result<Self, MediaError> {
        if settings.audio_sample_rate_in_hertz == 0 {
            return Err(MediaError::InvalidRequest {
                reason: "the audio sample rate is zero".to_string(),
            });
        }
        let output_path = settings.output_path.clone();
        let encoder = start_encoder(settings.audio_sample_rate_in_hertz)
            .map_err(|reason| writing_failure(&output_path, reason))?;
        let file =
            File::create(&output_path).map_err(|error| writing_failure(&output_path, error))?;
        Ok(Self {
            output_path,
            writer: BufWriter::new(file),
            encoder,
            sample_rate_in_hertz: settings.audio_sample_rate_in_hertz,
            encoded_bytes: Vec::new(),
        })
    }

    /// Writes what LAME gave since the last call.
    fn write_encoded_bytes(&mut self) -> Result<(), MediaError> {
        self.writer
            .write_all(&self.encoded_bytes)
            .map_err(|error| writing_failure(&self.output_path, error))?;
        self.encoded_bytes.clear();
        Ok(())
    }
}

impl SoundExportSink for LameMp3SoundSink {
    fn encoder_name(&self) -> &str {
        LAME_ENCODER_NAME
    }

    fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        if audio.sample_rate_in_hertz() != self.sample_rate_in_hertz {
            return Err(MediaError::InvalidRequest {
                reason: format!(
                    "the sound is at {} Hz but the file expects {} Hz",
                    audio.sample_rate_in_hertz(),
                    self.sample_rate_in_hertz
                ),
            });
        }
        let samples = audio.interleaved_samples();
        let samples_per_channel = samples.len() / STEREO_CHANNEL_COUNT;
        self.encoded_bytes
            .reserve(max_required_buffer_size(samples_per_channel));
        self.encoder
            .encode_to_vec(InterleavedPcm(samples), &mut self.encoded_bytes)
            .map_err(|error| writing_failure(&self.output_path, format!("LAME: {error}")))?;
        self.write_encoded_bytes()
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        self.encoded_bytes.reserve(max_required_buffer_size(0));
        self.encoder
            .flush_to_vec::<FlushGap>(&mut self.encoded_bytes)
            .map_err(|error| writing_failure(&self.output_path, format!("LAME: {error}")))?;
        self.write_encoded_bytes()?;
        // The Info tag replaces the placeholder frame LAME put first.
        let mut info_tag = Vec::with_capacity(self.encoder.lame_tag_size());
        self.encoder.lame_tag_encode_to_vec(&mut info_tag);
        let output_path = self.output_path.clone();
        let failure = |error: std::io::Error| writing_failure(&output_path, error);
        if !info_tag.is_empty() {
            self.writer.seek(SeekFrom::Start(0)).map_err(failure)?;
            self.writer.write_all(&info_tag).map_err(failure)?;
        }
        self.writer.flush().map_err(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_formats::SoundFileFormat;

    /// Where the bits of an MP3 frame header are (ISO/IEC 11172-3, 2.4.1.3).
    struct FrameHeader {
        is_mpeg_1: bool,
        bit_rate_index: u8,
        sample_rate_index: u8,
    }

    fn frame_header_at(bytes: &[u8]) -> FrameHeader {
        assert_eq!(bytes[0], 0xFF, "frame sync");
        assert_eq!(bytes[1] & 0xE0, 0xE0, "frame sync");
        assert_eq!((bytes[1] >> 1) & 0b11, 0b01, "layer III");
        FrameHeader {
            is_mpeg_1: (bytes[1] >> 3) & 0b11 == 0b11,
            bit_rate_index: bytes[2] >> 4,
            sample_rate_index: (bytes[2] >> 2) & 0b11,
        }
    }

    fn tone(sample_rate_in_hertz: u32, seconds: f32) -> AudioBuffer {
        let count = (sample_rate_in_hertz as f32 * seconds) as usize;
        let samples = (0..count)
            .flat_map(|index| {
                let phase = index as f32 / sample_rate_in_hertz as f32 * 440.0;
                let value = 0.5 * (phase * std::f32::consts::TAU).sin();
                [value, value]
            })
            .collect();
        AudioBuffer::from_interleaved_stereo(sample_rate_in_hertz, samples)
    }

    fn write_mp3(path: &Path, sample_rate_in_hertz: u32) {
        let mut sink = Box::new(
            LameMp3SoundSink::create(&SoundExportSinkSettings {
                output_path: path.to_path_buf(),
                audio_sample_rate_in_hertz: sample_rate_in_hertz,
                format: SoundFileFormat::Mp3,
            })
            .unwrap(),
        );
        for _ in 0..2 {
            sink.write_audio(&tone(sample_rate_in_hertz, 0.5)).unwrap();
        }
        assert_eq!(sink.encoder_name(), "lame");
        sink.finish().unwrap();
    }

    #[test]
    fn writes_256_kbit_s_frames_starting_with_the_info_tag() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sound.mp3");
        write_mp3(&path, 48_000);

        let bytes = std::fs::read(&path).unwrap();
        let header = frame_header_at(&bytes);
        assert!(header.is_mpeg_1);
        // Index 13 is 256 kbit/s, index 1 is 48 kHz in MPEG-1 layer III.
        assert_eq!(header.bit_rate_index, 13);
        assert_eq!(header.sample_rate_index, 1);
        // 256 kbit/s at 48 kHz: 768 bytes per 1152-sample frame, so one
        // second of sound is about 42 frames, plus the tag and LAME's delay.
        let frame_size = 144 * 256_000 / 48_000;
        assert!(
            (40 * frame_size..=46 * frame_size).contains(&bytes.len()),
            "{} bytes",
            bytes.len()
        );
        let tag = &bytes[..frame_size];
        assert!(
            tag.windows(4).any(|window| window == b"Info"),
            "the first frame is LAME's Info tag"
        );
        assert!(tag.windows(4).any(|window| window == b"LAME"));
    }

    #[test]
    fn rates_mp3_lacks_are_written_at_the_mpeg_1_rate_they_divide_into() {
        assert_eq!(mp3_sample_rate_for(48_000), 48_000);
        assert_eq!(mp3_sample_rate_for(22_050), 22_050);
        assert_eq!(mp3_sample_rate_for(96_000), 48_000);
        assert_eq!(mp3_sample_rate_for(192_000), 48_000);
        assert_eq!(mp3_sample_rate_for(88_200), 44_100);
        assert_eq!(mp3_sample_rate_for(176_400), 44_100);

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("high.mp3");
        write_mp3(&path, 96_000);
        let header = frame_header_at(&std::fs::read(&path).unwrap());
        assert!(header.is_mpeg_1);
        assert_eq!(header.sample_rate_index, 1, "48 kHz");

        let low = directory.path().join("low.mp3");
        write_mp3(&low, 16_000);
        let header = frame_header_at(&std::fs::read(&low).unwrap());
        assert!(!header.is_mpeg_1);
        // Index 14 is 160 kbit/s in MPEG-2 layer III, index 2 is 16 kHz.
        assert_eq!(header.bit_rate_index, 14);
        assert_eq!(header.sample_rate_index, 2);
    }

    #[test]
    fn refuses_sound_at_another_rate() {
        let directory = tempfile::tempdir().unwrap();
        let mut sink = LameMp3SoundSink::create(&SoundExportSinkSettings {
            output_path: directory.path().join("sound.mp3"),
            audio_sample_rate_in_hertz: 48_000,
            format: SoundFileFormat::Mp3,
        })
        .unwrap();
        let error = sink
            .write_audio(&AudioBuffer::silence(44_100, 10))
            .unwrap_err();
        assert!(error.to_string().contains("44100 Hz"), "{error}");
    }
}

//! Writing sound into a WAV file: 16-bit PCM, stereo, in Rust, the same on
//! every platform (decision record 0102).
//!
//! The header is written first with empty sizes, the samples follow as they
//! come, and [`SoundExportSink::finish`] goes back to write the sizes.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::audio_buffer::{AudioBuffer, STEREO_CHANNEL_COUNT};
use crate::backend::{SoundExportSink, SoundExportSinkSettings};
use crate::error::MediaError;
use crate::export_formats::WAV_BITS_PER_SAMPLE;

/// The name reported as the encoder.
const WAV_ENCODER_NAME: &str = "pcm_s16le";
/// `WAVE_FORMAT_PCM`.
const PCM_FORMAT_TAG: u16 = 1;
/// Bytes before the first sample: "RIFF", size, "WAVE", the 24-byte "fmt "
/// chunk, "data" and its size.
const HEADER_SIZE_IN_BYTES: u32 = 44;
/// Where the RIFF chunk's size is written.
const RIFF_SIZE_OFFSET: u64 = 4;
/// Where the data chunk's size is written.
const DATA_SIZE_OFFSET: u64 = 40;
/// The largest 16-bit sample.
const FULL_SCALE: f32 = i16::MAX as f32;

/// A WAV file being written.
pub(crate) struct WavSoundSink {
    output_path: PathBuf,
    writer: BufWriter<File>,
    sample_rate_in_hertz: u32,
    data_size_in_bytes: u64,
}

fn writing_failure(output_path: &Path, error: impl std::fmt::Display) -> MediaError {
    MediaError::EncodingFailed {
        file_path: output_path.to_path_buf(),
        reason: error.to_string(),
    }
}

impl WavSoundSink {
    /// Creates the file and writes its header.
    pub(crate) fn create(settings: &SoundExportSinkSettings) -> Result<Self, MediaError> {
        if settings.audio_sample_rate_in_hertz == 0 {
            return Err(MediaError::InvalidRequest {
                reason: "the audio sample rate is zero".to_string(),
            });
        }
        let output_path = settings.output_path.clone();
        let file =
            File::create(&output_path).map_err(|error| writing_failure(&output_path, error))?;
        let mut sink = Self {
            output_path,
            writer: BufWriter::new(file),
            sample_rate_in_hertz: settings.audio_sample_rate_in_hertz,
            data_size_in_bytes: 0,
        };
        let header = wav_header(sink.sample_rate_in_hertz, 0);
        sink.writer
            .write_all(&header)
            .map_err(|error| writing_failure(&sink.output_path, error))?;
        Ok(sink)
    }
}

/// The 44-byte header of a 16-bit stereo PCM WAV file holding
/// `data_size_in_bytes` bytes of samples.
fn wav_header(sample_rate_in_hertz: u32, data_size_in_bytes: u32) -> Vec<u8> {
    let channel_count = STEREO_CHANNEL_COUNT as u16;
    let bytes_per_frame = channel_count * WAV_BITS_PER_SAMPLE / 8;
    let mut header = Vec::with_capacity(HEADER_SIZE_IN_BYTES as usize);
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(HEADER_SIZE_IN_BYTES - 8 + data_size_in_bytes).to_le_bytes());
    header.extend_from_slice(b"WAVE");
    header.extend_from_slice(b"fmt ");
    header.extend_from_slice(&16_u32.to_le_bytes());
    header.extend_from_slice(&PCM_FORMAT_TAG.to_le_bytes());
    header.extend_from_slice(&channel_count.to_le_bytes());
    header.extend_from_slice(&sample_rate_in_hertz.to_le_bytes());
    header.extend_from_slice(&(sample_rate_in_hertz * u32::from(bytes_per_frame)).to_le_bytes());
    header.extend_from_slice(&bytes_per_frame.to_le_bytes());
    header.extend_from_slice(&WAV_BITS_PER_SAMPLE.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_size_in_bytes.to_le_bytes());
    header
}

/// A float sample as a 16-bit one, rounded, full scale clamped.
fn sixteen_bit_sample(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i16
}

impl SoundExportSink for WavSoundSink {
    fn encoder_name(&self) -> &str {
        WAV_ENCODER_NAME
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
        let bytes: Vec<u8> = audio
            .interleaved_samples()
            .iter()
            .flat_map(|sample| sixteen_bit_sample(*sample).to_le_bytes())
            .collect();
        let new_size = self.data_size_in_bytes + bytes.len() as u64;
        if new_size > u64::from(u32::MAX - HEADER_SIZE_IN_BYTES) {
            return Err(writing_failure(
                &self.output_path,
                "a WAV file holds at most 4 GB of sound (about six hours): choose AAC (.m4a)",
            ));
        }
        self.writer
            .write_all(&bytes)
            .map_err(|error| writing_failure(&self.output_path, error))?;
        self.data_size_in_bytes = new_size;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        let data_size = u32::try_from(self.data_size_in_bytes).unwrap_or(u32::MAX);
        let header = wav_header(self.sample_rate_in_hertz, data_size);
        let output_path = self.output_path.clone();
        let failure = |error: std::io::Error| writing_failure(&output_path, error);
        self.writer
            .seek(SeekFrom::Start(RIFF_SIZE_OFFSET))
            .map_err(failure)?;
        self.writer.write_all(&header[4..8]).map_err(failure)?;
        self.writer
            .seek(SeekFrom::Start(DATA_SIZE_OFFSET))
            .map_err(failure)?;
        self.writer.write_all(&header[40..44]).map_err(failure)?;
        self.writer.flush().map_err(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_formats::SoundFileFormat;

    #[test]
    fn writes_a_playable_header_and_every_sample() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sound.wav");
        let mut sink = Box::new(
            WavSoundSink::create(&SoundExportSinkSettings {
                output_path: path.clone(),
                audio_sample_rate_in_hertz: 48_000,
                format: SoundFileFormat::Wav,
            })
            .unwrap(),
        );
        sink.write_audio(&AudioBuffer::from_interleaved_stereo(
            48_000,
            vec![0.0, 1.0, -1.0, 0.5, 2.0, -2.0],
        ))
        .unwrap();
        sink.finish().unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 44 + 12);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 36 + 12);
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2);
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            48_000
        );
        assert_eq!(
            u32::from_le_bytes(bytes[28..32].try_into().unwrap()),
            192_000
        );
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 12);
        let samples: Vec<i16> = bytes[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        assert_eq!(samples, vec![0, 32_767, -32_767, 16_384, 32_767, -32_767]);
    }

    #[test]
    fn refuses_sound_at_another_rate() {
        let directory = tempfile::tempdir().unwrap();
        let mut sink = WavSoundSink::create(&SoundExportSinkSettings {
            output_path: directory.path().join("sound.wav"),
            audio_sample_rate_in_hertz: 48_000,
            format: SoundFileFormat::Wav,
        })
        .unwrap();
        let error = sink
            .write_audio(&AudioBuffer::silence(44_100, 10))
            .unwrap_err();
        assert!(error.to_string().contains("44100 Hz"), "{error}");
    }
}

//! Writing the sound alone with FFmpeg: AAC in an M4A file, or MP3 when this
//! FFmpeg build has LAME (decision record 0102). WAV is written in Rust
//! (`wav_sink`), the same on every backend.

use std::path::PathBuf;

use ffmpeg_next as ffmpeg;

use super::audio_track::{AudioTrackWriter, SoundEncoder, encoding_failure};
use crate::audio_buffer::AudioBuffer;
use crate::backend::{SoundExportSink, SoundExportSinkSettings};
use crate::error::MediaError;
use crate::export_formats::SoundFileFormat;

/// An M4A or MP3 file being written.
pub(super) struct FfmpegSoundSink {
    output_path: PathBuf,
    output: ffmpeg::format::context::Output,
    audio: AudioTrackWriter,
}

impl FfmpegSoundSink {
    /// Creates the file, starts the encoder and writes the file header.
    pub(super) fn create(settings: &SoundExportSinkSettings) -> Result<Self, MediaError> {
        let (container, sound_encoder) = match settings.format {
            // "ipod" is FFmpeg's name for the M4A flavour of MP4.
            SoundFileFormat::AacInM4a => ("ipod", SoundEncoder::Aac),
            SoundFileFormat::Mp3 => ("mp3", SoundEncoder::Mp3),
            SoundFileFormat::Wav => {
                return Err(MediaError::InvalidRequest {
                    reason: "WAV files are written by Kadr itself, not by FFmpeg".to_string(),
                });
            }
        };
        if settings.audio_sample_rate_in_hertz == 0 {
            return Err(MediaError::InvalidRequest {
                reason: "the audio sample rate is zero".to_string(),
            });
        }
        let output_path = settings.output_path.clone();
        let mut output = ffmpeg::format::output_as(&output_path, container)
            .map_err(|error| encoding_failure(&output_path, "creating the file", error))?;
        let needs_global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);
        let audio = AudioTrackWriter::open(
            &mut output,
            &output_path,
            settings.audio_sample_rate_in_hertz,
            sound_encoder,
            needs_global_header,
        )?;
        let mut muxer_options = ffmpeg::Dictionary::new();
        if settings.format == SoundFileFormat::AacInM4a {
            muxer_options.set("movflags", "+faststart");
        }
        output
            .write_header_with(muxer_options)
            .map_err(|error| encoding_failure(&output_path, "writing the file header", error))?;
        let mut sink = Self {
            output_path,
            output,
            audio,
        };
        // The muxer may change the stream time base while writing the header.
        if let Some(stream) = sink.output.stream(sink.audio.stream_index()) {
            sink.audio.stream_time_base = stream.time_base();
        }
        Ok(sink)
    }
}

impl SoundExportSink for FfmpegSoundSink {
    fn encoder_name(&self) -> &str {
        self.audio.encoder_name()
    }

    fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        self.audio.write(audio, &mut self.output, &self.output_path)
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        let output_path = self.output_path.clone();
        self.audio.finish(&mut self.output, &output_path)?;
        self.output
            .write_trailer()
            .map_err(|error| encoding_failure(&output_path, "writing the end of the file", error))
    }
}

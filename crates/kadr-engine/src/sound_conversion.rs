//! Turning a sound file into MP3 (decision record 0161): the sound of a video
//! fetched from the internet, which comes as AAC or Opus, becomes a file that
//! every program and every phone reads.

use std::ops::ControlFlow;
use std::path::Path;

use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::Timestamp;
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, MediaBackend, MediaError, SoundExportSinkSettings,
    SoundFileFormat,
};

/// The sample rates an MP3 file takes at Kadr's bit rate.
const MP3_SAMPLE_RATES_IN_HERTZ: [u32; 3] = [32_000, 44_100, 48_000];
/// The rate of a sound that has another one.
const USUAL_SAMPLE_RATE_IN_HERTZ: u32 = 44_100;
/// How many times the progress is told: once per hundredth.
const PROGRESS_STEPS: f64 = 100.0;

/// Why a sound could not be turned into MP3.
#[derive(Debug, thiserror::Error)]
pub enum SoundConversionError {
    /// The file holds no sound.
    #[error("the file holds no sound")]
    NoSound,
    /// This computer has no MP3 encoder.
    #[error("{reason}")]
    Mp3Unavailable {
        /// What is missing.
        reason: String,
    },
    /// Nobody wants it any more.
    #[error("stopped")]
    Stopped,
    /// The file could not be read, or the MP3 written.
    #[error("{0}")]
    Media(#[from] MediaError),
}

/// Writes the whole sound of the file `source_path` as an MP3 file,
/// `output_path`, telling `on_progress` how far it is, from 0 to 1. It is stopped
/// soon after `is_wanted` says no.
///
/// # Errors
///
/// See [`SoundConversionError`]. What was written of `output_path` may be left
/// then: the caller removes it.
pub fn convert_sound_to_mp3(
    backend: &dyn MediaBackend,
    source_path: &Path,
    output_path: &Path,
    is_wanted: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(f64),
) -> Result<(), SoundConversionError> {
    if let Some(reason) = backend
        .export_capabilities()
        .sound_unavailability_reason(SoundFileFormat::Mp3)
    {
        return Err(SoundConversionError::Mp3Unavailable { reason });
    }
    let description = backend.probe(source_path)?;
    let (Some(duration), Some(format)) = (description.duration, description.audio_format) else {
        return Err(SoundConversionError::NoSound);
    };
    let sample_rate = if MP3_SAMPLE_RATES_IN_HERTZ.contains(&format.sample_rate_in_hertz) {
        format.sample_rate_in_hertz
    } else {
        USUAL_SAMPLE_RATE_IN_HERTZ
    };
    let end = Timestamp::ZERO + duration;
    let sample_count = sample_index_at(end, sample_rate);
    if sample_count == 0 {
        return Err(SoundConversionError::NoSound);
    }
    let request = AudioSegmentRequest {
        file_path: source_path.to_path_buf(),
        source_start: Timestamp::ZERO,
        source_end: end,
        speed: PlaybackSpeed::NORMAL,
        output_sample_rate_in_hertz: sample_rate,
        output_samples_per_channel: sample_count,
    };
    let mut sink = backend.create_sound_export_sink(&SoundExportSinkSettings {
        output_path: output_path.to_path_buf(),
        audio_sample_rate_in_hertz: sample_rate,
        format: SoundFileFormat::Mp3,
    })?;
    let mut written = 0;
    let mut told_step = 0.0;
    let mut stop = None;
    backend.stream_audio_segment_while(&request, &mut |samples| {
        if !is_wanted() {
            stop = Some(SoundConversionError::Stopped);
            return ControlFlow::Break(());
        }
        let mut piece = AudioBuffer::from_interleaved_stereo(sample_rate, samples.to_vec());
        if piece.samples_per_channel() == 0 {
            return ControlFlow::Continue(());
        }
        // A sound as loud as can be goes a little past full scale once decoded.
        piece.clamp_to_full_scale();
        if let Err(error) = sink.write_audio(&piece) {
            stop = Some(error.into());
            return ControlFlow::Break(());
        }
        written += piece.samples_per_channel();
        let fraction = written as f64 / sample_count as f64;
        let step = (fraction * PROGRESS_STEPS).floor();
        if step > told_step {
            told_step = step;
            on_progress(fraction.min(1.0));
        }
        ControlFlow::Continue(())
    })?;
    match stop {
        Some(error) => Err(error),
        None => Ok(sink.finish()?),
    }
}

//! Decoding a range of a file's sound, at any speed, to stereo, on Android.
//!
//! The FFmpeg backend does this with one filter graph. Here the same steps are
//! done one after the other:
//!
//! ```text
//! extractor + decoder (range and a margin around it) → PCM to stereo floats
//!   → time stretch keeping pitch (speed) → resampling (project rate)
//!   → margin removed, padded or cut to the exact length
//! ```
//!
//! The margin gives the resampler and the time stretch real sound on both sides
//! of the range, so its first and last milliseconds are not faded. At normal
//! speed, [`stream_audio_segment_while`] does the same steps on each decoded buffer as
//! it comes, for sounds too long to be held whole. A new
//! decoder drops the track's `encoder-delay` samples wherever it starts, so
//! reading starts that much earlier again (`decoding_start_in_microseconds`).
//!
//! MP3 sound is timed by counting its samples from the first frame given to the
//! decoder, not by the times on the decoder's buffers. Android's MP3 decoder
//! leaves out its own delay (529 samples) and, through Android's media framework,
//! the encoder's delay and padding that the extractor read from the file's LAME
//! tag (`encoder-delay`, `encoder-padding`). To cut the padding at the end, the
//! framework holds that many samples back, and its buffers keep the times of the
//! decoder's later ones: measured on Android 16, a LAME file's sound starting at
//! 0 came stamped 37 ms, its first buffer 145 samples short of the next stamp,
//! and every later buffer 40 ms ahead of its sound. What comes out always begins
//! with the sound of the first frame given, at that frame's time: with the tag,
//! the delays left out are exactly the samples that come before it.
//!
//! That needs the first frame's time, and after a jump Android's MP3 extractor
//! gives the time it was asked for, not the one of the frame it landed on (a file's
//! table of contents places it a fraction of a second away at worst). Kadr does
//! not jump in an MP3: it passes over the compressed frames before the range,
//! without decoding them ([`pass_mp3_frames_before`]). Every read is then timed
//! by the same count, from the start of the file.

use std::ops::ControlFlow;
use std::path::Path;

use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::{TimeSpan, Timestamp};
use ndk::media::media_codec::MediaCodec;
use ndk::media::media_format::MediaFormat;

use super::codec_support::{
    BUFFER_FLAG_END_OF_STREAM, CODEC_POLL_TIMEOUT, CodecOutput, FeedOutcome, KEY_CHANNEL_COUNT,
    KEY_ENCODER_DELAY, KEY_PCM_ENCODING, KEY_SAMPLE_RATE, MP3_MIME_TYPE, StallWatch, codec_memory,
    feed_decoder, mime_type_of, next_output, start_decoder,
};
use super::extractor::MediaExtractor;
use super::media_time::{
    decoding_start_in_microseconds, microseconds_from_timestamp, sample_start_in_microseconds,
};
use super::pcm::{PCM_ENCODING_SIGNED_16_BIT, PcmEncoding, decode_to_stereo};
use super::probe::{TrackKind, find_track};
use crate::audio_buffer::{AudioBuffer, STEREO_CHANNEL_COUNT};
use crate::backend::AudioSegmentRequest;
use crate::error::MediaError;
use crate::sound_processing::resampling::StereoResampler;
use crate::sound_processing::time_stretch::stretch_stereo;
use crate::sound_streaming::{
    ExactLengthOutput, SILENCE_PIECE_IN_FRAMES, SoundFitter, samples_before_range,
};

/// Sound decoded on each side of the requested range.
const DECODING_MARGIN: TimeSpan = TimeSpan::from_milliseconds(100);
/// A gap between two decoded buffers larger than this is filled with silence.
const LARGEST_IGNORED_GAP_IN_MICROSECONDS: i64 = 1_000;
/// The longest MP3 frame: 576 samples at 8 kHz, or 1 152 at 16 kHz.
const LONGEST_MP3_FRAME_IN_MICROSECONDS: i64 = 72_000;

/// Decodes the requested range of a file's sound.
pub(crate) fn decode_audio_segment(
    request: &AudioSegmentRequest,
) -> Result<AudioBuffer, MediaError> {
    let decoded = decode_requested_range(request, &mut |_| ControlFlow::Continue(()))?;
    Ok(fit_to_request(decoded, request))
}

/// Decodes the requested range of a file's sound and hands it to `on_samples`
/// as the decoder gives it, about one compressed frame of sound at a time, until
/// it stops.
///
/// At another speed than normal, the whole range is decoded first: the time
/// stretch searches it both ways. `on_samples` meanwhile receives nothing at each
/// decoded buffer, so that it can stop.
pub(crate) fn stream_audio_segment_while(
    request: &AudioSegmentRequest,
    on_samples: &mut dyn FnMut(&[f32]) -> ControlFlow<()>,
) -> Result<(), MediaError> {
    if request.speed != PlaybackSpeed::NORMAL {
        let mut answer = ControlFlow::Continue(());
        let decoded = decode_requested_range(request, &mut |_| {
            answer = on_samples(&[]);
            answer
        })?;
        if answer.is_continue() {
            // Nothing is left to stop.
            let _ = on_samples(fit_to_request(decoded, request).interleaved_samples());
        }
        return Ok(());
    }
    let mut output = ExactLengthOutput::new(request.output_samples_per_channel, on_samples);
    let mut fitter: Option<SoundFitter> = None;
    decode_requested_range(request, &mut |sound| {
        let fitter = fitter.get_or_insert_with(|| {
            SoundFitter::start(
                sound.lead_in_in_samples(request.source_start),
                sound.sample_rate_in_hertz,
                request.output_sample_rate_in_hertz,
                &mut output,
            )
        });
        fitter.push(&sound.interleaved_samples, &mut output);
        sound.forget_samples();
        if output.is_stopped() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    if output.is_stopped() {
        return Ok(());
    }
    if let Some(fitter) = fitter {
        fitter.finish(&mut output);
    }
    output.finish();
    Ok(())
}

fn validate_request(request: &AudioSegmentRequest) -> Result<(), MediaError> {
    if request.source_start >= request.source_end {
        return Err(MediaError::InvalidRequest {
            reason: format!(
                "the sound range starts at {} and ends at {}",
                request.source_start, request.source_end
            ),
        });
    }
    if request.output_sample_rate_in_hertz == 0 {
        return Err(MediaError::InvalidRequest {
            reason: "the output sample rate is zero".to_string(),
        });
    }
    Ok(())
}

/// Decoded stereo sound and where it starts in the file.
struct DecodedSound {
    /// The samples decoded and not forgotten yet ([`Self::forget_samples`]).
    interleaved_samples: Vec<f32>,
    /// Samples per channel forgotten, before `interleaved_samples`.
    forgotten_frame_count: usize,
    sample_rate_in_hertz: u32,
    /// Source time of the first sample, in microseconds (may be before or after
    /// the decoded range's start: sound comes in whole compressed frames).
    first_sample_time_in_microseconds: i64,
}

impl DecodedSound {
    /// Samples per channel decoded so far.
    fn decoded_frame_count(&self) -> usize {
        self.forgotten_frame_count + self.interleaved_samples.len() / STEREO_CHANNEL_COUNT
    }

    /// Lets go of the samples decoded so far, used already.
    fn forget_samples(&mut self) {
        self.forgotten_frame_count = self.decoded_frame_count();
        self.interleaved_samples.clear();
    }

    /// Source samples per channel between the first decoded one and
    /// `source_start`; negative when the sound starts after it.
    fn lead_in_in_samples(&self, source_start: Timestamp) -> i64 {
        samples_before_range(
            source_start,
            self.first_sample_time_in_microseconds,
            self.sample_rate_in_hertz,
        )
    }
}

/// How the decoder delivers its sound.
#[derive(Debug, Clone, Copy)]
struct PcmFormat {
    sample_rate_in_hertz: u32,
    channel_count: usize,
    encoding: PcmEncoding,
}

/// Where the times of the decoded sound come from.
#[derive(Debug, Clone, Copy)]
enum SoundTiming {
    /// The times on the decoder's buffers.
    FromTheDecoder,
    /// The time of the first sample given to the decoder (microseconds, the
    /// extractor's clock), then the count of samples decoded since: MP3 (see the
    /// module's documentation).
    CountedFrom(i64),
}

/// The state of one decoding pass.
struct SoundDecoder<'path> {
    file_path: &'path Path,
    extractor: MediaExtractor,
    decoder: MediaCodec,
    stream_start_in_microseconds: i64,
    timing: SoundTiming,
    pcm_format: Option<PcmFormat>,
    input_ended: bool,
    sound: DecodedSound,
}

/// Decodes the sound of the requested range and the margin around it. After each
/// piece, `on_decoded` may use what is decoded so far and forget it
/// ([`DecodedSound::forget_samples`]), and stop the decoding there.
fn decode_requested_range(
    request: &AudioSegmentRequest,
    on_decoded: &mut dyn FnMut(&mut DecodedSound) -> ControlFlow<()>,
) -> Result<DecodedSound, MediaError> {
    validate_request(request)?;
    let decode_from = request
        .source_start
        .checked_sub(DECODING_MARGIN)
        .unwrap_or(Timestamp::ZERO);
    let decode_until = request.source_end + DECODING_MARGIN;
    let mut decoder = open_sound_decoder(&request.file_path, decode_from)?;
    decoder.decode_until(microseconds_from_timestamp(decode_until), on_decoded)?;
    Ok(decoder.sound)
}

/// Opens the sound of `file_path`, ready to be decoded from `decode_from` or a
/// little before.
fn open_sound_decoder(
    file_path: &Path,
    decode_from: Timestamp,
) -> Result<SoundDecoder<'_>, MediaError> {
    let mut extractor = MediaExtractor::open(file_path)?;
    let (track_index, mut track_format) =
        find_track(&extractor, TrackKind::Audio).ok_or_else(|| MediaError::NoAudioStream {
            file_path: file_path.to_path_buf(),
        })?;
    extractor
        .select_track(track_index)
        .map_err(|reason| decoding_failure(file_path, reason))?;
    let stream_start_in_microseconds = extractor.sample_time_in_microseconds().unwrap_or(0).max(0);
    // The new decoder drops the encoder's delay again, real sound this time.
    let read_from = decoding_start_in_microseconds(
        microseconds_from_timestamp(decode_from),
        non_negative_value_of(&track_format, KEY_ENCODER_DELAY),
        non_negative_value_of(&track_format, KEY_SAMPLE_RATE),
    );
    let is_mp3 = mime_type_of(&mut track_format).as_deref() == Some(MP3_MIME_TYPE);
    if is_mp3 {
        pass_mp3_frames_before(&mut extractor, stream_start_in_microseconds + read_from);
    } else if read_from > 0 {
        extractor
            .seek_to_keyframe_before(stream_start_in_microseconds + read_from)
            .map_err(|reason| decoding_failure(file_path, reason))?;
    }
    let timing = match extractor.sample_time_in_microseconds() {
        Some(first_input_time) if is_mp3 => SoundTiming::CountedFrom(first_input_time),
        _ => SoundTiming::FromTheDecoder,
    };
    let decoder =
        start_decoder(&mut track_format).map_err(|reason| decoding_failure(file_path, reason))?;
    Ok(SoundDecoder {
        file_path,
        extractor,
        decoder,
        stream_start_in_microseconds,
        timing,
        pcm_format: None,
        input_ended: false,
        sound: DecodedSound {
            interleaved_samples: Vec::new(),
            forgotten_frame_count: 0,
            sample_rate_in_hertz: 0,
            first_sample_time_in_microseconds: microseconds_from_timestamp(decode_from),
        },
    })
}

/// Moves `extractor`, at the start of an MP3 track, to the last frames before
/// `time_in_microseconds`, reading each frame on the way but decoding none: the
/// extractor's times are right only as long as it did not jump (see the module's
/// documentation).
fn pass_mp3_frames_before(extractor: &mut MediaExtractor, time_in_microseconds: i64) {
    let last_start_wanted = time_in_microseconds - LONGEST_MP3_FRAME_IN_MICROSECONDS;
    while extractor
        .sample_time_in_microseconds()
        .is_some_and(|frame_time| frame_time < last_start_wanted)
    {
        if !extractor.advance() {
            return;
        }
    }
}

impl SoundDecoder<'_> {
    /// Feeds the decoder and collects its sound until `end_in_microseconds` (source
    /// time) is passed or the file ends, telling `on_decoded` after each piece,
    /// which may stop it.
    fn decode_until(
        &mut self,
        end_in_microseconds: i64,
        on_decoded: &mut dyn FnMut(&mut DecodedSound) -> ControlFlow<()>,
    ) -> Result<(), MediaError> {
        let mut stall_watch = StallWatch::new();
        let mut is_first_buffer = true;
        loop {
            if !self.input_ended {
                match feed_decoder(&self.decoder, &mut self.extractor)
                    .map_err(|reason| decoding_failure(self.file_path, reason))?
                {
                    FeedOutcome::SampleGiven => stall_watch.record_progress(),
                    FeedOutcome::EndOfStreamGiven => self.input_ended = true,
                    FeedOutcome::DecoderBusy => {}
                }
            }
            let output = next_output(&self.decoder, CODEC_POLL_TIMEOUT)
                .map_err(|reason| decoding_failure(self.file_path, reason))?;
            let buffer = match output {
                CodecOutput::Buffer(buffer) => buffer,
                CodecOutput::FormatChanged => {
                    self.pcm_format = Some(self.read_pcm_format()?);
                    continue;
                }
                CodecOutput::NothingYet => {
                    stall_watch
                        .check("decoding the sound")
                        .map_err(|reason| decoding_failure(self.file_path, reason))?;
                    continue;
                }
            };
            stall_watch.record_progress();
            let information = *buffer.info();
            let buffer_time = self.buffer_time_in_microseconds(information.presentation_time_us());
            let is_end_of_stream = information.flags() & BUFFER_FLAG_END_OF_STREAM != 0;
            let decoded_stereo = if information.size() > 0 {
                let pcm_format = match self.pcm_format {
                    Some(pcm_format) => pcm_format,
                    None => self.read_pcm_format()?,
                };
                self.pcm_format = Some(pcm_format);
                let offset = usize::try_from(information.offset()).unwrap_or(0);
                let size = usize::try_from(information.size()).unwrap_or(0);
                let pcm_bytes = codec_memory(|| buffer.buffer())
                    .map_err(|reason| decoding_failure(self.file_path, reason))?
                    .get(offset..offset + size)
                    .unwrap_or_default();
                Some((
                    pcm_format.sample_rate_in_hertz,
                    decode_to_stereo(pcm_bytes, pcm_format.encoding, pcm_format.channel_count),
                ))
            } else {
                None
            };
            self.decoder
                .release_output_buffer(buffer, false)
                .map_err(|error| {
                    decoding_failure(self.file_path, format!("handing sound back: {error}"))
                })?;
            if let Some((sample_rate_in_hertz, stereo)) = decoded_stereo {
                if is_first_buffer {
                    self.sound.first_sample_time_in_microseconds = buffer_time;
                    self.sound.sample_rate_in_hertz = sample_rate_in_hertz;
                    is_first_buffer = false;
                }
                if self.append_at(buffer_time, &stereo, on_decoded).is_break() {
                    return Ok(());
                }
            }
            if is_end_of_stream || buffer_time > end_in_microseconds {
                return Ok(());
            }
        }
    }

    /// The source time of the next decoded buffer, which the decoder stamped
    /// `presentation_time_in_microseconds`.
    fn buffer_time_in_microseconds(&self, presentation_time_in_microseconds: i64) -> i64 {
        match self.timing {
            SoundTiming::FromTheDecoder => {
                presentation_time_in_microseconds - self.stream_start_in_microseconds
            }
            SoundTiming::CountedFrom(first_input_time) => {
                first_input_time - self.stream_start_in_microseconds
                    + sample_start_in_microseconds(
                        self.sound.decoded_frame_count() as u64,
                        self.sound.sample_rate_in_hertz,
                    )
            }
        }
    }

    /// Adds decoded sound starting at `buffer_time`, filling any gap with silence.
    /// Gives what `on_decoded` answered last.
    fn append_at(
        &mut self,
        buffer_time_in_microseconds: i64,
        stereo: &[f32],
        on_decoded: &mut dyn FnMut(&mut DecodedSound) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let sound = &mut self.sound;
        let sample_rate = sound.sample_rate_in_hertz;
        let expected_time = sound.first_sample_time_in_microseconds
            + sample_start_in_microseconds(sound.decoded_frame_count() as u64, sample_rate);
        let gap_in_microseconds = buffer_time_in_microseconds - expected_time;
        if gap_in_microseconds > LARGEST_IGNORED_GAP_IN_MICROSECONDS {
            // The closest whole number of samples: the times are rounded down to
            // the microsecond, and a sample too few would move all that follows.
            let mut missing_frames = (gap_in_microseconds as u128 * u128::from(sample_rate)
                + 500_000)
                .div_euclid(1_000_000) as usize;
            while missing_frames > 0 {
                let silent_frames = missing_frames.min(SILENCE_PIECE_IN_FRAMES);
                let length_with_silence =
                    sound.interleaved_samples.len() + silent_frames * STEREO_CHANNEL_COUNT;
                sound.interleaved_samples.resize(length_with_silence, 0.0);
                on_decoded(sound)?;
                missing_frames -= silent_frames;
            }
        }
        sound.interleaved_samples.extend_from_slice(stereo);
        on_decoded(sound)
    }

    /// Reads the decoder's current sample rate, channel count and sample encoding.
    fn read_pcm_format(&self) -> Result<PcmFormat, MediaError> {
        let output_format: MediaFormat = self.decoder.output_format();
        let sample_rate_in_hertz = output_format
            .i32(KEY_SAMPLE_RATE)
            .and_then(|rate| u32::try_from(rate).ok())
            .filter(|rate| *rate > 0)
            .ok_or_else(|| decoding_failure(self.file_path, "the decoder gives no sample rate"))?;
        let channel_count = output_format
            .i32(KEY_CHANNEL_COUNT)
            .and_then(|count| usize::try_from(count).ok())
            .filter(|count| *count > 0)
            .unwrap_or(STEREO_CHANNEL_COUNT);
        let encoding_value = output_format
            .i32(KEY_PCM_ENCODING)
            .unwrap_or(PCM_ENCODING_SIGNED_16_BIT);
        let encoding = PcmEncoding::from_android_value(encoding_value).ok_or_else(|| {
            decoding_failure(
                self.file_path,
                format!("the decoder gives sound in an unknown encoding ({encoding_value})"),
            )
        })?;
        Ok(PcmFormat {
            sample_rate_in_hertz,
            channel_count,
            encoding,
        })
    }
}

/// Cuts the decoded sound to the request: speed, sample rate and exact length.
fn fit_to_request(decoded: DecodedSound, request: &AudioSegmentRequest) -> AudioBuffer {
    let output_rate = request.output_sample_rate_in_hertz;
    if decoded.sample_rate_in_hertz == 0 {
        // Nothing was decoded (the range is past the end of the sound).
        return AudioBuffer::silence(output_rate, request.output_samples_per_channel);
    }
    let source_rate = decoded.sample_rate_in_hertz;
    let speed = request.speed.as_multiplier();
    // Samples between the start of the decoded sound and the start of the range;
    // negative when the sound starts after the range does.
    let lead_in_source_samples = decoded.lead_in_in_samples(request.source_start);
    let mut samples = decoded.interleaved_samples;
    if lead_in_source_samples < 0 {
        let silence_frames = lead_in_source_samples.unsigned_abs() as usize;
        samples.splice(
            0..0,
            std::iter::repeat_n(0.0, silence_frames * STEREO_CHANNEL_COUNT),
        );
    }
    let stretched = stretch_stereo(&samples, source_rate, speed);
    drop(samples);
    // The range starts on this sample of the stretched sound (exactly, at
    // normal speed).
    let lead_in_stretched_samples = (lead_in_source_samples.max(0) as f64 / speed).round() as u64;
    let resampled = StereoResampler::new(source_rate, output_rate)
        .starting_at(lead_in_stretched_samples)
        .resample(&stretched);
    let mut result = AudioBuffer::from_interleaved_stereo(output_rate, resampled);
    result.resize(request.output_samples_per_channel);
    result
}

/// A whole-number entry of a track format, or 0 when it is missing or negative.
fn non_negative_value_of(format: &MediaFormat, key: &str) -> u32 {
    format
        .i32(key)
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(0)
}

/// Builds the "could not decode" error for a sound.
fn decoding_failure(file_path: &Path, reason: impl Into<String>) -> MediaError {
    MediaError::DecodingFailed {
        file_path: file_path.to_path_buf(),
        reason: reason.into(),
    }
}

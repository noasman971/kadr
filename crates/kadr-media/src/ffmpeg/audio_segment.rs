//! Decoding a range of a file's sound, at any speed, to stereo.
//!
//! The decoded sound goes through an FFmpeg filter graph that does the whole
//! job in one place:
//!
//! ```text
//! decoder → silence where the file has no sound
//!         → atrim (keep the range) → asetpts (restart at 0)
//!         → atempo (change speed, keep pitch) → aresample (sample rate)
//!         → aformat (32-bit float, stereo) → result
//! ```
//!
//! `asetpts` counts from the first sample `atrim` receives: if the decoder gave
//! nothing for the start of the range, the rest would come early. So decoding
//! starts a little before the range ([`DECODING_MARGIN_BEFORE_RANGE`]) and `atrim`
//! alone decides, to the sample, where the range starts.
//!
//! The filters also put what they receive end to end, whatever its times: a file
//! whose sound stops for two seconds (a screen recording, a saved live stream)
//! would be two seconds early from there on. So silence is sent through them in
//! the place of the missing sound ([`SoundPosition`]), as the Android backend does.
//!
//! In a video, the pictures are passed over without being read from the disk
//! (`stream_choice`).
//!
//! The result is then padded or cut to the exact length requested, so a clip's
//! sound always lasts exactly as long as the clip. It comes out as it is
//! decoded ([`stream_audio_segment_while`]); [`decode_audio_segment`] gathers it.

use std::ops::ControlFlow;
use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::ffi::AVChannelOrder;
use ffmpeg_next::format::Sample as SampleFormat;
use ffmpeg_next::format::sample::Type as SampleLayout;
use ffmpeg_next::{Rational, Rescale, Rounding};
use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::{TimeSpan, Timestamp};

use super::decoding_failure;
use super::known_files::{ExaminedStream, StreamKind, open_stream};
use super::sound_filters::new_sound_filter_graph;
use super::stream_choice::read_only_stream;
use super::time_conversion::{
    microseconds_from_timestamp, seconds_for_filter_argument, timestamp_from_stream_units,
};
use crate::audio_buffer::{AudioBuffer, STEREO_CHANNEL_COUNT};
use crate::backend::AudioSegmentRequest;
use crate::error::MediaError;
use crate::sound_streaming::ExactLengthOutput;

/// Decoding starts this long before the range, because a compressed sound cannot
/// be decoded from any place at once:
///
/// - An AAC frame needs the one before it: the decoder gives nothing for the first
///   one after a jump. A frame lasts 21 ms at 48 kHz but 128 ms at 8 kHz, as in
///   voice recordings, and the encoder's priming at the start of the file, left
///   out too, up to twice that.
/// - An MP3 frame may keep a part of its sound in the frames before it (the bit
///   reservoir) and comes out damaged without them. That is a frame or two back
///   at the usual bit rates, but five frames of 72 ms, and one more to overlap,
///   at the lowest (8 kbit/s at 8 kHz).
///
/// Half a second covers them all.
const DECODING_MARGIN_BEFORE_RANGE: TimeSpan = TimeSpan::from_milliseconds(500);

/// Decoding continues this long past the end of the range, so the trim filter
/// receives every sample it needs even if packets are slightly out of order.
const DECODING_MARGIN_AFTER_RANGE: TimeSpan = TimeSpan::from_milliseconds(500);

/// Missing sound shorter than this is not replaced with silence, and what follows
/// comes that much early: containers round their times (to the millisecond in
/// Matroska), and phones stamp their sound with a clock a few milliseconds
/// irregular. Silence there would be a click where nothing is missing. The
/// shortest usual compressed frame, 1 024 samples at 96 kHz, lasts longer.
const LONGEST_GAP_LEFT_IN_MILLISECONDS: i64 = 10;

/// One `atempo` filter only accepts speeds from 0.5 to 100; slower speeds are
/// made of several filters in a row.
const SLOWEST_SINGLE_TEMPO: f64 = 0.5;

/// Bytes in one 32-bit float sample.
const BYTES_PER_FLOAT_SAMPLE: usize = 4;

/// Decodes the requested range of a file's sound.
pub(crate) fn decode_audio_segment(
    request: &AudioSegmentRequest,
) -> Result<AudioBuffer, MediaError> {
    let mut interleaved_samples =
        Vec::with_capacity(request.output_samples_per_channel * STEREO_CHANNEL_COUNT);
    stream_audio_segment_while(request, &mut |samples| {
        interleaved_samples.extend_from_slice(samples);
        ControlFlow::Continue(())
    })?;
    Ok(AudioBuffer::from_interleaved_stereo(
        request.output_sample_rate_in_hertz,
        interleaved_samples,
    ))
}

/// Decodes the requested range of a file's sound and hands it to `on_samples`
/// as the filters give it, about one compressed frame of sound at a time, until it
/// stops.
pub(crate) fn stream_audio_segment_while(
    request: &AudioSegmentRequest,
    on_samples: &mut dyn FnMut(&[f32]) -> ControlFlow<()>,
) -> Result<(), MediaError> {
    validate_request(request)?;
    let file_path = request.file_path.as_path();
    let (mut input, stream) = open_stream(file_path, StreamKind::Sound)?;
    let ExaminedStream {
        index: stream_index,
        time_base: stream_time_base,
        start_in_stream_units: stream_start_in_stream_units,
        parameters,
        ..
    } = stream;
    let mut decoder = ffmpeg::codec::context::Context::from_parameters(parameters)
        .and_then(|context| context.decoder().audio())
        .map_err(|error| decoding_failure(file_path, "opening the audio decoder", error))?;
    decoder.set_packet_time_base(stream_time_base);

    // Near the start of the file, there is nothing to jump over: it is read from
    // its first packet, as the whole sound is.
    let decoding_start = request
        .source_start
        .checked_sub(DECODING_MARGIN_BEFORE_RANGE)
        .unwrap_or(Timestamp::ZERO);
    if decoding_start > Timestamp::ZERO {
        let stream_start =
            timestamp_from_stream_units(stream_start_in_stream_units, stream_time_base);
        let target = microseconds_from_timestamp(
            stream_start + TimeSpan::from_ticks(decoding_start.ticks()),
        );
        input.seek(target, ..target).map_err(|error| {
            decoding_failure(file_path, "jumping to the start of the range", error)
        })?;
    }

    let mut filter_graph = build_filter_graph(&decoder, stream_time_base, request, file_path)?;
    let mut segment_decoder = SegmentDecoder {
        file_path,
        position: SoundPosition::at_range_start(request.source_start, decoder.rate()),
        decoder,
        stream_time_base,
        stream_start_in_stream_units,
        stop_after: request.source_end + DECODING_MARGIN_AFTER_RANGE,
        output: ExactLengthOutput::new(request.output_samples_per_channel, on_samples),
        converted_samples: Vec::new(),
        filters_have_ended: false,
        has_decoded_sound: false,
        refused_packet_count: 0,
    };

    let mut reads_other_streams = true;
    while let Some(packet) = next_packet_of(&mut input, stream_index) {
        if reads_other_streams {
            read_only_stream(&mut input, stream_index);
            reads_other_streams = false;
        }
        segment_decoder.send_packet(&packet)?;
        if segment_decoder.move_decoded_frames_through(&mut filter_graph)? {
            break;
        }
    }
    if segment_decoder.output.is_stopped() {
        return Ok(());
    }
    segment_decoder.finish(&mut filter_graph)?;
    segment_decoder.check_something_was_decoded()?;
    segment_decoder.output.finish();
    Ok(())
}

/// The next packet of the stream `stream_index`, or `None` at the end of the file.
fn next_packet_of(
    input: &mut ffmpeg::format::context::Input,
    stream_index: usize,
) -> Option<ffmpeg::Packet> {
    input
        .packets()
        .find(|(stream, _)| stream.index() == stream_index)
        .map(|(_, packet)| packet)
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

/// Where the next sound the filters let through will be heard, in the file's
/// samples from the start of its sound: they put the sound of the range end to end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SoundPosition {
    range_start: i64,
    /// What the filters received of the range reaches this sample.
    reached: i64,
    sample_rate_in_hertz: i32,
}

impl SoundPosition {
    /// Nothing received yet of a range starting at `source_start`. `atrim` counts
    /// its first sample the same way: from its time in microseconds, to the closest
    /// sample.
    fn at_range_start(source_start: Timestamp, sample_rate_in_hertz: u32) -> Self {
        let sample_rate_in_hertz = i32::try_from(sample_rate_in_hertz).unwrap_or(i32::MAX);
        let range_start = microseconds_from_timestamp(source_start)
            .rescale(Rational(1, 1_000_000), Rational(1, sample_rate_in_hertz));
        Self {
            range_start,
            reached: range_start,
            sample_rate_in_hertz,
        }
    }

    /// The length of a sample, in seconds.
    fn sample_duration(self) -> Rational {
        Rational(1, self.sample_rate_in_hertz)
    }

    /// How many samples of silence stand for the sound missing before
    /// `first_sample`, where the next sound starts.
    fn missing_before(self, first_sample: i64) -> i64 {
        let missing = first_sample.saturating_sub(self.reached);
        let longest_left =
            LONGEST_GAP_LEFT_IN_MILLISECONDS * i64::from(self.sample_rate_in_hertz) / 1_000;
        if missing > longest_left { missing } else { 0 }
    }

    /// Counts sound sent to the filters, which leave out what is before the range.
    fn move_past(&mut self, first_sample: i64, sample_count: i64) {
        let samples_before_range = self.range_start.saturating_sub(first_sample).max(0);
        self.reached += (sample_count - samples_before_range).max(0);
    }
}

/// The decoding state of one segment.
struct SegmentDecoder<'segment> {
    file_path: &'segment Path,
    position: SoundPosition,
    decoder: ffmpeg::decoder::Audio,
    stream_time_base: Rational,
    stream_start_in_stream_units: i64,
    stop_after: Timestamp,
    output: ExactLengthOutput<'segment>,
    /// Kept between frames to be filled again: one frame's samples.
    converted_samples: Vec<f32>,
    /// Set once the trim filter has passed the end of the range: the filters
    /// then refuse any more sound, which is expected.
    filters_have_ended: bool,
    has_decoded_sound: bool,
    /// How many packets the decoder found damaged.
    refused_packet_count: usize,
}

impl SegmentDecoder<'_> {
    /// Gives a packet to the decoder. A damaged one is passed over, and silence stands
    /// for its sound: after a jump, an MPEG-PS file (`.mpg`, `.vob`) goes on from the
    /// middle of a compressed frame, whose end alone cannot be decoded.
    fn send_packet(&mut self, packet: &ffmpeg::Packet) -> Result<(), MediaError> {
        match self.decoder.send_packet(packet) {
            Ok(()) => Ok(()),
            Err(ffmpeg::Error::InvalidData) => {
                self.refused_packet_count += 1;
                Ok(())
            }
            Err(error) => Err(decoding_failure(
                self.file_path,
                "decoding an audio packet",
                error,
            )),
        }
    }

    /// Fails when every packet of the range was damaged: that is a file which cannot be
    /// read, not silence. A single one is the frame cut by a jump, past the last sound.
    fn check_something_was_decoded(&self) -> Result<(), MediaError> {
        if self.has_decoded_sound || self.refused_packet_count <= 1 {
            return Ok(());
        }
        Err(decoding_failure(
            self.file_path,
            "decoding an audio packet",
            ffmpeg::Error::InvalidData,
        ))
    }

    /// Sends every decoded frame through the filters. Returns `true` once the
    /// decoding has gone past the end of the range, the filters have ended or
    /// nobody wants more sound.
    fn move_decoded_frames_through(
        &mut self,
        filter_graph: &mut ffmpeg::filter::Graph,
    ) -> Result<bool, MediaError> {
        let mut decoded_frame = ffmpeg::frame::Audio::empty();
        let mut is_past_the_range = false;
        while self.decoder.receive_frame(&mut decoded_frame).is_ok() {
            self.has_decoded_sound = true;
            // Timestamps relative to the start of the stream, as the trim filter expects.
            let presentation_time = decoded_frame
                .timestamp()
                .unwrap_or(self.stream_start_in_stream_units);
            let relative_time = presentation_time - self.stream_start_in_stream_units;
            decoded_frame.set_pts(Some(relative_time));
            is_past_the_range |=
                timestamp_from_stream_units(relative_time, self.stream_time_base) > self.stop_after;

            self.fill_gap_before(&decoded_frame, relative_time, filter_graph)?;
            self.filter_sound(&decoded_frame, relative_time, filter_graph)?;
        }
        Ok(is_past_the_range || self.filters_have_ended || self.output.is_stopped())
    }

    /// Sends silence through the filters for the sound the file does not have
    /// between what they received and `next_frame`, which starts at `start_time`.
    fn fill_gap_before(
        &mut self,
        next_frame: &ffmpeg::frame::Audio,
        start_time: i64,
        filter_graph: &mut ffmpeg::filter::Graph,
    ) -> Result<(), MediaError> {
        let sample_duration = self.position.sample_duration();
        let first_sample = start_time.rescale(self.stream_time_base, sample_duration);
        let mut missing_samples = self.position.missing_before(first_sample);
        if missing_samples == 0 || next_frame.samples() == 0 {
            return Ok(());
        }
        // In pieces of the frame's own length, made like it: the filters take no
        // other format.
        let Some(mut silence) = silence_like(next_frame) else {
            return Ok(());
        };
        while missing_samples > 0 && !self.filters_have_ended && !self.output.is_stopped() {
            let piece_samples = missing_samples.min(next_frame.samples() as i64);
            // Rounded up: a time before the range would have the piece trimmed.
            let piece_time = self.position.reached.rescale_with(
                sample_duration,
                self.stream_time_base,
                Rounding::Up,
            );
            silence.set_samples(piece_samples as usize);
            silence.set_pts(Some(piece_time));
            self.filter_sound(&silence, piece_time, filter_graph)?;
            missing_samples -= piece_samples;
        }
        Ok(())
    }

    /// Sends `frame`, which starts at `start_time` in the stream's time units,
    /// through the filters and hands over what they give for it. Does nothing once
    /// they have ended.
    fn filter_sound(
        &mut self,
        frame: &ffmpeg::frame::Audio,
        start_time: i64,
        filter_graph: &mut ffmpeg::filter::Graph,
    ) -> Result<(), MediaError> {
        if self.filters_have_ended {
            return Ok(());
        }
        match filter_input(filter_graph, self.file_path)?
            .source()
            .add(frame)
        {
            Ok(()) => {}
            Err(ffmpeg::Error::Eof) => self.filters_have_ended = true,
            Err(error) => {
                return Err(decoding_failure(
                    self.file_path,
                    "filtering the sound",
                    error,
                ));
            }
        }
        let first_sample =
            start_time.rescale(self.stream_time_base, self.position.sample_duration());
        self.position
            .move_past(first_sample, frame.samples() as i64);
        self.collect_filtered_samples(filter_graph)
    }

    /// Drains the decoder and the filters.
    fn finish(&mut self, filter_graph: &mut ffmpeg::filter::Graph) -> Result<(), MediaError> {
        // The decoder may refuse the end-of-file signal if it already received it.
        let _ = self.decoder.send_eof();
        self.move_decoded_frames_through(filter_graph)?;
        if !self.filters_have_ended {
            match filter_input(filter_graph, self.file_path)?.source().flush() {
                Ok(()) | Err(ffmpeg::Error::Eof) => {}
                Err(error) => {
                    return Err(decoding_failure(
                        self.file_path,
                        "finishing the sound filters",
                        error,
                    ));
                }
            }
        }
        self.collect_filtered_samples(filter_graph)
    }

    /// Hands over every frame the filters have ready.
    fn collect_filtered_samples(
        &mut self,
        filter_graph: &mut ffmpeg::filter::Graph,
    ) -> Result<(), MediaError> {
        let mut filtered_frame = ffmpeg::frame::Audio::empty();
        let mut output = filter_graph.get("out").ok_or_else(|| {
            decoding_failure(self.file_path, "filtering the sound", "missing output")
        })?;
        while output.sink().frame(&mut filtered_frame).is_ok() {
            let interleaved_value_count = filtered_frame.samples() * STEREO_CHANNEL_COUNT;
            let bytes = &filtered_frame.data(0)[..interleaved_value_count * BYTES_PER_FLOAT_SAMPLE];
            let (sample_bytes, _) = bytes.as_chunks::<BYTES_PER_FLOAT_SAMPLE>();
            self.converted_samples.clear();
            self.converted_samples
                .extend(sample_bytes.iter().map(|bytes| f32::from_ne_bytes(*bytes)));
            self.output.give(&self.converted_samples);
        }
        Ok(())
    }
}

/// A silent frame of the same length and format as `frame`. `None` when its
/// channels come in an order of the file's own, which is rare: `ffmpeg-next` would
/// have both frames share, then free, the one list that describes it.
fn silence_like(frame: &ffmpeg::frame::Audio) -> Option<ffmpeg::frame::Audio> {
    let channel_layout = frame.channel_layout();
    if channel_layout.0.order == AVChannelOrder::AV_CHANNEL_ORDER_CUSTOM {
        return None;
    }
    let mut silence = ffmpeg::frame::Audio::new(frame.format(), frame.samples(), channel_layout);
    silence.set_rate(frame.rate());
    // 8-bit samples count from 0 to 255: silence is in the middle.
    let silent_byte = match frame.format() {
        SampleFormat::U8(SampleLayout::Packed | SampleLayout::Planar) => 0x80,
        _ => 0,
    };
    for plane_index in 0..silence.planes() {
        silence.data_mut(plane_index).fill(silent_byte);
    }
    Some(silence)
}

/// The entry point of the filter graph.
fn filter_input(
    filter_graph: &mut ffmpeg::filter::Graph,
    file_path: &Path,
) -> Result<ffmpeg::filter::Context, MediaError> {
    filter_graph
        .get("in")
        .ok_or_else(|| decoding_failure(file_path, "filtering the sound", "missing input"))
}

/// Builds `in → atrim → asetpts → atempo… → aresample → aformat → out`.
fn build_filter_graph(
    decoder: &ffmpeg::decoder::Audio,
    stream_time_base: Rational,
    request: &AudioSegmentRequest,
    file_path: &Path,
) -> Result<ffmpeg::filter::Graph, MediaError> {
    let filter_failure =
        |error: ffmpeg::Error| decoding_failure(file_path, "preparing the sound filters", error);
    let mut filter_graph = new_sound_filter_graph();

    let channel_layout = decoder.channel_layout();
    let channel_layout_bits = if channel_layout.bits() == 0 {
        ffmpeg::ChannelLayout::default(channel_layout.channels().max(1)).bits()
    } else {
        channel_layout.bits()
    };
    let source_arguments = format!(
        "time_base={}/{}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
        stream_time_base.numerator(),
        stream_time_base.denominator(),
        decoder.rate(),
        decoder.format().name(),
        channel_layout_bits
    );
    let source_filter = ffmpeg::filter::find("abuffer")
        .ok_or_else(|| filter_failure(ffmpeg::Error::FilterNotFound))?;
    let sink_filter = ffmpeg::filter::find("abuffersink")
        .ok_or_else(|| filter_failure(ffmpeg::Error::FilterNotFound))?;
    filter_graph
        .add(&source_filter, "in", &source_arguments)
        .map_err(filter_failure)?;
    filter_graph
        .add(&sink_filter, "out", "")
        .map_err(filter_failure)?;

    let filter_chain = describe_filter_chain(request);
    filter_graph
        .output("in", 0)
        .and_then(|parser| parser.input("out", 0))
        .and_then(|parser| parser.parse(&filter_chain))
        .map_err(filter_failure)?;
    filter_graph.validate().map_err(filter_failure)?;
    Ok(filter_graph)
}

/// The text description of the filters between the decoder and the result.
fn describe_filter_chain(request: &AudioSegmentRequest) -> String {
    format!(
        "atrim=start={}:end={},asetpts=PTS-STARTPTS{},aresample={},aformat=sample_fmts=flt:channel_layouts=stereo",
        seconds_for_filter_argument(request.source_start),
        seconds_for_filter_argument(request.source_end),
        describe_tempo_filters(request.speed),
        request.output_sample_rate_in_hertz
    )
}

/// `,atempo=…` filters giving `speed` (nothing at normal speed).
fn describe_tempo_filters(speed: PlaybackSpeed) -> String {
    let mut remaining_speed = speed.as_multiplier();
    if (remaining_speed - 1.0).abs() < f64::EPSILON {
        return String::new();
    }
    let mut tempo_filters = String::new();
    while remaining_speed < SLOWEST_SINGLE_TEMPO {
        tempo_filters.push_str(&format!(",atempo={SLOWEST_SINGLE_TEMPO}"));
        remaining_speed /= SLOWEST_SINGLE_TEMPO;
    }
    tempo_filters.push_str(&format!(",atempo={remaining_speed:.6}"));
    tempo_filters
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A range from the file's tenth second, at 48 kHz.
    fn position_in_a_range() -> SoundPosition {
        SoundPosition::at_range_start(Timestamp::from_whole_seconds(10), 48_000)
    }

    #[test]
    fn sound_before_the_range_counts_for_nothing() {
        let mut position = position_in_a_range();
        assert_eq!(position.reached, 480_000);
        position.move_past(470_000, 1_024);
        assert_eq!(position.reached, 480_000);
        // This frame starts 100 samples before the range.
        position.move_past(479_900, 1_024);
        assert_eq!(position.reached, 480_924);
        position.move_past(480_924, 1_024);
        assert_eq!(position.reached, 481_948);
    }

    #[test]
    fn missing_sound_is_counted_from_what_the_range_reaches() {
        let mut position = position_in_a_range();
        // The range starts in a gap.
        assert_eq!(position.missing_before(500_000), 20_000);
        position.move_past(479_900, 1_024);
        for (next_sample, missing) in [
            (480_924, 0),
            // Sound that comes again is not cut.
            (480_000, 0),
            // Ten milliseconds are left; one sample more is a gap.
            (481_404, 0),
            (481_405, 481),
            (576_924, 96_000),
        ] {
            assert_eq!(
                position.missing_before(next_sample),
                missing,
                "{next_sample}"
            );
        }
    }

    #[test]
    fn small_irregularities_add_up_to_a_gap() {
        // Every frame is stamped a millisecond later than the sound it follows
        // ends: left alone, a minute of it would end three seconds early.
        let mut position = position_in_a_range();
        let mut filled = 0;
        for index in 0..100 {
            let first_sample = 480_000 + index * (1_024 + 48);
            let missing = position.missing_before(first_sample);
            position.reached += missing;
            filled += missing;
            position.move_past(first_sample, 1_024);
            assert!((first_sample + 1_024 - position.reached).abs() <= 480);
        }
        assert!(filled > 0);
    }

    #[test]
    fn silence_has_the_sound_s_format() {
        ffmpeg::init().unwrap();
        for (format, silent_byte) in [
            (SampleFormat::U8(SampleLayout::Packed), 0x80),
            (SampleFormat::I16(SampleLayout::Packed), 0),
            (SampleFormat::F32(SampleLayout::Planar), 0),
        ] {
            let mut sound = ffmpeg::frame::Audio::new(format, 64, ffmpeg::ChannelLayout::STEREO);
            sound.set_rate(48_000);
            for plane_index in 0..sound.planes() {
                sound.data_mut(plane_index).fill(0x55);
            }
            let silence = silence_like(&sound).unwrap();
            assert_eq!(
                (silence.format(), silence.samples(), silence.rate()),
                (format, 64, 48_000)
            );
            assert_eq!(silence.planes(), sound.planes());
            for plane_index in 0..silence.planes() {
                assert!(
                    silence
                        .data(plane_index)
                        .iter()
                        .all(|byte| *byte == silent_byte)
                );
            }
        }
    }

    #[test]
    fn normal_speed_needs_no_tempo_filter() {
        assert_eq!(describe_tempo_filters(PlaybackSpeed::NORMAL), "");
    }

    #[test]
    fn slow_speeds_chain_several_tempo_filters() {
        let tenth_speed = PlaybackSpeed::from_multiplier(0.1).unwrap();
        // 0.5 × 0.5 × 0.5 × 0.8 = 0.1, every factor within atempo's 0.5–100 range.
        assert_eq!(
            describe_tempo_filters(tenth_speed),
            ",atempo=0.5,atempo=0.5,atempo=0.5,atempo=0.800000"
        );
        let faster = PlaybackSpeed::from_multiplier(1.5).unwrap();
        assert_eq!(describe_tempo_filters(faster), ",atempo=1.500000");
    }
}

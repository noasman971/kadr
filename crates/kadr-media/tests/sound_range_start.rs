//! A range of a file's sound starts on the sample asked, wherever it is in the
//! file: it is the same range of the whole sound. A compressed sound cannot be
//! decoded from any place at once, and what the decoder does not give after a
//! jump must neither be missing nor make the range come early. Neither must sound
//! the file itself does not have: silence stands for it.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::{FrameRate, Timestamp};
use kadr_media::test_patterns::frame_index_barcode_yuv;
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, EncodingSpeed, ExportSinkSettings, FfmpegBackend,
    MediaBackend, SoundExportSinkSettings, SoundFileFormat, VideoCodec, VideoEncoderPreference,
    VideoQuality,
};

const FILE_LENGTH_IN_MILLISECONDS: u64 = 5_000;
const RANGE_LENGTH_IN_MILLISECONDS: u64 = 1_000;
/// Where the ranges start: whole samples at every rate here. Half of them are
/// closer to the file's start than what is decoded before a range (500 ms). None
/// reaches the file's end, where the tone stops short: a click, full of noise.
const RANGE_STARTS_IN_MILLISECONDS: [u64; 8] = [10, 130, 490, 500, 510, 1_000, 2_350, 3_700];
/// The rates of the files: a video's, a CD's and a voice recording's, whose
/// AAC frames last three times longer.
const SAMPLE_RATES: [u32; 3] = [48_000, 44_100, 16_000];
/// The most a sample may differ between two readings: an AAC decoder draws other
/// noise after each jump, which is hardly any in the tone used here. A range one
/// sample off would be 0.015 apart, even where the tone is the lowest.
const LARGEST_DIFFERENCE: f32 = 0.001;
/// The same, on average, for a sound played faster: the time stretch chooses where
/// to cut by comparing sounds, so a tiny difference may change its choice.
const LARGEST_MEAN_DIFFERENCE_WHEN_STRETCHED: f32 = 0.01;
/// The furthest shift looked for when a range is not in its place.
const LONGEST_SHIFT_IN_SAMPLES: usize = 5_000;
/// Samples per channel compared to find that shift.
const SAMPLES_COMPARED_FOR_A_SHIFT: usize = 2_000;

fn backend() -> FfmpegBackend {
    FfmpegBackend::new().unwrap()
}

/// A tone rising from 300 to 2 800 Hz: no moment of it is like another, so any
/// shift shows. It has no noise on purpose: AAC may keep only the level of a noisy
/// band, for which the decoder then draws other noise after each jump.
fn rising_tone(sample_rate: u32) -> AudioBuffer {
    let samples = (0..samples_in(FILE_LENGTH_IN_MILLISECONDS, sample_rate))
        .flat_map(|frame| {
            let time = frame as f64 / f64::from(sample_rate);
            let phase = std::f64::consts::TAU * (300.0 * time + 250.0 * time * time);
            [phase.sin() as f32 * 0.4, phase.cos() as f32 * 0.4]
        })
        .collect();
    AudioBuffer::from_interleaved_stereo(sample_rate, samples)
}

/// Writes `sound` alone, or returns `None` when this FFmpeg cannot.
fn write_sound_file(
    directory: &Path,
    format: SoundFileFormat,
    sound: &AudioBuffer,
) -> Option<PathBuf> {
    if let Some(reason) = backend()
        .export_capabilities()
        .sound_unavailability_reason(format)
    {
        eprintln!("{format:?} skipped: {reason}");
        return None;
    }
    let sample_rate = sound.sample_rate_in_hertz();
    let output_path = directory.join(format!("{sample_rate}.{}", format.file_extension()));
    let mut sink = backend()
        .create_sound_export_sink(&SoundExportSinkSettings {
            output_path: output_path.clone(),
            audio_sample_rate_in_hertz: sample_rate,
            format,
        })
        .unwrap();
    sink.write_audio(sound).unwrap();
    sink.finish().unwrap();
    Some(output_path)
}

fn samples_in(milliseconds: u64, sample_rate: u32) -> usize {
    (milliseconds * u64::from(sample_rate) / 1_000) as usize
}

/// The whole sound of a test file, interleaved.
fn read_whole_sound(file_path: &Path, sample_rate: u32) -> Vec<f32> {
    read_sound(
        file_path,
        0,
        FILE_LENGTH_IN_MILLISECONDS,
        PlaybackSpeed::NORMAL,
        sample_rate,
    )
}

/// The second of a test file's sound from `start`, at `speed`.
fn read_range(
    file_path: &Path,
    start_in_milliseconds: u64,
    speed: PlaybackSpeed,
    sample_rate: u32,
) -> Vec<f32> {
    let end = start_in_milliseconds + RANGE_LENGTH_IN_MILLISECONDS;
    read_sound(file_path, start_in_milliseconds, end, speed, sample_rate)
}

/// The interleaved samples of `file_path` from `start` to `end`, at `speed`.
fn read_sound(
    file_path: &Path,
    start_in_milliseconds: u64,
    end_in_milliseconds: u64,
    speed: PlaybackSpeed,
    sample_rate: u32,
) -> Vec<f32> {
    let samples = samples_in(end_in_milliseconds - start_in_milliseconds, sample_rate) as f64;
    backend()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: file_path.to_path_buf(),
            source_start: Timestamp::from_milliseconds(start_in_milliseconds),
            source_end: Timestamp::from_milliseconds(end_in_milliseconds),
            speed,
            output_sample_rate_in_hertz: sample_rate,
            output_samples_per_channel: (samples / speed.as_multiplier()) as usize,
        })
        .unwrap()
        .interleaved_samples()
        .to_vec()
}

/// Copies the compressed sound of `source`, an M4A file, into another one,
/// `destination`. `new_time` gives the time of each packet, in samples, from its
/// number and its time, or `None` to leave it out.
fn copy_sound(
    source: &Path,
    destination: &Path,
    sample_rate: u32,
    new_time: impl Fn(usize, i64) -> Option<i64>,
) {
    ffmpeg::init().unwrap();
    let mut input = ffmpeg::format::input(source).unwrap();
    let sound = input.streams().best(ffmpeg::media::Type::Audio).unwrap();
    let in_samples = ffmpeg::Rational(1, sample_rate as i32);
    assert_eq!(sound.time_base(), in_samples);
    let mut output = ffmpeg::format::output(destination).unwrap();
    let mut output_stream = output
        .add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::None))
        .unwrap();
    output_stream.set_parameters(sound.parameters());
    output_stream.set_time_base(in_samples);
    output.write_header().unwrap();
    let output_time_base = output.stream(0).unwrap().time_base();
    for (index, (_, mut packet)) in input.packets().enumerate() {
        let Some(time) = new_time(index, packet.pts().unwrap()) else {
            continue;
        };
        packet.set_pts(Some(time));
        packet.set_dts(Some(time));
        packet.rescale_ts(in_samples, output_time_base);
        packet.set_position(-1);
        packet.set_stream(0);
        packet.write_interleaved(&mut output).unwrap();
    }
    output.write_trailer().unwrap();
}

/// The largest difference between the samples of two sounds.
fn largest_difference(first: &[f32], second: &[f32]) -> f32 {
    first
        .iter()
        .zip(second)
        .map(|(first, second)| (first - second).abs())
        .fold(0.0, f32::max)
}

/// The mean difference between the samples of two sounds.
fn mean_difference(first: &[f32], second: &[f32]) -> f32 {
    let total: f32 = first
        .iter()
        .zip(second)
        .map(|(first, second)| (first - second).abs())
        .sum();
    total / first.len().min(second.len()).max(1) as f32
}

/// How many samples before its place `range` is, which should start at
/// `start_sample` of `whole`: the shift that makes them the most alike.
fn samples_early(range: &[f32], whole: &[f32], start_sample: usize) -> usize {
    // From the middle of the range: its start may be wrong in itself.
    let middle_sample = range.len() / 4;
    let compared = &range[middle_sample * 2..][..SAMPLES_COMPARED_FOR_A_SHIFT * 2];
    let place = start_sample + middle_sample;
    (0..LONGEST_SHIFT_IN_SAMPLES)
        .filter_map(|shift| Some((shift, whole.get((place + shift) * 2..)?)))
        .map(|(shift, from_there)| (shift, mean_difference(compared, from_there)))
        .min_by(|first, second| first.1.total_cmp(&second.1))
        .map_or(0, |(shift, _)| shift)
}

/// Checks that every range of the sounds in `format`, at each of the
/// [`SAMPLE_RATES`], is the same range of its whole sound.
fn check_ranges_of(format: SoundFileFormat) {
    let directory = tempfile::tempdir().unwrap();
    let mut problems = Vec::new();
    for sample_rate in SAMPLE_RATES {
        let Some(file) = write_sound_file(directory.path(), format, &rising_tone(sample_rate))
        else {
            continue;
        };
        let whole = read_whole_sound(&file, sample_rate);
        for start in RANGE_STARTS_IN_MILLISECONDS {
            let range = read_range(&file, start, PlaybackSpeed::NORMAL, sample_rate);
            let first_sample = samples_in(start, sample_rate);
            let expected = &whole[first_sample * 2..][..range.len()];
            let difference = largest_difference(&range, expected);
            if difference > LARGEST_DIFFERENCE {
                problems.push(format!(
                    "at {sample_rate} Hz, from {start} ms: {} samples early, {difference} apart",
                    samples_early(&range, &whole, first_sample),
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{format:?}:\n{}", problems.join("\n"));
}

#[test]
fn a_range_of_an_aac_file_is_that_range_of_the_whole_sound() {
    check_ranges_of(SoundFileFormat::AacInM4a);
}

#[test]
fn a_range_of_an_mp3_file_is_that_range_of_the_whole_sound() {
    check_ranges_of(SoundFileFormat::Mp3);
}

/// Writes `sound` beside pictures, which a file stores among it, and returns the video.
fn write_video_with(directory: &Path, sound: &AudioBuffer) -> PathBuf {
    let sample_rate = sound.sample_rate_in_hertz();
    let output_path = directory.join(format!("{sample_rate}.mp4"));
    let mut sink = backend()
        .create_export_sink(&ExportSinkSettings {
            output_path: output_path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 240,
            frame_rate: FrameRate::FPS_30,
            audio_sample_rate_in_hertz: sample_rate,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    for frame_number in 0..FILE_LENGTH_IN_MILLISECONDS * 30 / 1_000 {
        let picture = frame_index_barcode_yuv(320, 240, frame_number as u32);
        sink.write_video_frame(&picture).unwrap();
    }
    sink.write_audio(sound).unwrap();
    sink.finish().unwrap();
    output_path
}

#[test]
fn a_range_of_a_video_s_sound_is_that_range_of_the_whole_sound() {
    let directory = tempfile::tempdir().unwrap();
    for sample_rate in [48_000, 16_000] {
        let video = write_video_with(directory.path(), &rising_tone(sample_rate));
        let whole = read_whole_sound(&video, sample_rate);
        // The sound alone, with no picture on the way.
        let sound_alone = write_sound_file(
            directory.path(),
            SoundFileFormat::AacInM4a,
            &rising_tone(sample_rate),
        )
        .unwrap();
        let heard = samples_in(4_800, sample_rate) * 2;
        assert_eq!(
            whole[..heard],
            read_whole_sound(&sound_alone, sample_rate)[..heard],
            "at {sample_rate} Hz: the pictures change nothing to the sound"
        );
        // Asked twice, in another order: what was read before changes nothing.
        let starts = RANGE_STARTS_IN_MILLISECONDS;
        for start in starts.into_iter().chain(starts.into_iter().rev()) {
            let range = read_range(&video, start, PlaybackSpeed::NORMAL, sample_rate);
            let expected = &whole[samples_in(start, sample_rate) * 2..][..range.len()];
            let difference = largest_difference(&range, expected);
            assert!(
                difference <= LARGEST_DIFFERENCE,
                "at {sample_rate} Hz, from {start} ms: {difference} apart"
            );
        }
    }
}

#[test]
fn what_follows_missing_sound_stays_in_its_place() {
    let directory = tempfile::tempdir().unwrap();
    let mut problems = Vec::new();
    for sample_rate in SAMPLE_RATES {
        let complete_file = write_sound_file(
            directory.path(),
            SoundFileFormat::AacInM4a,
            &rising_tone(sample_rate),
        )
        .unwrap();
        let complete = read_whole_sound(&complete_file, sample_rate);
        // From 2 to 3 s, rounded to whole frames, the file has no sound.
        let file = directory
            .path()
            .join(format!("{sample_rate}-with-a-gap.m4a"));
        let missing = i64::from(sample_rate) * 2..i64::from(sample_rate) * 3;
        copy_sound(&complete_file, &file, sample_rate, |_, time| {
            (!missing.contains(&time)).then_some(time)
        });
        let whole = read_whole_sound(&file, sample_rate);

        let from = |milliseconds: u64| samples_in(milliseconds, sample_rate) * 2;
        // The file's very end is left out: the tone stops short there.
        let after_the_gap = from(3_200)..from(4_800);
        assert_eq!(whole[..from(2_000)], complete[..from(2_000)]);
        // An AAC frame lasts 64 ms at 16 kHz.
        assert!(whole[from(2_070)..from(3_000)].iter().all(|s| *s == 0.0));
        let difference = largest_difference(
            &whole[after_the_gap.clone()],
            &complete[after_the_gap.clone()],
        );
        if difference > LARGEST_DIFFERENCE {
            problems.push(format!(
                "at {sample_rate} Hz: {} samples early after the gap, {difference} apart",
                samples_early(&whole[after_the_gap], &complete, from(3_200) / 2),
            ));
        }
        // Before the gap, up to it, across each of its ends, within it, after it.
        for start in [500, 1_000, 1_500, 2_020, 2_350, 2_900, 3_020, 3_400, 3_700] {
            let range = read_range(&file, start, PlaybackSpeed::NORMAL, sample_rate);
            let expected = &whole[from(start)..][..range.len()];
            let difference = largest_difference(&range, expected);
            if difference > LARGEST_DIFFERENCE {
                problems.push(format!(
                    "at {sample_rate} Hz, from {start} ms: {difference} apart from the whole"
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn sound_with_slightly_irregular_times_gets_no_silence() {
    let directory = tempfile::tempdir().unwrap();
    for sample_rate in SAMPLE_RATES {
        let exact_file = write_sound_file(
            directory.path(),
            SoundFileFormat::AacInM4a,
            &rising_tone(sample_rate),
        )
        .unwrap();
        let exact = read_whole_sound(&exact_file, sample_rate);
        let samples_in_a_millisecond = f64::from(sample_rate) / 1_000.0;
        // Up to 4 ms before or after its place, as a phone's clock may stamp it.
        let irregular = |index: usize, time: i64| {
            let shift = [0.0, 3.0, -2.0, 4.0, 1.0, -4.0, 2.0][index % 7];
            time + (shift * samples_in_a_millisecond) as i64
        };
        // To the closest millisecond, as Matroska stores it.
        let rounded = |_: usize, time: i64| {
            let milliseconds = (time as f64 / samples_in_a_millisecond).round();
            (milliseconds * samples_in_a_millisecond).round() as i64
        };
        let check = |name: &str, new_time: &dyn Fn(usize, i64) -> i64| {
            let file = directory.path().join(format!("{sample_rate}-{name}.m4a"));
            // The first packets hold what the encoder adds before the sound.
            copy_sound(&exact_file, &file, sample_rate, |index, time| {
                Some(if index < 7 {
                    time
                } else {
                    new_time(index, time)
                })
            });
            let sound = read_whole_sound(&file, sample_rate);
            // But for the last frames, which their own times cut at the end.
            let compared = samples_in(4_800, sample_rate) * 2;
            let difference = largest_difference(&sound[..compared], &exact[..compared]);
            assert!(
                difference <= LARGEST_DIFFERENCE,
                "{name} times at {sample_rate} Hz: {} samples late, {difference} apart",
                samples_early(&exact, &sound, 0)
            );
        };
        check("irregular", &irregular);
        check("rounded", &rounded);
    }
}

/// Writes `sound` in MP2, as DVDs and old cameras do, into the format `path` ends with.
/// The packets whose number `is_damaged` picks hold nothing a decoder can read.
fn write_mp2_sound(path: &Path, sound: &AudioBuffer, is_damaged: impl Fn(usize) -> bool) {
    ffmpeg::init().unwrap();
    let sample_rate = sound.sample_rate_in_hertz();
    let codec = ffmpeg::encoder::find_by_name("mp2").unwrap();
    let time_base = ffmpeg::Rational(1, sample_rate as i32);
    let format = ffmpeg::format::Sample::I16(ffmpeg::format::sample::Type::Packed);
    let mut output = ffmpeg::format::output(path).unwrap();
    let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
        .encoder()
        .audio()
        .unwrap();
    encoder.set_rate(sample_rate as i32);
    encoder.set_format(format);
    encoder.set_channel_layout(ffmpeg::ChannelLayout::STEREO);
    encoder.set_time_base(time_base);
    encoder.set_bit_rate(256_000);
    let mut encoder = encoder.open().unwrap();
    let mut stream = output.add_stream(codec).unwrap();
    stream.set_time_base(time_base);
    stream.set_parameters(&encoder);
    output.write_header().unwrap();
    let mut packet_number = 0;
    let mut write_ready_packets = |encoder: &mut ffmpeg::encoder::Audio| {
        let mut packet = ffmpeg::Packet::empty();
        while encoder.receive_packet(&mut packet).is_ok() {
            if is_damaged(packet_number) {
                packet.data_mut().unwrap().fill(0);
            }
            packet_number += 1;
            packet.set_stream(0);
            packet.rescale_ts(time_base, output.stream(0).unwrap().time_base());
            packet.write_interleaved(&mut output).unwrap();
        }
    };
    let samples_per_frame = encoder.frame_size() as usize;
    let frames = sound
        .interleaved_samples()
        .chunks_exact(samples_per_frame * 2);
    for (index, samples) in frames.enumerate() {
        let layout = ffmpeg::ChannelLayout::STEREO;
        let mut frame = ffmpeg::frame::Audio::new(format, samples_per_frame, layout);
        frame.set_rate(sample_rate);
        frame.set_pts(Some((index * samples_per_frame) as i64));
        let (stored_samples, _) = frame.data_mut(0).as_chunks_mut::<2>();
        for (stored, sample) in stored_samples.iter_mut().zip(samples) {
            *stored = ((sample * 32_767.0) as i16).to_ne_bytes();
        }
        encoder.send_frame(&frame).unwrap();
        write_ready_packets(&mut encoder);
    }
    encoder.send_eof().unwrap();
    write_ready_packets(&mut encoder);
    output.write_trailer().unwrap();
}

/// A jump in an MPEG-PS file lands in the middle of a compressed frame, whose end the
/// decoder refuses: the export of any clip cut in a `.mpg` file with sound failed.
#[test]
fn a_range_of_an_mpeg_ps_file_is_that_range_of_the_whole_sound() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("camera.mpg");
    let sample_rate = 48_000;
    write_mp2_sound(&file, &rising_tone(sample_rate), |_| false);
    let whole = read_whole_sound(&file, sample_rate);
    for start in RANGE_STARTS_IN_MILLISECONDS {
        let range = read_range(&file, start, PlaybackSpeed::NORMAL, sample_rate);
        let first_sample = samples_in(start, sample_rate);
        let difference = largest_difference(&range, &whole[first_sample * 2..][..range.len()]);
        assert!(
            difference <= LARGEST_DIFFERENCE,
            "from {start} ms: {} samples early, {difference} apart",
            samples_early(&range, &whole, first_sample)
        );
    }
}

#[test]
fn silence_stands_for_a_damaged_packet_and_nothing_else_moves() {
    let directory = tempfile::tempdir().unwrap();
    let sample_rate = 48_000;
    let [complete, damaged] = [("complete", usize::MAX), ("damaged", 60)].map(|(name, number)| {
        // NUT, FFmpeg's own format, stores the packets as they are, with exact times.
        let file = directory.path().join(format!("{name}.nut"));
        write_mp2_sound(&file, &rising_tone(sample_rate), |packet| packet == number);
        read_whole_sound(&file, sample_rate)
    });
    let from = |milliseconds: u64| samples_in(milliseconds, sample_rate) * 2;
    // The 60th packet holds 24 ms from 1 440, 10 ms late as MP2 encoders are; the
    // decoder mixes the start of each packet with the end of the one before.
    assert!(damaged[from(1_455)..from(1_460)].iter().all(|s| *s == 0.0));
    for unharmed in [from(0)..from(1_425), from(1_500)..from(4_800)] {
        let difference =
            largest_difference(&damaged[unharmed.clone()], &complete[unharmed.clone()]);
        assert!(
            difference <= LARGEST_DIFFERENCE,
            "{unharmed:?}: {difference}"
        );
    }
}

#[test]
fn a_sound_damaged_from_end_to_end_is_not_given_as_silence() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("unreadable.nut");
    write_mp2_sound(&file, &rising_tone(48_000), |packet| packet > 0);
    let answer = backend().decode_audio_segment(&AudioSegmentRequest {
        file_path: file,
        source_start: Timestamp::from_milliseconds(4_000),
        source_end: Timestamp::from_milliseconds(4_500),
        speed: PlaybackSpeed::NORMAL,
        output_sample_rate_in_hertz: 48_000,
        output_samples_per_channel: 24_000,
    });
    let error = answer.expect_err("nothing of that range can be decoded");
    assert!(error.to_string().contains("audio packet"), "{error}");
}

#[test]
fn a_range_played_faster_starts_on_time_too() {
    let directory = tempfile::tempdir().unwrap();
    let sample_rate = 48_000;
    let compressed = write_sound_file(
        directory.path(),
        SoundFileFormat::AacInM4a,
        &rising_tone(sample_rate),
    )
    .unwrap();
    // The same sound uncompressed, which is read from any sample at once.
    let whole = read_whole_sound(&compressed, sample_rate);
    let uncompressed = write_sound_file(
        directory.path(),
        SoundFileFormat::Wav,
        &AudioBuffer::from_interleaved_stereo(sample_rate, whole),
    )
    .unwrap();
    let speed = PlaybackSpeed::from_fraction(3, 2).unwrap();
    for start in RANGE_STARTS_IN_MILLISECONDS {
        let range = read_range(&compressed, start, speed, sample_rate);
        let expected = read_range(&uncompressed, start, speed, sample_rate);
        let difference = mean_difference(&range, &expected);
        assert!(
            difference <= LARGEST_MEAN_DIFFERENCE_WHEN_STRETCHED,
            "from {start} ms: {difference} apart"
        );
    }
}

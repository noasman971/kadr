//! Checks Kadr's own MP4 writer ([`crate::mp4_writer`]), which Android exports with, by
//! reading its files with FFmpeg: every picture is the right one at its exact time, and
//! the sound is in place.

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use kadr_core::clip::PlaybackSpeed;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};

use super::joined_stream::extradata_of;
use crate::backend::{
    AudioSegmentRequest, EncodingSpeed, ExportSinkSettings, MediaBackend, VideoEncoderPreference,
};
use crate::compressed_video::{DecodingTimes, JoinedStreams, TrackClock};
use crate::export_formats::{VideoCodec, VideoQuality};
use crate::mp4_writer::{Mp4Writer, PictureTrack, SoundTrack};
use crate::picture_turning::turned_upright;
use crate::test_patterns::{
    BeepPattern, find_beep_starts, frame_index_barcode_yuv, read_frame_index_barcode,
};
use crate::{FfmpegBackend, VideoFrame};

const SAMPLE_RATE: u32 = 48_000;
/// Samples FFmpeg's AAC encoder puts before the sound.
const PRIMING_SAMPLES: u64 = 1_024;
const SAMPLES_PER_FRAME: u64 = 1_024;
const FRAME_COUNT: u32 = 120;

/// What a test writes: its codec, its rate, and how its pictures lie in the file.
#[derive(Clone, Copy)]
struct Written {
    codec: VideoCodec,
    frame_rate: FrameRate,
    orientation: PictureOrientation,
}

impl Written {
    fn upright(codec: VideoCodec, frame_rate: FrameRate) -> Self {
        Self {
            codec,
            frame_rate,
            orientation: PictureOrientation::UPRIGHT,
        }
    }

    fn duration(self) -> TimeSpan {
        self.frame_rate
            .timestamp_of_frame(u64::from(FRAME_COUNT))
            .span_since(Timestamp::ZERO)
            .unwrap()
    }

    /// Frame `number` as it is stored: it shows its number once upright.
    fn stored_frame(self, number: u32) -> VideoFrame {
        let (width, height) = if self.orientation.is_transposed {
            (192, 320)
        } else {
            (320, 192)
        };
        turned_upright(
            frame_index_barcode_yuv(width, height, number),
            self.orientation.undone(),
        )
    }
}

fn has_encoder_of(codec: VideoCodec) -> bool {
    let software = VideoEncoderPreference::SoftwareOnly;
    FfmpegBackend::new()
        .unwrap()
        .export_capabilities()
        .video_unavailability_reason(codec, software)
        .is_none()
}

/// A video whose pictures are stored as `written` says, without a word on how to turn them.
fn write_source(folder: &Path, written: Written) -> PathBuf {
    let path = folder.join("source.mp4");
    let mut sink = FfmpegBackend::new()
        .unwrap()
        .create_export_sink(&ExportSinkSettings {
            output_path: path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 192,
            frame_rate: written.frame_rate,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: written.codec,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Balanced,
        })
        .unwrap();
    for number in 0..FRAME_COUNT {
        sink.write_video_frame(&written.stored_frame(number))
            .unwrap();
    }
    let duration = written.duration();
    let beeps = BeepPattern::every_second(1_000.0, 0.5, duration, TimeSpan::from_milliseconds(100));
    sink.write_audio(&beeps.render(SAMPLE_RATE, duration))
        .unwrap();
    sink.finish().unwrap();
    path
}

/// The frames of sound of `path`, compressed, and the settings they are decoded with.
fn compressed_sound_of(path: &Path) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut input = ffmpeg::format::input(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Audio).unwrap();
    let index = stream.index();
    let settings = extradata_of(&stream.parameters()).to_vec();
    let frames = input
        .packets()
        .filter(|(stream, _)| stream.index() == index)
        .map(|(_, packet)| packet.data().unwrap().to_vec())
        .collect();
    (frames, settings)
}

/// Writes the pictures and the sound of `source` in another file, as an export that copies
/// them all does.
fn copy_with_the_writer(source: &Path, copy: &Path, written: Written) {
    let mut video = FfmpegBackend::new()
        .unwrap()
        .open_compressed_video(source, None)
        .unwrap();
    let stream = video.stream().clone();
    let mut streams = JoinedStreams::new(stream.codec);
    streams.add_stream(&stream.parameter_sets).unwrap();
    let clock = TrackClock::for_frame_rate(written.frame_rate);
    let reorder_depth = stream.reorder_depth.unwrap();
    // As an encoder for exports leaves them: some pictures wait for later ones.
    assert!(reorder_depth > 0);
    let mut decoding_times = DecodingTimes::new(clock, reorder_depth);
    let (sound_frames, decoder_settings) = compressed_sound_of(source);
    // As the export does: no frame that would end after the pictures.
    let samples = written.duration().ticks() * u64::from(SAMPLE_RATE) / TICKS_PER_SECOND;
    let frame_count = (PRIMING_SAMPLES + samples) / SAMPLES_PER_FRAME;
    let mut sound_frames = sound_frames.into_iter().take(frame_count as usize);

    let mut writer = Mp4Writer::create(copy, stream.codec, clock, SAMPLE_RATE).unwrap();
    let mut picture_count = 0;
    while let Some(picture) = video.next_picture().unwrap() {
        let shown_at = clock.units_at(picture.start);
        let data = streams.renumbered_picture(0, &picture.data).unwrap();
        writer
            .write_picture(
                &data,
                decoding_times.time_of_next(shown_at).unwrap(),
                shown_at,
                picture.is_keyframe,
            )
            .unwrap();
        picture_count += 1;
        for frame in sound_frames.by_ref().take(1) {
            writer.write_sound_frame(&frame).unwrap();
        }
    }
    assert_eq!(picture_count, FRAME_COUNT);
    for frame in sound_frames {
        writer.write_sound_frame(&frame).unwrap();
    }
    writer
        .finish(
            PictureTrack {
                stored_size: stream.stored_size,
                orientation: written.orientation,
                configuration_record: &streams.configuration_record().unwrap(),
            },
            SoundTrack {
                decoder_settings: &decoder_settings,
                priming_samples: PRIMING_SAMPLES,
            },
        )
        .unwrap();
}

fn check_every_frame(path: &Path, frame_rate: FrameRate) {
    let mut video = FfmpegBackend::new()
        .unwrap()
        .open_video_source(path)
        .unwrap();
    let mut number_at = |time: Timestamp| read_frame_index_barcode(&video.frame_at(time).unwrap());
    let one_tick = TimeSpan::from_ticks(1);
    for frame in 0..FRAME_COUNT {
        let start = frame_rate.timestamp_of_frame(u64::from(frame));
        let end = frame_rate.timestamp_of_frame(u64::from(frame) + 1);
        assert_eq!(number_at(start), frame);
        assert_eq!(number_at(end.checked_sub(one_tick).unwrap()), frame);
    }
    // And after jumps.
    for frame in [97, 3, 64, 65, 0, FRAME_COUNT - 1] {
        assert_eq!(
            number_at(frame_rate.timestamp_of_frame(u64::from(frame))),
            frame
        );
    }
}

fn beeps_of(path: &Path, duration: TimeSpan) -> Vec<Timestamp> {
    let sound = FfmpegBackend::new()
        .unwrap()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO + duration,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: 4 * SAMPLE_RATE as usize,
        })
        .unwrap();
    find_beep_starts(&sound, 1_000.0)
}

fn check_written_file(written: Written) {
    let folder = tempfile::tempdir().unwrap();
    let source = write_source(folder.path(), written);
    let copy = folder.path().join("copy.mp4");
    copy_with_the_writer(&source, &copy, written);

    let backend = FfmpegBackend::new().unwrap();
    let description = backend.probe(&copy).unwrap();
    assert_eq!(description.frame_rate, Some(written.frame_rate));
    let duration = description.duration.unwrap().ticks();
    let difference = duration.abs_diff(written.duration().ticks());
    // FFmpeg gives the length of a file in microseconds.
    assert!(difference <= TimeSpan::from_milliseconds(1).ticks() / 1_000 + 1);
    let size = description.picture_size.unwrap();
    let is_turned = size.height_in_pixels > size.width_in_pixels;
    assert_eq!(is_turned, written.orientation.is_transposed);

    check_every_frame(&copy, written.frame_rate);
    // The very same sound, at the same place.
    let beeps = beeps_of(&copy, written.duration());
    assert_eq!(beeps, beeps_of(&source, written.duration()));
    assert!(beeps.len() >= 4);
    for (second, beep) in beeps.iter().enumerate() {
        let expected = Timestamp::from_milliseconds(1_000 * second as u64);
        assert!(beep.ticks().abs_diff(expected.ticks()) < TimeSpan::from_milliseconds(10).ticks());
    }
}

#[test]
fn h264_pictures_out_of_order_are_shown_at_their_exact_times() {
    check_written_file(Written::upright(VideoCodec::H264, FrameRate::FPS_30));
}

#[test]
fn hevc_pictures_out_of_order_are_shown_at_their_exact_times() {
    if has_encoder_of(VideoCodec::Hevc) {
        check_written_file(Written::upright(VideoCodec::Hevc, FrameRate::FPS_25));
    }
}

#[test]
fn a_rate_that_is_not_a_whole_number_does_not_drift() {
    check_written_file(Written::upright(VideoCodec::H264, FrameRate::FPS_29_97));
}

#[test]
fn pictures_stored_lying_are_shown_upright() {
    for orientation in [
        PictureOrientation::QUARTER_TURN_CLOCKWISE,
        PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE,
    ] {
        check_written_file(Written {
            orientation,
            ..Written::upright(VideoCodec::H264, FrameRate::FPS_30)
        });
    }
}

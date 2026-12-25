//! Exports that copy the parts of videos nothing changes (decision record 0160): each frame
//! and the sound must be those of the export that encodes everything.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
};
use kadr_core::effect::{
    BlurOffStretch, ColorAdjustment, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin,
    TrackedBlur, TrackingConfidence,
};
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::{
    CopySurvey, ExportCancellation, ExportError, ExportReport, ExportRequest, NotCopiedReason,
    RendererPreference, WantedEncoding, export_project, survey_copyable_parts,
};
use kadr_media::compressed_video::{
    CompressedPicture, CompressedVideoSource, CompressedVideoStream, CopyObstacle, JoinedVideo,
    JoiningExportSink,
};
use kadr_media::test_patterns::{
    BeepPattern, find_beep_starts, frame_index_barcode_yuv, read_frame_index_barcode,
};
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, EncodingSpeed, ExportCapabilities, ExportSink,
    ExportSinkSettings, MediaBackend, MediaError, VideoCodec, VideoEncoderPreference, VideoFrame,
    VideoFrameSource, VideoQuality,
};

mod support;
use support::{TestMediaBackend, keep_export_for_inspection, test_media_backend};

const SIZE: PictureSize = PictureSize {
    width_in_pixels: 320,
    height_in_pixels: 192,
};
const FRAME_RATE: FrameRate = FrameRate::FPS_30;
const SAMPLE_RATE: u32 = 48_000;
/// The frames of a test video: 8 s.
const VIDEO_FRAME_COUNT: u32 = 240;

fn frame_time(frame: u64) -> Timestamp {
    FRAME_RATE.timestamp_of_frame(frame)
}

/// A video whose frames show their numbers, from `first_number`, with a beep every second.
fn write_video(path: &Path, size: PictureSize, codec: VideoCodec, first_number: u32) {
    let backend = test_media_backend();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.to_path_buf(),
            width_in_pixels: size.width_in_pixels,
            height_in_pixels: size.height_in_pixels,
            frame_rate: FRAME_RATE,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: codec,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    for number in first_number..first_number + VIDEO_FRAME_COUNT {
        let picture = frame_index_barcode_yuv(size.width_in_pixels, size.height_in_pixels, number);
        sink.write_video_frame(&picture).unwrap();
    }
    let duration = TimeSpan::from_whole_seconds(8);
    let beeps = BeepPattern::every_second(1_000.0, 0.5, duration, TimeSpan::from_milliseconds(100));
    sink.write_audio(&beeps.render(SAMPLE_RATE, duration))
        .unwrap();
    sink.finish().unwrap();
}

/// A project being edited, with one video track.
struct Editing {
    session: EditSession,
    video_track: TrackId,
    next_frame: u64,
}

impl Editing {
    fn on_canvas(canvas_size: PictureSize) -> Self {
        let settings = ProjectSettings {
            canvas_size,
            frame_rate: FRAME_RATE,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            ..ProjectSettings::landscape_1080p()
        };
        let mut session = EditSession::new(Project::new(settings)).unwrap();
        let video_track = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        Self {
            session,
            video_track,
            next_frame: 0,
        }
    }

    /// Adds the frames `frames` of `video` after the last clip.
    fn add(&mut self, video: &Path, frames: Range<u64>) -> ClipId {
        let description = test_media_backend().probe(video).unwrap();
        let media = self
            .session
            .execute(ImportMedia::new(description))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let clip = self
            .session
            .execute(AddClip::media(
                self.video_track,
                media,
                frame_time(frames.start),
                frame_time(frames.end),
                frame_time(self.next_frame),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        self.next_frame += frames.end - frames.start;
        clip
    }

    fn add_effect(&mut self, clip: ClipId, effect: EffectKind) {
        self.session.execute(AddEffect::new(clip, effect)).unwrap();
    }

    fn add_title(&mut self, frames: Range<u64>) {
        let track = self
            .session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        self.session
            .execute(AddClip::text(
                track,
                "Hi",
                TimeSpan::from_ticks(frame_time(frames.end - frames.start).ticks()),
                frame_time(frames.start),
            ))
            .unwrap();
    }

    fn project(&self) -> &Project {
        self.session.project()
    }

    fn frame_count(&self) -> u64 {
        FRAME_RATE.frame_count_covering(self.project().timeline().duration())
    }
}

fn request(output_path: &Path, codec: VideoCodec, copies_unchanged_parts: bool) -> ExportRequest {
    ExportRequest {
        output_path: output_path.to_path_buf(),
        video_codec: codec,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
        encoding_speed: EncodingSpeed::Fast,
        renderer_preference: RendererPreference::CpuOnly,
        copies_unchanged_parts,
    }
}

fn export(
    project: &Project,
    backend: &dyn MediaBackend,
    output_path: &Path,
    codec: VideoCodec,
    copies_unchanged_parts: bool,
) -> ExportReport {
    let mut last_progress = None;
    let report = export_project(
        project,
        backend,
        &request(output_path, codec, copies_unchanged_parts),
        &mut |progress| last_progress = Some(progress),
        &ExportCancellation::new(),
    )
    .unwrap();
    let progress = last_progress.unwrap();
    assert_eq!(progress.encoded_frame_count, report.frame_count);
    assert_eq!(progress.copied_frame_count, report.copied_frame_count);
    assert_eq!(progress.total_copied_frame_count, report.copied_frame_count);
    report
}

/// What copying the unchanged parts of `project` would copy, `codec` being asked for.
fn survey(project: &Project, backend: &dyn MediaBackend, codec: VideoCodec) -> CopySurvey {
    let wanted = WantedEncoding {
        video_codec: codec,
        encoder_preference: VideoEncoderPreference::SoftwareOnly,
    };
    survey_copyable_parts(project, backend, wanted, &ExportCancellation::new()).unwrap()
}

fn numbers_shown_by(path: &Path, frame_count: u64) -> Vec<u32> {
    let mut source = test_media_backend().open_video_source(path).unwrap();
    (0..frame_count)
        .map(|frame| read_frame_index_barcode(&source.frame_at(frame_time(frame)).unwrap()))
        .collect()
}

fn beeps_heard_in(path: &Path, duration: TimeSpan) -> Vec<Timestamp> {
    let sound = test_media_backend()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO + duration,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: usize::try_from(
                duration.ticks() / (kadr_core::time::TICKS_PER_SECOND / u64::from(SAMPLE_RATE)),
            )
            .unwrap(),
        })
        .unwrap();
    find_beep_starts(&sound, 1_000.0)
}

/// Exports `project` with and without copies, checks that the two files show the same
/// frames and play the same sound, and gives how many frames were copied.
fn copied_frames_of_the_same_export(
    editing: &Editing,
    folder: &Path,
    codec: VideoCodec,
    name: &str,
) -> u64 {
    let backend = test_media_backend();
    let (encoded, copied) = (folder.join("encoded.mp4"), folder.join("copied.mp4"));
    let encoded_report = export(editing.project(), &backend, &encoded, codec, false);
    let copied_report = export(editing.project(), &backend, &copied, codec, true);
    keep_export_for_inspection(&copied, name);
    assert_eq!(encoded_report.copied_frame_count, 0);
    assert_eq!(copied_report.warnings, encoded_report.warnings);
    let frame_count = editing.frame_count();
    assert_eq!(
        numbers_shown_by(&copied, frame_count),
        numbers_shown_by(&encoded, frame_count)
    );
    let duration = editing.project().timeline().duration();
    assert_eq!(
        beeps_heard_in(&copied, duration),
        beeps_heard_in(&encoded, duration)
    );
    let duration_of = |path: &Path| backend.probe(path).unwrap().duration.unwrap().ticks();
    let difference = duration_of(&copied).abs_diff(duration_of(&encoded));
    assert!(difference < TimeSpan::from_milliseconds(1).ticks());
    copied_report.copied_frame_count
}

fn seconds_not_copied(survey: &CopySurvey, reason: NotCopiedReason) -> f64 {
    survey
        .not_copied
        .iter()
        .find(|part| part.reason == reason)
        .map_or(0.0, |part| part.duration.as_seconds())
}

#[test]
fn an_edited_timeline_is_copied_where_nothing_changes_it() {
    let folder = tempfile::tempdir().unwrap();
    let (first, second) = (folder.path().join("a.mp4"), folder.path().join("b.mp4"));
    write_video(&first, SIZE, VideoCodec::H264, 0);
    write_video(&second, SIZE, VideoCodec::H264, 300);
    let mut editing = Editing::on_canvas(SIZE);
    editing.add(&first, 10..110);
    editing.add(&second, 0..240);
    let colored = editing.add(&first, 100..160);
    editing.add(&first, 160..239);
    editing.add_effect(
        colored,
        EffectKind::ColorAdjustment(ColorAdjustment {
            contrast_multiplier: 1.3,
            ..ColorAdjustment::NEUTRAL
        }),
    );
    editing.add_title(200..230);

    let codec = VideoCodec::H264;
    let copied = copied_frames_of_the_same_export(&editing, folder.path(), codec, "copied.mp4");
    // Of 479 frames, 60 have other colours and 30 a title; the rest is copied but around
    // the cuts.
    assert!((230..389).contains(&copied), "{copied}");

    let survey = survey(editing.project(), &test_media_backend(), codec);
    assert_eq!(survey.codec, Some(codec));
    let duration_of = |frames| TimeSpan::from_ticks(frame_time(frames).ticks());
    assert_eq!(survey.copied, duration_of(copied));
    assert!((seconds_not_copied(&survey, NotCopiedReason::Edited) - 3.0).abs() < 1e-6);
    let total: u64 = survey
        .not_copied
        .iter()
        .map(|part| part.duration.ticks())
        .sum::<u64>()
        + duration_of(copied).ticks();
    assert_eq!(total, survey.duration.ticks());
}

#[test]
fn a_video_exported_whole_is_copied_whole() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(SIZE);
    // Cut in two pieces that follow each other: nothing shows the cut.
    editing.add(&video, 0..90);
    editing.add(&video, 90..240);
    let codec = VideoCodec::H264;
    let copied = copied_frames_of_the_same_export(&editing, folder.path(), codec, "whole.mp4");
    assert_eq!(copied, 240);
}

#[test]
fn the_file_takes_the_format_of_the_videos_copied() {
    let backend = test_media_backend();
    let codec = VideoCodec::Hevc;
    let is_unavailable = backend
        .export_capabilities()
        .video_unavailability_reason(codec, VideoEncoderPreference::SoftwareOnly)
        .is_some();
    if is_unavailable {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let (hevc, h264) = (folder.path().join("a.mp4"), folder.path().join("b.mp4"));
    write_video(&hevc, SIZE, codec, 0);
    write_video(&h264, SIZE, VideoCodec::H264, 300);
    let mut editing = Editing::on_canvas(SIZE);
    editing.add(&hevc, 0..200);
    editing.add(&h264, 0..64);
    // H.264 is asked for: what is left to encode is in HEVC, as what is copied.
    let asked = VideoCodec::H264;
    let copied = copied_frames_of_the_same_export(&editing, folder.path(), asked, "hevc.mp4");
    assert!((120..=200).contains(&copied), "{copied}");

    let survey = survey(editing.project(), &backend, asked);
    assert_eq!(survey.codec, Some(codec));
    let other_kind = seconds_not_copied(&survey, NotCopiedReason::OtherKind);
    assert!(other_kind >= 1.0, "{survey:?}");
}

#[test]
fn the_format_asked_for_decides_between_two_that_copy_as_much() {
    let backend = test_media_backend();
    let capabilities = backend.export_capabilities();
    let is_unavailable = capabilities
        .video_unavailability_reason(VideoCodec::Hevc, VideoEncoderPreference::SoftwareOnly)
        .is_some();
    if is_unavailable {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let mut editing = Editing::on_canvas(SIZE);
    for codec in VideoCodec::ALL {
        let video = folder.path().join(format!("{codec:?}.mp4"));
        write_video(&video, SIZE, codec, 0);
        editing.add(&video, 0..240);
    }
    for codec in VideoCodec::ALL {
        let survey = survey(editing.project(), &backend, codec);
        assert_eq!(survey.codec, Some(codec));
        let output = folder.path().join("out.mp4");
        let report = export(editing.project(), &backend, &output, codec, true);
        assert_eq!(report.video_codec, Some(codec));
        assert_eq!(report.copied_frame_count, 240);
    }
}

/// The file made has the settings of the video copied and those of the encoder.
#[test]
fn an_export_that_holds_copies_can_be_copied_again() {
    let backend = test_media_backend();
    let folder = tempfile::tempdir().unwrap();
    for codec in VideoCodec::ALL {
        let capabilities = backend.export_capabilities();
        let encoders = VideoEncoderPreference::SoftwareOnly;
        if capabilities
            .video_unavailability_reason(codec, encoders)
            .is_some()
        {
            continue;
        }
        // Of what Android's own HEVC encoder writes, only the first picture stands alone:
        // nothing can be copied after a cut.
        if cfg!(target_os = "android") && codec == VideoCodec::Hevc {
            continue;
        }
        let video = folder.path().join(format!("{codec:?}.mp4"));
        write_video(&video, SIZE, codec, 0);
        let mut editing = Editing::on_canvas(SIZE);
        editing.add(&video, 10..240);
        let joined = folder.path().join(format!("{codec:?}-joined.mp4"));
        let report = export(editing.project(), &backend, &joined, codec, true);
        assert!(
            (150..230).contains(&report.copied_frame_count),
            "{report:?}"
        );

        let mut editing = Editing::on_canvas(SIZE);
        editing.add(&joined, 0..220);
        let name = format!("{codec:?}-again.mp4");
        let copied = copied_frames_of_the_same_export(&editing, folder.path(), codec, &name);
        assert!(copied >= 180, "{codec:?}: {copied}");
    }
}

/// When picture `number` of [`write_irregular_video`] is shown, in frames: those of the
/// numbers 63, 128 and 159 stay on screen for a second or more, as when a screen filmed
/// does not change. The computer's encoder starts again every 32 pictures, where the
/// number they show changes the most.
fn irregular_frame_of(number: u64) -> u64 {
    let later_from = |first: u64, frames: u64| if number >= first { frames } else { 0 };
    number + later_from(64, 40) + later_from(129, 30) + later_from(160, 45)
}

/// The pictures of a video written by [`write_video`], shown at a pace of their own.
fn write_irregular_video(path: &Path, regular: &Path) {
    let backend = test_media_backend();
    let mut source = backend.open_compressed_video(regular, None).unwrap();
    let sink_settings = ExportSinkSettings {
        output_path: path.to_path_buf(),
        width_in_pixels: SIZE.width_in_pixels,
        height_in_pixels: SIZE.height_in_pixels,
        frame_rate: FRAME_RATE,
        audio_sample_rate_in_hertz: SAMPLE_RATE,
        video_codec: VideoCodec::H264,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
        encoding_speed: EncodingSpeed::Fast,
    };
    let video = JoinedVideo {
        copied_streams: vec![source.stream().clone()],
        copied_bits_per_second: None,
        encodes_pictures: false,
    };
    let mut sink = backend
        .create_joining_export_sink(&sink_settings, &video)
        .unwrap();
    source.jump_to(Timestamp::ZERO).unwrap();
    while let Some(picture) = source.next_picture().unwrap() {
        let number = FRAME_RATE.frame_index_at(picture.start);
        let start = frame_time(irregular_frame_of(number));
        sink.write_copied_picture(0, &picture, start).unwrap();
    }
    let last_frame = irregular_frame_of(u64::from(VIDEO_FRAME_COUNT));
    let duration = TimeSpan::from_ticks(frame_time(last_frame).ticks());
    let beeps = BeepPattern::every_second(1_000.0, 0.5, duration, TimeSpan::from_milliseconds(100));
    sink.write_audio(&beeps.render(SAMPLE_RATE, duration))
        .unwrap();
    sink.finish().unwrap();
}

/// The pictures of a filmed screen, or of a phone in the dark, do not follow each other at
/// an even pace: each is shown when it would be without copies, and the last one stays
/// until the end of the sound.
#[test]
fn an_irregular_video_is_copied_at_its_own_pace() {
    let folder = tempfile::tempdir().unwrap();
    let (regular, irregular) = (folder.path().join("a.mp4"), folder.path().join("b.mp4"));
    write_video(&regular, SIZE, VideoCodec::H264, 0);
    write_irregular_video(&irregular, &regular);
    let mut editing = Editing::on_canvas(SIZE);
    // From the middle of picture 63 on; then from the middle of picture 128, which stands
    // alone, to the middle of picture 159.
    editing.add(&irregular, 80..200);
    editing.add(&irregular, 175..260);
    let codec = VideoCodec::H264;
    let name = "irregular.mp4";
    let copied = copied_frames_of_the_same_export(&editing, folder.path(), codec, name);
    // A phone's keyframes are elsewhere, and less is copied.
    let least = if cfg!(target_os = "android") { 30 } else { 120 };
    assert!((least..180).contains(&copied), "{copied}");
}

/// A blur hides a face: a clip that has one is encoded whole, even where the blur is not.
#[test]
fn a_clip_with_a_blur_is_never_copied() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(SIZE);
    let blurred = editing.add(&video, 0..240);
    let region_samples = (0..30)
        .map(|frame| RegionSample {
            source_time: frame_time(frame),
            region: PixelRegion {
                left_in_pixels: 10.0,
                top_in_pixels: 150.0,
                width_in_pixels: 20.0,
                height_in_pixels: 20.0,
            },
            confidence: TrackingConfidence::Confident,
            origin: RegionSampleOrigin::UserSelection,
        })
        .collect();
    let blur = TrackedBlur {
        region_samples,
        ..TrackedBlur::with_default_style()
    };
    let blur = blur.with_off_stretches_added(&[BlurOffStretch {
        start_source_time: frame_time(30),
        end_source_time: None,
    }]);
    editing.add_effect(blurred, EffectKind::TrackedBlur(blur));
    let backend = test_media_backend();
    let output = folder.path().join("out.mp4");
    let report = export(editing.project(), &backend, &output, VideoCodec::H264, true);
    assert_eq!(report.copied_frame_count, 0);
}

#[test]
fn a_video_of_another_size_is_encoded() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(PictureSize {
        width_in_pixels: 640,
        height_in_pixels: 384,
    });
    editing.add(&video, 0..240);
    let backend = test_media_backend();
    let survey = survey(editing.project(), &backend, VideoCodec::H264);
    assert_eq!(survey.codec, None);
    assert_eq!(survey.copied, TimeSpan::ZERO);
    let resized = seconds_not_copied(&survey, NotCopiedReason::PictureSize);
    assert!((resized - 8.0).abs() < 1e-6, "{survey:?}");
}

/// Writes "turn a quarter turn clockwise" in the video track's header.
fn write_phone_rotation(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let one = 1_i32 << 16;
    let matrix: Vec<u8> = [0, one, 0, -one, 0, 0, 0, 0, 1 << 30]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let headers: Vec<usize> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, name)| *name == b"tkhd")
        .map(|(position, _)| position + 4)
        .collect();
    for header in headers {
        // The matrix of a version 0 header, then the width (0 for sound).
        let (start, end) = (header + 40, header + 76);
        assert_eq!(bytes[header], 0, "a version 0 header");
        if bytes[end..end + 4] != [0; 4] {
            bytes[start..end].copy_from_slice(&matrix);
        }
    }
    fs::write(path, bytes).unwrap();
}

/// The brightness of a grid of points of a picture.
fn brightness_grid(picture: &VideoFrame) -> Vec<u8> {
    let VideoFrame::Yuv420(picture) = picture else {
        panic!("a video gives YUV pictures");
    };
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    (0..8)
        .flat_map(|row| (0..8).map(move |column| (row, column)))
        .map(|(row, column)| {
            let (x, y) = ((2 * column + 1) * width / 16, (2 * row + 1) * height / 16);
            picture.y_plane()[y * width + x]
        })
        .collect()
}

/// A phone held upright stores its pictures lying: the encoded ones lie beside them, and
/// all are shown upright.
#[test]
fn a_phone_video_is_copied_with_its_rotation() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("phone.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    write_phone_rotation(&video);
    let upright = PictureSize {
        width_in_pixels: SIZE.height_in_pixels,
        height_in_pixels: SIZE.width_in_pixels,
    };
    let mut editing = Editing::on_canvas(upright);
    editing.add(&video, 20..200);
    let backend = test_media_backend();
    let (encoded, copied) = (
        folder.path().join("encoded.mp4"),
        folder.path().join("copied.mp4"),
    );
    export(
        editing.project(),
        &backend,
        &encoded,
        VideoCodec::H264,
        false,
    );
    let report = export(editing.project(), &backend, &copied, VideoCodec::H264, true);
    keep_export_for_inspection(&copied, "phone-copied.mp4");
    assert!(report.copied_frame_count >= 120, "{report:?}");
    assert_eq!(report.warnings, Vec::<String>::new());
    assert_eq!(backend.probe(&copied).unwrap().picture_size, Some(upright));
    let (mut encoded, mut copied) = (
        backend.open_video_source(&encoded).unwrap(),
        backend.open_video_source(&copied).unwrap(),
    );
    for frame in 0..180 {
        let encoded = brightness_grid(&encoded.frame_at(frame_time(frame)).unwrap());
        let copied = brightness_grid(&copied.frame_at(frame_time(frame)).unwrap());
        let is_alike = encoded
            .iter()
            .zip(&copied)
            .all(|(encoded, copied)| encoded.abs_diff(*copied) <= 24);
        assert!(is_alike, "frame {frame}: {encoded:?} {copied:?}");
    }
}

/// What goes wrong with the videos of [`FaultyVideos`].
#[derive(Clone, PartialEq)]
enum Fault {
    /// They break off while they are copied.
    CopiesFail,
    /// Their pictures cannot be decoded: only those of this file.
    CannotBeDecoded(PathBuf),
    /// Only their first picture stands alone, whatever the later keyframes say.
    NoPlaceToStart,
}

/// The test's backend, with a fault.
struct FaultyVideos {
    videos: TestMediaBackend,
    fault: Fault,
    /// How many files were started where everything is encoded.
    encoded_file_count: AtomicUsize,
    /// How many compressed pictures were read.
    read_picture_count: Arc<AtomicUsize>,
}

impl FaultyVideos {
    fn new(fault: Fault) -> Self {
        Self {
            videos: test_media_backend(),
            fault,
            encoded_file_count: AtomicUsize::new(0),
            read_picture_count: Arc::default(),
        }
    }
}

struct FaultySource {
    source: Box<dyn CompressedVideoSource>,
    fault: Fault,
    read_picture_count: Arc<AtomicUsize>,
    pictures_since_jump: usize,
}

/// How many pictures are read before a copy fails: enough to choose what is copied.
const PICTURES_BEFORE_FAILING: usize = 100;

/// Makes a picture of H.264 that stands alone one that does not, for whoever looks at the
/// kind of its slices.
fn without_standing_alone(picture: &mut CompressedPicture) {
    let mut position = 0;
    while let Some(length) = picture.data.get(position..position + 4) {
        let length = u32::from_be_bytes(length.try_into().unwrap()) as usize;
        let header = &mut picture.data[position + 4];
        if *header & 0x1f == 5 {
            *header = (*header & 0xe0) | 1;
        }
        position += 4 + length;
    }
}

impl CompressedVideoSource for FaultySource {
    fn stream(&self) -> &CompressedVideoStream {
        self.source.stream()
    }

    fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        self.pictures_since_jump = 0;
        self.source.jump_to(source_time)
    }

    fn next_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError> {
        self.read_picture_count.fetch_add(1, Ordering::Relaxed);
        self.pictures_since_jump += 1;
        if self.fault == Fault::CopiesFail && self.pictures_since_jump == PICTURES_BEFORE_FAILING {
            return Err(MediaError::DecodingFailed {
                file_path: PathBuf::from("a.mp4"),
                reason: "the disk was pulled out".to_string(),
            });
        }
        let mut picture = self.source.next_picture()?;
        if self.fault == Fault::NoPlaceToStart
            && let Some(picture) = &mut picture
            && picture.start > Timestamp::ZERO
        {
            without_standing_alone(picture);
        }
        Ok(picture)
    }
}

impl MediaBackend for FaultyVideos {
    fn probe(
        &self,
        file_path: &Path,
    ) -> Result<kadr_core::media_asset::MediaAssetDescription, MediaError> {
        self.videos.probe(file_path)
    }

    fn open_video_source(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        if self.fault == Fault::CannotBeDecoded(file_path.to_path_buf()) {
            return Err(MediaError::CannotOpenFile {
                file_path: file_path.to_path_buf(),
                reason: "it cannot be decoded".to_string(),
            });
        }
        self.videos.open_video_source(file_path)
    }

    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError> {
        self.videos.decode_audio_segment(request)
    }

    fn create_export_sink(
        &self,
        settings: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError> {
        self.encoded_file_count.fetch_add(1, Ordering::Relaxed);
        self.videos.create_export_sink(settings)
    }

    fn open_compressed_video(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Box<dyn CompressedVideoSource>, CopyObstacle> {
        Ok(Box::new(FaultySource {
            source: self
                .videos
                .open_compressed_video(file_path, described_size)?,
            fault: self.fault.clone(),
            read_picture_count: Arc::clone(&self.read_picture_count),
            pictures_since_jump: 0,
        }))
    }

    fn create_joining_export_sink(
        &self,
        settings: &ExportSinkSettings,
        video: &JoinedVideo,
    ) -> Result<Box<dyn JoiningExportSink>, MediaError> {
        self.videos.create_joining_export_sink(settings, video)
    }

    fn export_capabilities(&self) -> ExportCapabilities {
        self.videos.export_capabilities()
    }
}

#[test]
fn an_export_whose_copies_fail_is_made_again_without_them() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(SIZE);
    editing.add(&video, 0..240);
    let backend = FaultyVideos::new(Fault::CopiesFail);
    let output = folder.path().join("out.mp4");
    let report = export(editing.project(), &backend, &output, VideoCodec::H264, true);
    assert_eq!(report.copied_frame_count, 0);
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("the disk was pulled out"));
    let expected: Vec<u32> = (0..VIDEO_FRAME_COUNT).collect();
    assert_eq!(numbers_shown_by(&output, 240), expected);
}

/// What stops the frames that are drawn would stop them again: the export says so at once,
/// and does not encode everything to come to the same end.
#[test]
fn an_export_whose_drawing_fails_is_not_made_again() {
    let folder = tempfile::tempdir().unwrap();
    let (copied, edited) = (folder.path().join("a.mp4"), folder.path().join("b.mp4"));
    write_video(&copied, SIZE, VideoCodec::H264, 0);
    write_video(&edited, SIZE, VideoCodec::H264, 300);
    let mut editing = Editing::on_canvas(SIZE);
    editing.add(&copied, 0..240);
    let colored = editing.add(&edited, 0..240);
    editing.add_effect(
        colored,
        EffectKind::ColorAdjustment(ColorAdjustment {
            contrast_multiplier: 1.3,
            ..ColorAdjustment::NEUTRAL
        }),
    );
    let backend = FaultyVideos::new(Fault::CannotBeDecoded(edited.clone()));
    let output = folder.path().join("out.mp4");
    let result = export_project(
        editing.project(),
        &backend,
        &request(&output, VideoCodec::H264, true),
        &mut |_| {},
        &ExportCancellation::new(),
    );
    match result {
        Err(ExportError::Media(MediaError::CannotOpenFile { file_path, .. })) => {
            assert_eq!(file_path, edited);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(backend.encoded_file_count.load(Ordering::Relaxed), 0);
    assert!(!output.exists());
}

/// Only the beginning of such a video can be copied, and the person is told that the video
/// is why. Its other clips do not make Kadr read it again and again.
#[test]
fn a_video_with_no_place_to_start_a_copy_is_said_to_have_none() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let backend = FaultyVideos::new(Fault::NoPlaceToStart);
    let read_for = |clips: &[Range<u64>]| {
        let mut editing = Editing::on_canvas(SIZE);
        for frames in clips {
            editing.add(&video, frames.clone());
        }
        backend.read_picture_count.store(0, Ordering::Relaxed);
        let survey = survey(editing.project(), &backend, VideoCodec::H264);
        (survey, backend.read_picture_count.load(Ordering::Relaxed))
    };

    let one_clip: Range<u64> = 30..240;
    let (one_clip, read_for_one) = read_for(std::slice::from_ref(&one_clip));
    assert_eq!(one_clip.copied, TimeSpan::ZERO);
    let without_start = seconds_not_copied(&one_clip, NotCopiedReason::NoPlaceToStart);
    assert!((without_start - 7.0).abs() < 1e-6, "{one_clip:?}");

    let clips: Vec<Range<u64>> = (0..10).map(|clip| 30 + clip..240 - clip).collect();
    let (_, read_for_ten) = read_for(&clips);
    assert!(
        read_for_ten < 3 * read_for_one,
        "{read_for_ten} {read_for_one}"
    );

    let (from_the_beginning, _) = read_for(&[30..240, 0..240]);
    let copied = from_the_beginning.copied.as_seconds();
    assert!((copied - 8.0).abs() < 1e-6, "{from_the_beginning:?}");
}

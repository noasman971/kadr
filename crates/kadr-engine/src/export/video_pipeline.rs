//! Writing a video with several threads (decision record 0075).
//!
//! ```text
//! preparing thread       calling thread          encoding thread
//! decode, letters ─────► draw each frame    ──►  compress, with the sound
//!    │              ▲    report the progress ◄── frames written     ▲
//!    └► blur threads┘                            sound threads ─────┘
//! ```
//!
//! Each step used to wait for the one before it: a frame took the sum of the
//! three, it now takes the longest. The sound, which used to be mixed before the
//! first frame, is mixed while they are written (`audio_mixer.rs`). The frames
//! go from one thread to the next in order, and the encoder receives exactly the
//! calls it received from one thread: the file is the same.
//!
//! The regions of a frame that are blurred take longer than all the rest: the
//! frames that have some go through a few more threads, each hiding those of one
//! frame. They are still drawn in order: the drawing thread takes from the
//! channel, in order, not the frames but where each one will come from.
//!
//! The channels between them hold a few frames at most (a 4K frame takes
//! 12 MB). When a thread fails, its ends of the channels close, which stops the
//! others at their next frame; every thread checks the cancellation before each
//! frame. All of them have ended when [`write_video`] returns: the
//! unfinished file can then be deleted.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, ScopedJoinHandle};

use kadr_core::project::Project;
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::{ExportSink, ExportSinkSettings, MediaBackend, VideoFrame};
use kadr_render::{FrameRenderer, RenderError, RendererPreference, create_renderer};

use super::audio_mixer::{TimelineSound, with_timeline_sound};
use super::frame_composer::{FrameBeingDrawn, FramePreparer, PreparedFrame};
use super::{ExportCancellation, ExportError, ExportProgress, describe_unrendered_parts};

/// How many prepared frames may wait to be drawn, and how many drawn ones to
/// be compressed; as many have their regions hidden at once. More would not go
/// faster: they only smooth out the frames that take longer than the others
/// (the first of a clip, a keyframe).
const FRAMES_WAITING: usize = if cfg!(target_os = "android") { 2 } else { 4 };

/// How many frames the renderer has started and not finished: while the GPU draws
/// one, the pictures of the next one are loaded.
const FRAMES_DRAWN_AT_ONCE: usize = 2;

/// What an export writes, and with what.
#[derive(Clone, Copy)]
pub(super) struct VideoToWrite<'export> {
    pub(super) project: &'export Project,
    pub(super) backend: &'export dyn MediaBackend,
    pub(super) sink_settings: &'export ExportSinkSettings,
    pub(super) renderer_preference: RendererPreference,
    pub(super) total_frame_count: u64,
    pub(super) cancellation: &'export ExportCancellation,
}

/// What was used to write a video, and what it leaves out.
pub(super) struct WrittenVideo {
    pub(super) encoder_name: String,
    pub(super) renderer_description: String,
    /// See [`super::ExportReport::warnings`].
    pub(super) warnings: Vec<String>,
}

/// What a thread did: its result once every frame has gone through it, `None`
/// if it stopped before because another thread did.
type ThreadOutcome<Finished> = Result<Option<Finished>, ExportError>;

/// Where a prepared frame will come from, once its regions are hidden.
type FrameToCome = Receiver<PreparedFrame>;

/// A frame with regions to hide, and where it is waited for.
type FrameToHide = (PreparedFrame, SyncSender<PreparedFrame>);

/// Where the preparing thread hands its frames over.
struct PreparedFrames {
    /// One for each frame, in the order they are drawn.
    in_order: SyncSender<FrameToCome>,
    /// Never holds more frames than `in_order` does.
    to_hide: Sender<FrameToHide>,
}

impl PreparedFrames {
    /// Hands the next frame over, by way of the threads that hide regions if it
    /// has some. `false` if nobody draws the frames any more.
    fn send(&self, frame: PreparedFrame) -> bool {
        let (sender, frame_to_come) = mpsc::sync_channel(1);
        if self.in_order.send(frame_to_come).is_err() {
            return false;
        }
        if frame.has_regions_to_hide() {
            self.to_hide.send((frame, sender)).is_ok()
        } else {
            sender.send(frame).is_ok()
        }
    }
}

/// Writes every frame of the timeline and its sound. `on_progress` is called
/// on the calling thread, once for each frame written.
pub(super) fn write_video(
    video: VideoToWrite<'_>,
    on_progress: &mut dyn FnMut(ExportProgress),
) -> Result<WrittenVideo, ExportError> {
    let (to_hide, frames_to_hide) = mpsc::channel();
    let frames_to_hide = Mutex::new(frames_to_hide);
    let hiding_thread_count = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(FRAMES_WAITING);
    thread::scope(|scope| {
        let (in_order, prepared_frames) = mpsc::sync_channel(FRAMES_WAITING);
        let (drawn_sender, drawn_frames) = mpsc::sync_channel(FRAMES_WAITING);
        let (written_sender, frames_written) = mpsc::channel();
        let prepared_sender = PreparedFrames { in_order, to_hide };
        let preparing = scope.spawn(move || prepare_frames(video, &prepared_sender));
        for _ in 0..hiding_thread_count {
            // They end with the preparing thread, which hands them their frames.
            scope.spawn(|| hide_regions_of_frames(&frames_to_hide));
        }
        let encoding = scope.spawn(move || encode_frames(video, &drawn_frames, &written_sender));
        // Takes the ends of the channels: once it returns, whatever the reason,
        // no thread waits for another.
        let drawn = draw_frames(
            video,
            prepared_frames,
            drawn_sender,
            &frames_written,
            on_progress,
        );
        let (prepared, encoded) = (outcome_of(preparing), outcome_of(encoding));
        finished_or_first_failure(prepared, drawn, encoded)
    })
}

/// Waits for a thread's outcome; its panic, if any, goes on in this one.
fn outcome_of<Finished>(
    thread: ScopedJoinHandle<'_, ThreadOutcome<Finished>>,
) -> ThreadOutcome<Finished> {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// The report's parts, or why the export stopped: what failed, rather than a
/// cancellation asked for meanwhile.
fn finished_or_first_failure(
    prepared: ThreadOutcome<Vec<String>>,
    drawn: ThreadOutcome<String>,
    encoded: ThreadOutcome<String>,
) -> Result<WrittenVideo, ExportError> {
    match (prepared, drawn, encoded) {
        (Ok(Some(warnings)), Ok(Some(renderer_description)), Ok(Some(encoder_name))) => {
            Ok(WrittenVideo {
                encoder_name,
                renderer_description,
                warnings,
            })
        }
        (prepared, drawn, encoded) => {
            let errors = [prepared.err(), drawn.err(), encoded.err()];
            Err(errors
                .into_iter()
                .flatten()
                .find(|error| !matches!(error, ExportError::Cancelled))
                .unwrap_or(ExportError::Cancelled))
        }
    }
}

/// Decodes and prepares every frame, then lists what the project asks for and
/// the frames do not show.
fn prepare_frames(
    video: VideoToWrite<'_>,
    prepared_frames: &PreparedFrames,
) -> ThreadOutcome<Vec<String>> {
    let frame_rate = video.project.settings().frame_rate;
    let mut preparer = FramePreparer::new();
    for frame_index in 0..video.total_frame_count {
        if video.cancellation.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let frame_start = frame_rate.timestamp_of_frame(frame_index);
        let frame = preparer.prepare_frame_at(video.project, video.backend, frame_start)?;
        if !prepared_frames.send(frame) {
            return Ok(None);
        }
    }
    Ok(Some(describe_unrendered_parts(
        video.project,
        preparer.color_tables(),
    )))
}

/// Hides the regions of the frames that have some, one after the other, until
/// no frame is left to prepare: the work of one of several threads.
fn hide_regions_of_frames(frames_to_hide: &Mutex<Receiver<FrameToHide>>) {
    loop {
        // The lock goes back at once: the others wait for a frame, not for the
        // regions of this one.
        let next_frame = frames_to_hide
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv();
        let Ok((mut frame, waited_for)) = next_frame else {
            return;
        };
        frame.hide_regions();
        // Nobody waits any more once the drawing failed; that is fine.
        let _ = waited_for.send(frame);
    }
}

/// Draws the prepared frames for the encoder and reports the ones written,
/// until all of them are. Gives what drew them.
fn draw_frames(
    video: VideoToWrite<'_>,
    prepared_frames: Receiver<FrameToCome>,
    drawn_frames: SyncSender<Arc<VideoFrame>>,
    frames_written: &Receiver<u64>,
    on_progress: &mut dyn FnMut(ExportProgress),
) -> ThreadOutcome<String> {
    // Opening the GPU cannot be interrupted, nor opening the encoder below.
    if video.cancellation.is_cancelled() {
        return Err(ExportError::Cancelled);
    }
    let mut renderer: Box<dyn FrameRenderer> = create_renderer(video.renderer_preference)?;
    let mut report = |encoded_frame_count| {
        on_progress(ExportProgress {
            encoded_frame_count,
            total_frame_count: video.total_frame_count,
        });
    };
    let drawn_frame_count = draw_in_order(prepared_frames, renderer.as_mut(), |picture| {
        let is_taken = drawn_frames.send(picture).is_ok();
        frames_written.try_iter().for_each(&mut report);
        is_taken
    })?;
    // The encoder knows that no frame is left; it gives this up when it is done.
    drop(drawn_frames);
    frames_written.iter().for_each(&mut report);
    Ok((drawn_frame_count == video.total_frame_count).then(|| renderer.description()))
}

/// Draws the prepared frames with `renderer`, a few at once, and hands them to
/// `take` in their order, until it refuses one or a frame never comes. Gives how
/// many were taken.
fn draw_in_order(
    prepared_frames: Receiver<FrameToCome>,
    renderer: &mut dyn FrameRenderer,
    mut take: impl FnMut(Arc<VideoFrame>) -> bool,
) -> Result<u64, RenderError> {
    let mut prepared_frames = prepared_frames.into_iter();
    let mut being_drawn = VecDeque::new();
    let mut taken_frame_count = 0;
    loop {
        while being_drawn.len() < FRAMES_DRAWN_AT_ONCE
            && let Some(frame_to_come) = prepared_frames.next()
        {
            // Never comes if the thread hiding its regions panicked.
            let Ok(mut frame) = frame_to_come.recv() else {
                return Ok(taken_frame_count);
            };
            let drawing = frame.start_drawing(renderer);
            being_drawn.push_back((frame, drawing));
        }
        let Some((mut frame, drawing)) = being_drawn.pop_front() else {
            return Ok(taken_frame_count);
        };
        // Drawn again if that failed: the system may have taken the GPU away
        // from this frame and the next one, and given it back.
        let picture = drawing
            .and_then(FrameBeingDrawn::finish)
            .or_else(|_| frame.draw(renderer))?;
        if !take(picture) {
            return Ok(taken_frame_count);
        }
        taken_frame_count += 1;
    }
}

/// Compresses the drawn frames into the file, the sound advancing with them,
/// and finishes it. Gives the name of the encoder.
fn encode_frames(
    video: VideoToWrite<'_>,
    drawn_frames: &Receiver<Arc<VideoFrame>>,
    frames_written: &Sender<u64>,
) -> ThreadOutcome<String> {
    let VideoToWrite {
        project,
        backend,
        cancellation,
        ..
    } = video;
    with_timeline_sound(project, backend, cancellation, |sound| {
        let settings = project.settings();
        if cancellation.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let mut sink = backend.create_export_sink(video.sink_settings)?;
        let encoder_name = sink.video_encoder_name().to_string();
        for frame_index in 0..video.total_frame_count {
            // Closed before the last frame: the other threads stopped.
            let Ok(picture) = drawn_frames.recv() else {
                return Ok(None);
            };
            if cancellation.is_cancelled() {
                return Err(ExportError::Cancelled);
            }
            sink.write_video_frame(&picture)?;

            // Keep sound and pictures advancing together in the file.
            let next_frame_start = settings.frame_rate.timestamp_of_frame(frame_index + 1);
            write_sound_until(
                sink.as_mut(),
                sound,
                sample_index_at(next_frame_start, settings.audio_sample_rate_in_hertz),
            )?;
            // Nobody listens any more once the drawing failed; that is fine.
            let _ = frames_written.send(frame_index + 1);
        }
        write_sound_until(sink.as_mut(), sound, usize::MAX)?;
        sink.finish()?;
        Ok(Some(encoder_name))
    })
}

/// Writes the sound from where it was left to `end_sample`.
fn write_sound_until(
    sink: &mut dyn ExportSink,
    sound: &mut TimelineSound<'_, '_>,
    end_sample: usize,
) -> Result<(), ExportError> {
    let piece = sound.take_until(end_sample)?;
    if piece.samples_per_channel() > 0 {
        sink.write_audio(&piece)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use kadr_core::color::Color;
    use kadr_core::commands::{
        AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
    };
    use kadr_core::effect::{
        BlurStyle, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
        TrackingConfidence,
    };
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::MediaAssetDescription;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, Timestamp};
    use kadr_core::timeline::TrackKind;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, EncodingSpeed, MediaError, VideoCodec,
        VideoEncoderPreference, VideoFrameSource, VideoQuality,
    };

    use kadr_render::{CanvasDescription, LayerTransition, StartedFrame, VisualLayer};

    use super::*;
    use crate::export::frame_composer::FrameComposer;
    use crate::test_media::UnreliableVideos;

    /// What the encoder was asked to do.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum SinkCall {
        Frame,
        /// So many samples per channel.
        Sound(usize),
        Finish,
    }

    /// The videos of [`UnreliableVideos`], exported to a file that only notes
    /// what it is asked.
    #[derive(Default)]
    struct NotedExport {
        videos: UnreliableVideos,
        calls: Arc<Mutex<Vec<SinkCall>>>,
        /// The frames written, when the test looks at them.
        pictures: Option<Arc<Mutex<Vec<VideoFrame>>>>,
        refuses_to_start: bool,
        /// How many frames are written before one fails.
        failing_frame: Option<usize>,
    }

    impl NotedExport {
        fn calls(&self) -> Vec<SinkCall> {
            assert_eq!(
                Arc::strong_count(&self.calls),
                1,
                "no thread still holds the encoder"
            );
            self.calls.lock().unwrap().clone()
        }

        fn written_frame_count(&self) -> usize {
            self.calls()
                .iter()
                .filter(|call| **call == SinkCall::Frame)
                .count()
        }
    }

    struct NotingSink {
        calls: Arc<Mutex<Vec<SinkCall>>>,
        pictures: Option<Arc<Mutex<Vec<VideoFrame>>>>,
        failing_frame: Option<usize>,
        written_frame_count: usize,
    }

    impl NotingSink {
        fn note(&self, call: SinkCall) {
            self.calls.lock().unwrap().push(call);
        }
    }

    impl ExportSink for NotingSink {
        fn video_encoder_name(&self) -> &str {
            "notes"
        }

        fn write_video_frame(&mut self, picture: &VideoFrame) -> Result<(), MediaError> {
            if self.failing_frame == Some(self.written_frame_count) {
                return Err(encoding_failure("the disk is full"));
            }
            self.written_frame_count += 1;
            if let Some(pictures) = &self.pictures {
                pictures.lock().unwrap().push(picture.clone());
            }
            self.note(SinkCall::Frame);
            Ok(())
        }

        fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
            self.note(SinkCall::Sound(audio.samples_per_channel()));
            Ok(())
        }

        fn finish(self: Box<Self>) -> Result<(), MediaError> {
            self.note(SinkCall::Finish);
            Ok(())
        }
    }

    fn encoding_failure(reason: &str) -> MediaError {
        MediaError::EncodingFailed {
            file_path: PathBuf::from("export.mp4"),
            reason: reason.to_string(),
        }
    }

    impl MediaBackend for NotedExport {
        fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
            self.videos.probe(file_path)
        }

        fn open_video_source(
            &self,
            file_path: &Path,
        ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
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
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            if self.refuses_to_start {
                return Err(encoding_failure("no encoder"));
            }
            Ok(Box::new(NotingSink {
                calls: Arc::clone(&self.calls),
                pictures: self.pictures.clone(),
                failing_frame: self.failing_frame,
                written_frame_count: 0,
            }))
        }
    }

    /// The files played end to end, a second (30 frames) each.
    fn project_showing(files: &[&str]) -> Project {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        for (second, file) in (0..).zip(files) {
            let description = UnreliableVideos::description_of(Path::new(file));
            let media_id = session
                .execute(ImportMedia::new(description))
                .unwrap()
                .first_media_asset_id()
                .unwrap();
            session
                .execute(AddClip::media(
                    track_id,
                    media_id,
                    Timestamp::ZERO,
                    Timestamp::from_whole_seconds(1),
                    Timestamp::from_whole_seconds(second),
                ))
                .unwrap();
        }
        session.into_project()
    }

    /// Writes `project` and gives the counts reported, with the result.
    /// `on_frame` is told each of them.
    fn write(
        project: &Project,
        backend: &NotedExport,
        cancellation: &ExportCancellation,
        mut on_frame: impl FnMut(u64),
    ) -> (Result<WrittenVideo, ExportError>, Vec<u64>) {
        let frame_rate = project.settings().frame_rate;
        let duration = project.timeline().duration();
        let mut counts = Vec::new();
        let result = write_video(
            VideoToWrite {
                project,
                backend,
                sink_settings: &ExportSinkSettings {
                    output_path: PathBuf::from("export.mp4"),
                    width_in_pixels: 1920,
                    height_in_pixels: 1080,
                    frame_rate,
                    audio_sample_rate_in_hertz: 48_000,
                    video_codec: VideoCodec::H264,
                    video_quality: VideoQuality::default(),
                    video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
                    encoding_speed: EncodingSpeed::Fast,
                },
                renderer_preference: RendererPreference::CpuOnly,
                total_frame_count: frame_rate.frame_count_covering(duration),
                cancellation,
            },
            &mut |progress| {
                assert_eq!(
                    progress.total_frame_count,
                    30 * duration.ticks() / kadr_core::time::TICKS_PER_SECOND
                );
                counts.push(progress.encoded_frame_count);
                on_frame(progress.encoded_frame_count);
            },
        );
        (result, counts)
    }

    #[test]
    fn the_encoder_gets_each_frame_followed_by_its_sound() {
        let backend = NotedExport::default();
        let project = project_showing(&["a.mp4"]);
        let (result, counts) = write(&project, &backend, &ExportCancellation::new(), |_| {});
        let written = result.unwrap();
        assert_eq!(written.encoder_name, "notes");
        assert_eq!(written.renderer_description, "CPU");
        assert_eq!(
            counts,
            (1..=30).collect::<Vec<u64>>(),
            "every frame, in order"
        );
        let mut expected = [SinkCall::Frame, SinkCall::Sound(1_600)].repeat(30);
        expected.push(SinkCall::Finish);
        assert_eq!(backend.calls(), expected);
    }

    /// Blurs that take more or less long from one frame to the next, on a region
    /// that moves: each frame is unlike the others.
    #[test]
    fn frames_with_regions_to_hide_keep_their_order() {
        let mut session = EditSession::new(project_showing(&["a.mp4", "b.mp4"])).unwrap();
        let first_clip_id = session.project().timeline().clip_ids()[0];
        let region_samples = (0..30)
            .map(|frame| RegionSample {
                source_time: FrameRate::FPS_30.timestamp_of_frame(frame),
                region: PixelRegion {
                    left_in_pixels: 1.0 + (frame % 10) as f32,
                    top_in_pixels: (frame / 10) as f32,
                    width_in_pixels: 1.0 + (frame * 7 % 5) as f32,
                    height_in_pixels: 1.0 + (frame * 5 % 4) as f32,
                },
                confidence: TrackingConfidence::Confident,
                origin: RegionSampleOrigin::UserSelection,
            })
            .collect();
        session
            .execute(AddEffect::new(
                first_clip_id,
                EffectKind::TrackedBlur(TrackedBlur {
                    region_samples,
                    style: BlurStyle::SolidFill {
                        color: Color::from_rgb(10, 200, 30),
                    },
                    ..TrackedBlur::with_default_style()
                }),
            ))
            .unwrap();
        let project = session.into_project();
        let pictures = Arc::default();
        let backend = NotedExport {
            pictures: Some(Arc::clone(&pictures)),
            ..NotedExport::default()
        };
        let (result, _) = write(&project, &backend, &ExportCancellation::new(), |_| {});
        result.unwrap();

        let mut composer =
            FrameComposer::new(create_renderer(RendererPreference::CpuOnly).unwrap());
        let pictures = pictures.lock().unwrap();
        assert_eq!(pictures.len(), 60);
        for (frame_index, picture) in (0..).zip(pictures.iter()) {
            let expected = composer
                .compose_frame_at::<ExportError>(
                    &project,
                    &backend.videos,
                    FrameRate::FPS_30.timestamp_of_frame(frame_index),
                )
                .unwrap();
            assert!(*picture == *expected, "frame {frame_index}");
            if (1..30).contains(&frame_index) {
                assert!(*picture != pictures[frame_index as usize - 1]);
            }
        }
    }

    /// Draws on the CPU, except that one frame in three cannot be started and
    /// another one cannot be finished, as when the system takes the GPU away.
    struct UnreliableRenderer {
        cpu: Box<dyn FrameRenderer>,
        started_frame_count: usize,
        always_fails: bool,
    }

    impl UnreliableRenderer {
        fn new() -> Self {
            Self {
                cpu: create_renderer(RendererPreference::CpuOnly).unwrap(),
                started_frame_count: 0,
                always_fails: false,
            }
        }
    }

    fn gpu_taken_away() -> RenderError {
        RenderError::GpuFailure {
            reason: "taken away".to_string(),
        }
    }

    impl FrameRenderer for UnreliableRenderer {
        fn description(&self) -> String {
            self.cpu.description()
        }

        fn render_frame_with_transitions(
            &mut self,
            canvas: &CanvasDescription,
            layers: &[VisualLayer<'_>],
            transitions: &[LayerTransition],
        ) -> Result<VideoFrame, RenderError> {
            if self.always_fails {
                return Err(gpu_taken_away());
            }
            self.cpu
                .render_frame_with_transitions(canvas, layers, transitions)
        }

        fn start_frame(
            &mut self,
            canvas: &CanvasDescription,
            layers: &[VisualLayer<'_>],
            transitions: &[LayerTransition],
        ) -> Result<StartedFrame, RenderError> {
            self.started_frame_count += 1;
            match self.started_frame_count % 3 {
                0 => Err(gpu_taken_away()),
                1 => Ok(StartedFrame::finished_by(|| Err(gpu_taken_away()))),
                _ => {
                    let frame = self.render_frame_with_transitions(canvas, layers, transitions)?;
                    Ok(StartedFrame::finished_by(|| Ok(frame)))
                }
            }
        }
    }

    /// The first `frame_count` frames of `project`, ready to be drawn.
    fn prepared_frames(
        project: &Project,
        backend: &UnreliableVideos,
        frame_count: u64,
    ) -> Receiver<FrameToCome> {
        let (in_order, prepared_frames) = mpsc::sync_channel(frame_count as usize);
        let (to_hide, _) = mpsc::channel();
        let sender = PreparedFrames { in_order, to_hide };
        let mut preparer = FramePreparer::new();
        for frame_index in 0..frame_count {
            let time = FrameRate::FPS_30.timestamp_of_frame(frame_index);
            let frame = preparer.prepare_frame_at(project, backend, time).unwrap();
            assert!(sender.send(frame));
        }
        prepared_frames
    }

    #[test]
    fn a_frame_the_gpu_dropped_is_drawn_again_in_its_place() {
        let project = project_showing(&["a.mp4", "b.mp4"]);
        let backend = UnreliableVideos::default();
        let mut pictures = Vec::new();
        let mut renderer = UnreliableRenderer::new();
        let taken = draw_in_order(
            prepared_frames(&project, &backend, 12),
            &mut renderer,
            |picture| {
                pictures.push(picture);
                true
            },
        );
        assert_eq!(taken.unwrap(), 12);
        let mut composer = FrameComposer::new(renderer.cpu);
        for (frame_index, picture) in (0..).zip(&pictures) {
            let time = FrameRate::FPS_30.timestamp_of_frame(frame_index);
            let expected = composer
                .compose_frame_at::<ExportError>(&project, &backend, time)
                .unwrap();
            assert!(*picture == expected, "frame {frame_index}");
        }

        // A renderer that never works again is reported.
        let mut renderer = UnreliableRenderer {
            always_fails: true,
            ..UnreliableRenderer::new()
        };
        let frames = prepared_frames(&project, &backend, 4);
        let failure = draw_in_order(frames, &mut renderer, |_| panic!("nothing was drawn"));
        assert!(matches!(failure, Err(RenderError::GpuFailure { .. })));
    }

    #[test]
    fn what_fails_in_any_thread_stops_the_others_and_is_reported() {
        let project = project_showing(&["a.mp4", "b.mp4"]);
        let unreadable = NotedExport {
            videos: UnreliableVideos::with_unreadable(Path::new("b.mp4")),
            ..NotedExport::default()
        };
        let without_encoder = NotedExport {
            refuses_to_start: true,
            ..NotedExport::default()
        };
        let full_disk = NotedExport {
            failing_frame: Some(10),
            ..NotedExport::default()
        };
        for (backend, reason, most_frames) in [
            (unreadable, "the decoder was taken back", 30),
            (without_encoder, "no encoder", 0),
            (full_disk, "the disk is full", 10),
        ] {
            let (result, _) = write(&project, &backend, &ExportCancellation::new(), |_| {});
            let error = result.err().unwrap().to_string();
            assert!(error.contains(reason), "{error} instead of {reason}");
            assert!(backend.written_frame_count() <= most_frames, "{reason}");
            assert!(!backend.calls().contains(&SinkCall::Finish), "{reason}");
        }
    }

    #[test]
    fn a_cancellation_stops_every_thread_at_its_next_frame() {
        let project = project_showing(&["a.mp4"; 4]);
        let backend = NotedExport::default();
        let cancellation = ExportCancellation::new();
        let (result, _) = write(&project, &backend, &cancellation, |encoded_frame_count| {
            if encoded_frame_count == 10 {
                cancellation.cancel();
            }
        });
        assert!(matches!(result, Err(ExportError::Cancelled)));
        assert!(!backend.calls().contains(&SinkCall::Finish));
        // The frames already drawn when the tenth was reported, and the one
        // being compressed.
        assert!(backend.written_frame_count() <= 10 + FRAMES_WAITING + 2);
    }

    #[test]
    fn an_export_cancelled_before_it_starts_opens_no_encoder() {
        let backend = NotedExport {
            // Would be what the export fails with, had it asked for an encoder.
            refuses_to_start: true,
            ..NotedExport::default()
        };
        let cancellation = ExportCancellation::new();
        cancellation.cancel();
        let project = project_showing(&["a.mp4"]);
        let (result, counts) = write(&project, &backend, &cancellation, |_| {});
        assert!(matches!(result, Err(ExportError::Cancelled)));
        assert!(counts.is_empty());
        assert_eq!(backend.written_frame_count(), 0);
    }

    #[test]
    fn a_panic_while_reporting_does_not_leave_the_threads_waiting() {
        let backend = NotedExport::default();
        let project = project_showing(&["a.mp4"; 4]);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            write(&project, &backend, &ExportCancellation::new(), |_| {
                panic!("the interface is gone")
            })
        }));
        assert!(panic.is_err());
        assert!(!backend.calls().contains(&SinkCall::Finish));
    }
}

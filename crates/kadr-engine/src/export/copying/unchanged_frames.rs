//! Finding the frames of the timeline that show a picture of a video as it is.
//!
//! The question is put to the frame composer itself ([`FramePreparer`]), whose rules are
//! the export's: every frame is prepared as if it were to be drawn, but from pictures that
//! stand in for those of the videos ([`StandInVideos`]). Nothing is read, and a new effect
//! that draws on a clip's picture is taken into account here without another word.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use kadr_core::clip::Clip;
use kadr_core::effect::EffectKind;
use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaBackend, MediaError,
    VideoFrame, VideoFrameSource, YuvColorSpace, YuvPicture,
};

use kadr_render::LayerPlacement;

use super::super::clip_layers::{clip_under_playhead, plan_track_picture};
use super::super::frame_composer::FramePreparer;
use super::super::{ExportCancellation, ExportError};

/// Frames of the timeline that follow each other and show, as they are, the pictures of a
/// video played at its own speed.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct UnchangedStretch {
    pub(super) frames: Range<u64>,
    pub(super) file_path: PathBuf,
    /// The size the project gives the pictures of the file: the canvas's.
    pub(super) described_size: PictureSize,
    pub(super) frame_rate: Option<FrameRate>,
    /// The moments of the file its first and last frames show.
    pub(super) first_moment: Timestamp,
    pub(super) last_moment: Timestamp,
}

impl UnchangedStretch {
    /// Its first frame, and what it shows.
    pub(super) fn anchor(&self) -> FrameAnchor {
        FrameAnchor {
            frame: self.frames.start,
            moment: self.first_moment,
        }
    }
}

/// A frame of the export and the moment of a video it shows, both going on at the same
/// pace from there: what tells when a copied picture is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct FrameAnchor {
    pub(super) frame: u64,
    pub(super) moment: Timestamp,
}

impl FrameAnchor {
    /// When `moment` of the video is reached in the export: at the anchor for what comes
    /// before.
    pub(super) fn time_in_export(&self, moment: Timestamp, frame_rate: FrameRate) -> Timestamp {
        let elapsed = moment.span_since(self.moment).unwrap_or(TimeSpan::ZERO);
        frame_rate.timestamp_of_frame(self.frame) + elapsed
    }
}

/// What the frames of a timeline are.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct TimelineFrames {
    pub(super) unchanged: Vec<UnchangedStretch>,
    /// How many frames show something else than one video as it is.
    pub(super) edited_frame_count: u64,
    /// How many show a video whose pictures have another size than the canvas.
    pub(super) resized_frame_count: u64,
}

/// What one frame shows.
enum FrameContent<'project> {
    Unchanged {
        media: &'project MediaAssetDescription,
        described_size: PictureSize,
        moment: Timestamp,
    },
    Edited,
    Resized,
}

/// Sorts the first `frame_count` frames of `project`'s timeline.
pub(super) fn find_unchanged_frames(
    project: &Project,
    frame_count: u64,
    cancellation: &ExportCancellation,
) -> Result<TimelineFrames, ExportError> {
    let frame_rate = project.settings().frame_rate;
    let stand_ins = StandInVideos::default();
    let mut preparer = FramePreparer::new();
    let mut frames = TimelineFrames::default();
    for frame_index in 0..frame_count {
        if cancellation.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let frame_start = frame_rate.timestamp_of_frame(frame_index);
        match content_of_frame(project, frame_start, &mut preparer, &stand_ins) {
            FrameContent::Unchanged {
                media,
                described_size,
                moment,
            } => {
                let goes_on = frames.unchanged.last_mut().filter(|stretch| {
                    stretch.frames.end == frame_index
                        && stretch.file_path == media.file_path
                        && stretch.described_size == described_size
                        && moment.span_since(stretch.first_moment)
                            == frame_start
                                .span_since(frame_rate.timestamp_of_frame(stretch.frames.start))
                });
                if let Some(stretch) = goes_on {
                    stretch.frames.end += 1;
                    stretch.last_moment = moment;
                } else {
                    frames.unchanged.push(UnchangedStretch {
                        frames: frame_index..frame_index + 1,
                        file_path: media.file_path.clone(),
                        described_size,
                        frame_rate: media.frame_rate,
                        first_moment: moment,
                        last_moment: moment,
                    });
                }
            }
            FrameContent::Edited => frames.edited_frame_count += 1,
            FrameContent::Resized => frames.resized_frame_count += 1,
        }
    }
    // A clip played faster or slower, backwards, or frozen shows moments that do not
    // follow each other as the frames do.
    let stretch_count = frames.unchanged.len();
    frames
        .unchanged
        .retain(|stretch| stretch.frames.end - stretch.frames.start > 1);
    frames.edited_frame_count += (stretch_count - frames.unchanged.len()) as u64;
    Ok(frames)
}

/// What the frame of `project`'s timeline at `frame_start` shows.
fn content_of_frame<'project>(
    project: &'project Project,
    frame_start: Timestamp,
    preparer: &mut FramePreparer,
    stand_ins: &StandInVideos,
) -> FrameContent<'project> {
    let Some((clip, media, described_size)) = lone_video_at(project, frame_start) else {
        return FrameContent::Edited;
    };
    if has_enabled_blur(clip) {
        return FrameContent::Edited;
    }
    if described_size != project.settings().canvas_size {
        return FrameContent::Resized;
    }
    let is_shown_as_it_is = preparer
        .prepare_frame_at(project, stand_ins, frame_start)
        .is_ok_and(|frame| frame.is_shown_as_it_is());
    match stand_ins.last_asked() {
        Some((file_path, moment)) if is_shown_as_it_is && file_path == media.file_path => {
            FrameContent::Unchanged {
                media,
                described_size,
                moment,
            }
        }
        _ => FrameContent::Edited,
    }
}

/// The clip shown at `frame_start` when nothing else is, and it shows a video: its file
/// and the size of its pictures. The other frames are not worth preparing.
fn lone_video_at(
    project: &Project,
    frame_start: Timestamp,
) -> Option<(&Clip, &MediaAssetDescription, PictureSize)> {
    let canvas_size = project.settings().canvas_size;
    let mut lone_clip = None;
    let visible_tracks = project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind != TrackKind::Audio && !track.is_hidden);
    for track in visible_tracks {
        if track.kind == TrackKind::Subtitle {
            if clip_under_playhead(track, frame_start).is_some() {
                return None;
            }
            continue;
        }
        let picture = plan_track_picture(track, frame_start, canvas_size);
        if picture.combination.is_some() {
            return None;
        }
        for layer in &picture.layers {
            // A clip moved, enlarged or turned is not worth preparing either: its
            // background, for one, would be blurred for nothing.
            if layer.resting_placement() != LayerPlacement::FITTED {
                return None;
            }
            if lone_clip.replace(layer.clip).is_some() {
                return None;
            }
        }
    }
    let clip: &Clip = lone_clip?;
    let media = &project.media_asset(clip.media_asset_id()?)?.description;
    (media.kind == MediaKind::Video).then_some((clip, media, media.picture_size?))
}

/// Whether the clip hides something on some of its frames. None of them is copied, not
/// even those where it hides nothing: what is copied is the file's own data, and a face
/// is not left to a rounding of its times.
fn has_enabled_blur(clip: &Clip) -> bool {
    clip.effects
        .iter()
        .any(|effect| effect.is_enabled && matches!(effect.kind, EffectKind::TrackedBlur(_)))
}

/// Videos whose pictures are all alike, of the size and colours an export writes: only the
/// moments they are asked for matter.
#[derive(Default)]
struct StandInVideos {
    pictures: Mutex<HashMap<PictureSize, Arc<VideoFrame>>>,
    last_asked: Arc<Mutex<Option<(PathBuf, Timestamp)>>>,
}

impl StandInVideos {
    /// The file and the moment of the last picture asked for, once.
    fn last_asked(&self) -> Option<(PathBuf, Timestamp)> {
        lock(&self.last_asked).take()
    }

    fn picture_of_size(&self, size: PictureSize) -> Option<Arc<VideoFrame>> {
        let mut pictures = lock(&self.pictures);
        if let Some(picture) = pictures.get(&size) {
            return Some(Arc::clone(picture));
        }
        let (width, height) = (size.width_in_pixels, size.height_in_pixels);
        let plane = |width: u32, height: u32| vec![0; width as usize * height as usize];
        let chroma_plane = plane(
            YuvPicture::chroma_width(width),
            YuvPicture::chroma_height(height),
        );
        let picture = YuvPicture::from_planes(
            width,
            height,
            plane(width, height),
            chroma_plane.clone(),
            chroma_plane,
            YuvColorSpace::BT709_LIMITED,
        );
        let picture = Arc::new(VideoFrame::Yuv420(picture.ok()?));
        pictures.insert(size, Arc::clone(&picture));
        Some(picture)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn nothing_to_read(file_path: &Path) -> MediaError {
    MediaError::CannotOpenFile {
        file_path: file_path.to_path_buf(),
        reason: "only the frames' content is looked for".to_string(),
    }
}

impl MediaBackend for StandInVideos {
    fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
        Err(nothing_to_read(file_path))
    }

    fn open_video_source(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        Err(nothing_to_read(file_path))
    }

    fn open_video_source_as_described(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        let picture = described_size
            .and_then(|size| self.picture_of_size(size))
            .ok_or_else(|| nothing_to_read(file_path))?;
        Ok(Box::new(StandInVideo {
            file_path: file_path.to_path_buf(),
            picture,
            last_asked: Arc::clone(&self.last_asked),
        }))
    }

    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError> {
        Err(nothing_to_read(&request.file_path))
    }

    fn create_export_sink(
        &self,
        settings: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError> {
        Err(nothing_to_read(&settings.output_path))
    }
}

/// One of the [`StandInVideos`].
struct StandInVideo {
    file_path: PathBuf,
    picture: Arc<VideoFrame>,
    last_asked: Arc<Mutex<Option<(PathBuf, Timestamp)>>>,
}

impl VideoFrameSource for StandInVideo {
    fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        *lock(&self.last_asked) = Some((self.file_path.clone(), source_time));
        Ok(Arc::clone(&self.picture))
    }
}

#[cfg(test)]
mod tests {
    use kadr_core::clip::AnimatableProperty;
    use kadr_core::commands::{
        AddClip, AddTrack, CreatedObjectsExt, ImportMedia, SetClipBackgroundFill,
        SetClipPropertyValue, TrackPosition,
    };
    use kadr_core::compositing::BackgroundFill;
    use kadr_core::history::EditSession;
    use kadr_core::project::ProjectSettings;

    use super::*;

    /// A second of a video of the canvas's size, `scale` times larger, on a blurred copy of
    /// itself.
    fn project_showing_a_video(scale: f32) -> Project {
        let settings = ProjectSettings::landscape_1080p();
        let (canvas_size, frame_rate) = (settings.canvas_size, settings.frame_rate);
        let mut session = EditSession::new(Project::new(settings)).unwrap();
        let track = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let description = MediaAssetDescription {
            file_path: PathBuf::from("a.mp4"),
            display_name: "a.mp4".to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(1)),
            picture_size: Some(canvas_size),
            frame_rate: Some(frame_rate),
            audio_format: None,
        };
        let media = session
            .execute(ImportMedia::new(description))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let clip = session
            .execute(AddClip::media(
                track,
                media,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(1),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        let fill = BackgroundFill::BlurredCopy { blur_strength: 0.6 };
        session
            .execute(SetClipBackgroundFill::new(clip, Some(fill)))
            .unwrap();
        let property = AnimatableProperty::Scale;
        session
            .execute(SetClipPropertyValue::new(clip, property, scale))
            .unwrap();
        session.into_project()
    }

    #[test]
    fn a_background_that_would_not_show_changes_nothing() {
        let project = project_showing_a_video(1.0);
        let frame_count = project.settings().frame_rate.as_frames_per_second() as u64;
        let frames =
            find_unchanged_frames(&project, frame_count, &ExportCancellation::new()).unwrap();
        assert_eq!(frames.unchanged.len(), 1);
        assert_eq!(frames.unchanged[0].frames, 0..frame_count);
    }

    #[test]
    fn a_reduced_clip_is_known_to_be_edited_without_blurring_its_background() {
        let project = project_showing_a_video(0.5);
        let videos = StandInVideos::default();
        let content = content_of_frame(
            &project,
            Timestamp::ZERO,
            &mut FramePreparer::new(),
            &videos,
        );
        assert!(matches!(content, FrameContent::Edited));
        assert!(lock(&videos.pictures).is_empty(), "a picture was asked for");
    }
}

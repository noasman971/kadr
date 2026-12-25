//! Choosing the pictures an export copies, and what it is left to encode.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::compressed_video::{
    CompressedVideoSource, CompressedVideoStream, CopyObstacle, CopyableSearch, CopyableStretch,
    JoinedStreams, JoinedVideo, read_copyable_stretch,
};
use kadr_media::{MediaBackend, VideoCodec, VideoEncoderPreference};

use super::super::{ExportCancellation, ExportError};
use super::unchanged_frames::{FrameAnchor, UnchangedStretch, find_unchanged_frames};

/// A shorter copy is not worth it: the encoder has to start again after it, which takes as
/// long as encoding a second of video.
const SHORTEST_COPY: TimeSpan = TimeSpan::from_milliseconds(1_000);

/// How far the frame rate of a video may be from the project's, as a fraction: phones film
/// at 29.97 or 30.02 frames per second what they call 30.
const LARGEST_FRAME_RATE_DIFFERENCE: f64 = 0.01;

/// The most kinds of videos copied into one file: a video track numbers their settings,
/// and has 16 numbers at least, of which the encoder needs some.
const MOST_KINDS_OF_VIDEOS: usize = 12;

/// A picture that starts less than this after a frame counts as shown by it: the times of
/// a project whose frames do not last a whole number of ticks are rounded.
const FRAME_START_TOLERANCE: TimeSpan = TimeSpan::from_ticks(706);

/// How far after the start of a clip a place to start a copy is looked for: a video that
/// has none for so long is not worth reading further.
const LONGEST_SEARCH_FOR_A_START: TimeSpan = TimeSpan::from_milliseconds(30_000);

/// The most frames that the last picture of the file may be shown for: a player may stop
/// at its start, before the end of the sound.
const MOST_FRAMES_OF_THE_LAST_PICTURE: u64 = 2;

/// How a video is to be encoded where it is not copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WantedEncoding {
    /// The compression format to use when that of the videos copied does not decide.
    pub video_codec: VideoCodec,
    /// Which encoders may be used.
    pub encoder_preference: VideoEncoderPreference,
}

/// A video whose pictures are copied.
#[derive(Debug, Clone, PartialEq)]
pub(in super::super) struct CopiedVideo {
    pub(in super::super) file_path: PathBuf,
    pub(in super::super) described_size: PictureSize,
    pub(in super::super) stream: CompressedVideoStream,
}

/// Frames of the export whose pictures are copied.
#[derive(Debug, Clone, PartialEq)]
pub(in super::super) struct CopiedPiece {
    /// Its index among [`CopyPlan::videos`].
    pub(in super::super) video: usize,
    pub(in super::super) frames: Range<u64>,
    /// Tells when each picture is shown.
    pub(super) anchor: FrameAnchor,
    pub(super) stretch: CopyableStretch,
}

/// A part of the export.
#[derive(Debug, Clone, PartialEq)]
pub(in super::super) enum ExportPiece {
    Encoded(Range<u64>),
    Copied(CopiedPiece),
}

/// How each frame of an export is written: encoded, or copied from a video.
#[derive(Debug, Clone, PartialEq)]
pub(in super::super) struct CopyPlan {
    /// The compression format of the file: that of the videos copied.
    pub(in super::super) codec: VideoCodec,
    /// The videos copied, those copied the longest first.
    pub(in super::super) videos: Vec<CopiedVideo>,
    /// All the frames, in order.
    pub(in super::super) pieces: Vec<ExportPiece>,
}

impl CopyPlan {
    /// The plan of an ordinary export: every frame is encoded in `codec`.
    pub(in super::super) fn encoding_everything(codec: VideoCodec, frame_count: u64) -> Self {
        Self {
            codec,
            videos: Vec::new(),
            pieces: vec![ExportPiece::Encoded(0..frame_count)],
        }
    }

    /// Whether some pictures are copied.
    pub(in super::super) fn copies_pictures(&self) -> bool {
        !self.videos.is_empty()
    }

    /// The frames that are encoded, in order.
    pub(in super::super) fn encoded_frames(&self) -> impl Iterator<Item = u64> {
        self.pieces
            .iter()
            .filter_map(|piece| match piece {
                ExportPiece::Encoded(frames) => Some(frames.clone()),
                ExportPiece::Copied(_) => None,
            })
            .flatten()
    }

    /// How many frames show a copied picture.
    pub(in super::super) fn copied_frame_count(&self) -> u64 {
        self.pieces
            .iter()
            .map(|piece| match piece {
                ExportPiece::Encoded(_) => 0,
                ExportPiece::Copied(piece) => frame_count_of(&piece.frames),
            })
            .sum()
    }

    /// What the output file has to be ready for.
    pub(in super::super) fn joined_video(&self) -> JoinedVideo {
        let copies = self.pieces.iter().filter_map(|piece| match piece {
            ExportPiece::Encoded(_) => None,
            ExportPiece::Copied(piece) => Some((
                &self.videos[piece.video].stream,
                frame_count_of(&piece.frames),
            )),
        });
        JoinedVideo {
            copied_bits_per_second: average_bit_rate(copies),
            copied_streams: self
                .videos
                .iter()
                .map(|video| video.stream.clone())
                .collect(),
            encodes_pictures: self.encoded_frames().next().is_some(),
        }
    }
}

fn frame_count_of(frames: &Range<u64>) -> u64 {
    frames.end.saturating_sub(frames.start)
}

/// How many bits a second of the pictures copied takes, on average: `copies` gives the
/// video of each and how many frames show it. The encoded pictures beside them take as
/// many, and the size announced goes by it. `None` when one is not known, or without
/// copies.
fn average_bit_rate<'copies>(
    copies: impl IntoIterator<Item = (&'copies CompressedVideoStream, u64)>,
) -> Option<u64> {
    let (mut bits, mut frame_count) = (0_u128, 0_u64);
    for (stream, frames) in copies {
        bits += u128::from(stream.bit_rate_in_bits_per_second?) * u128::from(frames);
        frame_count += frames;
    }
    u64::try_from(bits.checked_div(u128::from(frame_count))?).ok()
}

/// Why a part of the timeline cannot be copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotCopiedReason {
    /// It shows something else than one video as it is: a title, an effect, a photo, a
    /// transition, another speed, nothing…
    Edited,
    /// The video has another size than the project.
    PictureSize,
    /// The video has another frame rate than the project.
    FrameRate,
    /// It is next to a cut, up to the first picture of the video that can be decoded
    /// alone, or it is too short.
    NearCut,
    /// The video goes on for long without a picture that can be decoded alone, where a
    /// copy could start.
    NoPlaceToStart,
    /// The video is of another kind than those copied: only videos in one compression
    /// format, turned alike, can be copied into a file.
    OtherKind,
    /// The video itself cannot be copied.
    Video(CopyObstacle),
}

/// How long is not copied, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotCopiedPart {
    /// Why.
    pub reason: NotCopiedReason,
    /// How long.
    pub duration: TimeSpan,
}

/// What an export that copies the unchanged parts would copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopySurvey {
    /// How long the timeline lasts, in whole frames.
    pub duration: TimeSpan,
    /// The compression format of the file: that of the videos copied. `None` when nothing
    /// can be copied.
    pub codec: Option<VideoCodec>,
    /// How long is copied.
    pub copied: TimeSpan,
    /// About how many bytes that adds to the file; `None` when the videos do not say how
    /// heavy they are.
    pub copied_size_in_bytes: Option<u64>,
    /// What is not, the longest first.
    pub not_copied: Vec<NotCopiedPart>,
}

/// Frames that can be copied, whatever the others are.
#[derive(Debug, Clone)]
struct FoundCopy {
    video: usize,
    frames: Range<u64>,
    anchor: FrameAnchor,
    stretch: CopyableStretch,
}

/// Everything that can be copied of a timeline, from videos of all kinds.
#[derive(Default)]
struct FoundCopies {
    videos: Vec<CopiedVideo>,
    copies: Vec<FoundCopy>,
    not_copied_frames: HashMap<NotCopiedReason, u64>,
}

impl FoundCopies {
    fn leave(&mut self, reason: NotCopiedReason, frame_count: u64) {
        if frame_count > 0 {
            *self.not_copied_frames.entry(reason).or_default() += frame_count;
        }
    }

    /// How many frames can be copied from each video.
    fn frame_counts(&self) -> Vec<u64> {
        let mut counts = vec![0; self.videos.len()];
        for copy in &self.copies {
            counts[copy.video] += frame_count_of(&copy.frames);
        }
        counts
    }

    /// The videos to copy into a file compressed in `codec`, those copied the longest
    /// first: the pictures of all of them are stored alike, and their settings fit
    /// together.
    fn videos_for(&self, codec: VideoCodec) -> Vec<usize> {
        let counts = self.frame_counts();
        let mut layouts: HashMap<(PictureSize, PictureOrientation), Vec<usize>> = HashMap::new();
        for (index, video) in self.videos.iter().enumerate() {
            if video.stream.codec == codec && counts[index] > 0 {
                layouts
                    .entry((video.stream.stored_size, video.stream.orientation))
                    .or_default()
                    .push(index);
            }
        }
        let frames_of =
            |videos: &Vec<usize>| videos.iter().map(|video| counts[*video]).sum::<u64>();
        let mut videos = layouts
            .into_values()
            // The first video decides between two that copy as much.
            .max_by_key(|videos| (frames_of(videos), std::cmp::Reverse(videos[0])))
            .unwrap_or_default();
        videos.sort_by_key(|video| std::cmp::Reverse(counts[*video]));
        let mut streams = JoinedStreams::new(codec);
        let mut kinds: Vec<&Vec<Vec<u8>>> = Vec::new();
        videos.retain(|video| {
            let settings = &self.videos[*video].stream.parameter_sets;
            if kinds.contains(&settings) {
                return true;
            }
            let fits = kinds.len() < MOST_KINDS_OF_VIDEOS && streams.add_stream(settings).is_ok();
            if fits {
                kinds.push(settings);
            }
            fits
        });
        videos
    }

    /// The compression format that lets the most be copied among those `backend` can
    /// write, with the videos copied and how many frames they give; the one `wanted` when
    /// two do as well. `None` when nothing can be copied.
    fn best_copies(
        &self,
        backend: &dyn MediaBackend,
        wanted: WantedEncoding,
    ) -> Option<(VideoCodec, Vec<usize>, u64)> {
        if self.copies.is_empty() {
            return None;
        }
        let counts = self.frame_counts();
        let capabilities = backend.export_capabilities();
        [VideoCodec::H264, VideoCodec::Hevc]
            .into_iter()
            .filter(|codec| {
                capabilities
                    .video_unavailability_reason(*codec, wanted.encoder_preference)
                    .is_none()
            })
            .map(|codec| {
                let videos = self.videos_for(codec);
                let frame_count = videos.iter().map(|video| counts[*video]).sum();
                (codec, videos, frame_count)
            })
            .filter(|(_, videos, _)| !videos.is_empty())
            .max_by_key(|(codec, _, frame_count)| (*frame_count, *codec == wanted.video_codec))
    }
}

/// How the `frame_count` frames of `project` are written into one file: the longest copies
/// possible, the rest encoded, in the compression format of the videos copied. `None` when
/// nothing can be copied; the format `wanted` is chosen when another does as well.
///
/// # Errors
///
/// Fails only when cancelled: a video that cannot be copied is left to be encoded.
pub(in super::super) fn plan_copies(
    project: &Project,
    backend: &dyn MediaBackend,
    wanted: WantedEncoding,
    frame_count: u64,
    cancellation: &ExportCancellation,
) -> Result<Option<CopyPlan>, ExportError> {
    let found = find_copies(project, backend, frame_count, cancellation)?;
    let Some((codec, videos, _)) = found.best_copies(backend, wanted) else {
        return Ok(None);
    };
    let mut pieces = Vec::new();
    let mut planned_until = 0;
    for copy in &found.copies {
        let Some(video) = videos.iter().position(|video| *video == copy.video) else {
            continue;
        };
        if copy.frames.start > planned_until {
            pieces.push(ExportPiece::Encoded(planned_until..copy.frames.start));
        }
        planned_until = copy.frames.end;
        pieces.push(ExportPiece::Copied(CopiedPiece {
            video,
            frames: copy.frames.clone(),
            anchor: copy.anchor,
            stretch: copy.stretch,
        }));
    }
    if planned_until < frame_count {
        pieces.push(ExportPiece::Encoded(planned_until..frame_count));
    }
    Ok(Some(CopyPlan {
        codec,
        videos: videos
            .into_iter()
            .map(|video| found.videos[video].clone())
            .collect(),
        pieces,
    }))
}

/// What an export of `project` copying its unchanged parts would copy, the rest encoded as
/// `wanted`, for an interface to say before it is asked for. Reads a little of each video:
/// not for the thread that draws a window.
///
/// # Errors
///
/// Fails only when cancelled.
pub fn survey_copyable_parts(
    project: &Project,
    backend: &dyn MediaBackend,
    wanted: WantedEncoding,
    cancellation: &ExportCancellation,
) -> Result<CopySurvey, ExportError> {
    let frame_rate = project.settings().frame_rate;
    let frame_count = frame_rate.frame_count_covering(project.timeline().duration());
    let found = find_copies(project, backend, frame_count, cancellation)?;
    let duration_of =
        |frame_count: u64| TimeSpan::from_ticks(frame_rate.timestamp_of_frame(frame_count).ticks());
    let best = found.best_copies(backend, wanted);
    let copied_frame_count = best.as_ref().map_or(0, |(_, _, frame_count)| *frame_count);
    let counts = found.frame_counts();
    let copied_size_in_bytes = match &best {
        None => Some(0),
        Some((_, videos, _)) => {
            let copies = videos
                .iter()
                .map(|video| (&found.videos[*video].stream, counts[*video]));
            let seconds = duration_of(copied_frame_count).as_seconds();
            average_bit_rate(copies)
                .map(|bit_rate| (bit_rate as f64 * seconds / f64::from(u8::BITS)) as u64)
        }
    };
    let mut not_copied = found.not_copied_frames.clone();
    let of_another_kind = found.frame_counts().iter().sum::<u64>() - copied_frame_count;
    if of_another_kind > 0 {
        not_copied.insert(NotCopiedReason::OtherKind, of_another_kind);
    }
    let mut not_copied: Vec<_> = not_copied.into_iter().collect();
    not_copied.sort_by_key(|(reason, frame_count)| {
        (std::cmp::Reverse(*frame_count), format!("{reason:?}"))
    });
    Ok(CopySurvey {
        duration: duration_of(frame_count),
        codec: best.map(|(codec, _, _)| codec),
        copied: duration_of(copied_frame_count),
        copied_size_in_bytes,
        not_copied: not_copied
            .into_iter()
            .map(|(reason, frame_count)| NotCopiedPart {
                reason,
                duration: duration_of(frame_count),
            })
            .collect(),
    })
}

/// Opens the videos of a timeline as they are compressed, one at a time.
struct CompressedVideos<'backend> {
    backend: &'backend dyn MediaBackend,
    /// The index among [`FoundCopies::videos`] of each file looked at, or why it cannot be
    /// copied.
    known: HashMap<(PathBuf, PictureSize), Result<usize, NotCopiedReason>>,
    open: Option<(usize, Box<dyn CompressedVideoSource>)>,
    /// The videos that went on for long without a place to start: they are not read again
    /// for each of their clips.
    without_places_to_start: HashSet<usize>,
}

impl CompressedVideos<'_> {
    /// The pictures that can be copied of `stretch`, and the video they come from.
    fn copyable_part_of(
        &mut self,
        stretch: &UnchangedStretch,
        videos: &mut Vec<CopiedVideo>,
    ) -> Result<(usize, CopyableStretch), NotCopiedReason> {
        let (first_moment, last_moment) = (stretch.first_moment, stretch.last_moment);
        let video = self.open_video_of(stretch, videos)?;
        let Some((_, source)) = &mut self.open else {
            return Err(NotCopiedReason::Video(CopyObstacle::Unreadable));
        };
        // Its beginning may still be copied: that takes no search.
        let longest_search = if self.without_places_to_start.contains(&video) {
            TimeSpan::ZERO
        } else {
            LONGEST_SEARCH_FOR_A_START
        };
        match read_copyable_stretch(source.as_mut(), first_moment, last_moment, longest_search) {
            Ok(CopyableSearch::Found(copyable)) => Ok((video, copyable)),
            Ok(CopyableSearch::NothingBetween) => Err(NotCopiedReason::NearCut),
            Ok(CopyableSearch::NoPlaceToStart) => {
                self.without_places_to_start.insert(video);
                Err(NotCopiedReason::NoPlaceToStart)
            }
            Err(_) => Err(NotCopiedReason::Video(CopyObstacle::Unreadable)),
        }
    }

    /// Opens the video that `stretch` shows, if it is not open already, and gives its index
    /// among `videos`.
    fn open_video_of(
        &mut self,
        stretch: &UnchangedStretch,
        videos: &mut Vec<CopiedVideo>,
    ) -> Result<usize, NotCopiedReason> {
        let key = (stretch.file_path.clone(), stretch.described_size);
        let known = self.known.get(&key).copied().transpose()?;
        if let (Some(known), Some((open, _))) = (known, &self.open)
            && known == *open
        {
            return Ok(known);
        }
        self.open = None;
        match self.opened(stretch) {
            Ok(source) => {
                let index = known.unwrap_or(videos.len());
                if known.is_none() {
                    videos.push(CopiedVideo {
                        file_path: stretch.file_path.clone(),
                        described_size: stretch.described_size,
                        stream: source.stream().clone(),
                    });
                }
                self.known.insert(key, Ok(index));
                self.open = Some((index, source));
                Ok(index)
            }
            Err(reason) => {
                self.known.insert(key, Err(reason));
                Err(reason)
            }
        }
    }

    fn opened(
        &self,
        stretch: &UnchangedStretch,
    ) -> Result<Box<dyn CompressedVideoSource>, NotCopiedReason> {
        let source = self
            .backend
            .open_compressed_video(&stretch.file_path, Some(stretch.described_size))
            .map_err(NotCopiedReason::Video)?;
        let stream = source.stream();
        // The file may have changed since the project described it.
        if stream.orientation.turned_size(stream.stored_size) != stretch.described_size {
            return Err(NotCopiedReason::PictureSize);
        }
        Ok(source)
    }
}

fn find_copies(
    project: &Project,
    backend: &dyn MediaBackend,
    frame_count: u64,
    cancellation: &ExportCancellation,
) -> Result<FoundCopies, ExportError> {
    let frame_rate = project.settings().frame_rate;
    let shortest = frame_rate.frame_count_covering(SHORTEST_COPY);
    let timeline = find_unchanged_frames(project, frame_count, cancellation)?;
    let mut found = FoundCopies::default();
    found.leave(NotCopiedReason::Edited, timeline.edited_frame_count);
    found.leave(NotCopiedReason::PictureSize, timeline.resized_frame_count);
    let mut videos = CompressedVideos {
        backend,
        known: HashMap::new(),
        open: None,
        without_places_to_start: HashSet::new(),
    };
    for stretch in &timeline.unchanged {
        if cancellation.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let stretch_frame_count = frame_count_of(&stretch.frames);
        if stretch_frame_count < shortest {
            found.leave(NotCopiedReason::NearCut, stretch_frame_count);
            continue;
        }
        if !is_close_to(stretch.frame_rate, frame_rate) {
            found.leave(NotCopiedReason::FrameRate, stretch_frame_count);
            continue;
        }
        let (video, copyable) = match videos.copyable_part_of(stretch, &mut found.videos) {
            Ok(copyable) => copyable,
            Err(reason) => {
                found.leave(reason, stretch_frame_count);
                continue;
            }
        };
        let mut frames = frames_showing(stretch, &copyable, frame_rate);
        if frames.end == frame_count {
            frames.end = end_of_a_last_copy(&frames, stretch, &copyable, frame_rate);
        }
        let copied_frame_count = frame_count_of(&frames);
        if copied_frame_count < shortest {
            found.leave(NotCopiedReason::NearCut, stretch_frame_count);
            continue;
        }
        found.leave(
            NotCopiedReason::NearCut,
            stretch_frame_count - copied_frame_count,
        );
        found.copies.push(FoundCopy {
            video,
            frames,
            anchor: stretch.anchor(),
            stretch: copyable,
        });
    }
    Ok(found)
}

fn is_close_to(video_frame_rate: Option<FrameRate>, project_frame_rate: FrameRate) -> bool {
    let expected = project_frame_rate.as_frames_per_second();
    video_frame_rate.is_some_and(|frame_rate| {
        (frame_rate.as_frames_per_second() - expected).abs()
            <= expected * LARGEST_FRAME_RATE_DIFFERENCE
    })
}

/// The frames of `stretch` that show the pictures of `copy`.
fn frames_showing(
    stretch: &UnchangedStretch,
    copy: &CopyableStretch,
    frame_rate: FrameRate,
) -> Range<u64> {
    let first = first_frame_showing(copy.start, stretch, frame_rate);
    first..first_frame_showing(copy.end, stretch, frame_rate)
}

/// The first frame of `stretch` that shows `moment` of its video, or what comes after it.
fn first_frame_showing(
    moment: Timestamp,
    stretch: &UnchangedStretch,
    frame_rate: FrameRate,
) -> u64 {
    let time = stretch.anchor().time_in_export(moment, frame_rate);
    let ticks = time.ticks().saturating_sub(FRAME_START_TOLERANCE.ticks());
    frame_rate
        .frame_count_covering(TimeSpan::from_ticks(ticks))
        .clamp(stretch.frames.start, stretch.frames.end)
}

/// Where a copy that ends the file, of `frames`, has to stop. The last picture of a video
/// filmed on a screen may last for seconds: it is encoded again and again after its first
/// frame, or the pictures of the file would end long before its sound.
fn end_of_a_last_copy(
    frames: &Range<u64>,
    stretch: &UnchangedStretch,
    copy: &CopyableStretch,
    frame_rate: FrameRate,
) -> u64 {
    let last_picture = first_frame_showing(copy.last_shown, stretch, frame_rate);
    if frames.end > last_picture + MOST_FRAMES_OF_THE_LAST_PICTURE {
        last_picture + 1
    } else {
        frames.end
    }
}

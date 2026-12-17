//! Following a selected region through a clip: the analysis behind the tracked blur.
//!
//! 1. [`RegionTrackingRequest::for_clip`] finds the clip's video file, the part
//!    of it the clip shows, and the moment of the file shown at the chosen
//!    timeline time.
//! 2. [`track_region`] decodes that part of the file and follows the region
//!    with `kadr-vision`'s `RegionTracker`, **forwards** to the end and
//!    **backwards** to the start from the selected frame, on frames shrunk to
//!    about 640 pixels wide. The track is smoothed, then turned into the
//!    [`RegionSample`]s of a [`TrackedBlur`]: one sample per frame where the
//!    motion is not a straight line, fewer where it is.
//! 3. [`export_tracking_debug_video`] draws the tracked box and its confidence on
//!    every frame, to check an analysis by eye.
//!
//! Backwards tracking decodes the file in chunks of [`BACKWARD_CHUNK_IN_FRAMES`]
//! frames, each chunk read forwards then tracked in reverse: decoders are fast
//! forwards and slow backwards.
//!
//! See `docs/tracking-and-blur.md`.

mod correction;
mod debug_video;
mod track_samples;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kadr_core::clip::{Clip, ClipContent, MediaSegment};
use kadr_core::effect::{
    BlurOffStretch, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
    TrackingConfidence, UnsureRange,
};
use kadr_core::error::EditError;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::{Track, TrackKind};
use kadr_media::{MediaBackend, MediaError};
use kadr_vision::{
    GreyImage, MINIMUM_REGION_SIDE_IN_PIXELS, Region, RegionTracker, TrackedRegion, TrackingError,
    TrackingState, shrink_factor_for_tracking, smooth_track,
};

use crate::frame_reading::{FrameReader, FrameReadingError};
pub use correction::{corrected_tracked_blur, find_tracked_blur};
pub use debug_video::{DebugVideoRequest, export_tracking_debug_video};

use crate::clip_geometry::clip_source_time_shown_at;
use crate::export::clip_layers::timeline_range_showing;

/// Frames decoded at once when tracking backwards (about one second of video,
/// 30 small grey images in memory).
pub const BACKWARD_CHUNK_IN_FRAMES: u64 = 30;

/// What to track.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionTrackingRequest {
    /// The video file.
    pub video_path: PathBuf,
    /// Its frame rate.
    pub frame_rate: FrameRate,
    /// The size of its pictures.
    pub picture_size: PictureSize,
    /// The first moment to analyse, in the file's time.
    pub source_start: Timestamp,
    /// The end of the part to analyse (excluded), in the file's time.
    pub source_end: Timestamp,
    /// The moment the region was selected, in the file's time.
    pub selection_time: Timestamp,
    /// The selected region, in the file's pixels (origin at the top-left corner).
    pub selection: PixelRegion,
    /// Who drew the selection: the first selection of a blur, or a correction.
    pub selection_origin: RegionSampleOrigin,
}

impl RegionTrackingRequest {
    /// The request for `selection`, drawn on clip `clip_id` as shown at
    /// `timeline_time`. The whole part of the file the clip shows is analysed,
    /// with the handles the transitions of the clips touching it show
    /// underneath, past its cuts (as far as the file goes).
    ///
    /// # Errors
    ///
    /// The clip does not exist, does not show a video on a video track, or is not
    /// on screen at `timeline_time`.
    pub fn for_clip(
        project: &Project,
        clip_id: ClipId,
        timeline_time: Timestamp,
        selection: PixelRegion,
    ) -> Result<Self, RegionTrackingError> {
        let (_, footage) = clip_and_its_footage(project, clip_id)?;
        // In its handles too: a face under a neighbour's transition is
        // selected (or corrected) where it shows.
        let selection_time = clip_source_time_shown_at(project, clip_id, timeline_time)?.ok_or(
            RegionTrackingError::TimeOutsideClip {
                clip_id,
                timeline_time,
            },
        )?;
        Ok(Self {
            video_path: footage.video_path,
            frame_rate: footage.frame_rate,
            picture_size: footage.picture_size,
            source_start: footage.shown_source_start,
            source_end: footage.shown_source_end,
            selection_time,
            selection,
            selection_origin: RegionSampleOrigin::UserSelection,
        })
    }

    /// Checks, without decoding anything, that the selection can be tracked:
    /// inside the picture and large enough. [`track_region`] checks it again,
    /// and also that the region has some detail.
    ///
    /// # Errors
    ///
    /// [`RegionTrackingError::SelectionOutsidePicture`] or
    /// [`RegionTrackingError::SelectionTooSmall`].
    pub fn check_selection(&self) -> Result<(), RegionTrackingError> {
        check_selection(
            self,
            shrink_factor_for_tracking(self.picture_size.width_in_pixels as usize),
        )
    }
}

/// What a clip shows of its video, as an analysis of it sees it: the file, the
/// size of its pictures, and the parts of it the clip shows.
///
/// An analysis's result fits the clip only while it shows the same part of the
/// same file, with handles no longer than this ([`ClipFootage::change_since`]):
/// a clip cut in two (split, silences removed) shows less of the file, the
/// pieces cut from it showing the rest; a transition added at the cut after it
/// shows more of it (one removed shows less, which the analysis still covers;
/// one at its own start shows the clip before it); a project opened again may
/// have turned the file's pictures upright.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipFootage {
    /// The video file.
    pub video_path: PathBuf,
    /// Its frame rate.
    pub frame_rate: FrameRate,
    /// The size of its pictures.
    pub picture_size: PictureSize,
    /// The first moment of the file the clip itself shows, at its first cut.
    pub clip_source_start: Timestamp,
    /// The end (excluded) of the part of the file the clip itself shows.
    pub clip_source_end: Timestamp,
    /// The first moment of the file drawn for the clip: its own part, widened
    /// by the handles the transitions of the clips touching it show. What
    /// [`RegionTrackingRequest::for_clip`] analyses starts here.
    pub shown_source_start: Timestamp,
    /// The end (excluded) of the part of the file drawn for the clip.
    pub shown_source_end: Timestamp,
}

impl ClipFootage {
    /// What clip `clip_id` of `project` shows now.
    ///
    /// # Errors
    ///
    /// The clip does not exist, or does not show a video on a video track.
    pub fn of_clip(project: &Project, clip_id: ClipId) -> Result<Self, RegionTrackingError> {
        clip_and_its_footage(project, clip_id).map(|(_, footage)| footage)
    }

    /// The indexes of the first and last frames drawn for the clip (its
    /// handles included): the frames an analysis of the clip now follows.
    pub fn frames_shown(&self) -> (u64, u64) {
        let first = self.frame_rate.frame_index_at(self.shown_source_start);
        let last = self
            .frame_rate
            .frame_count_covering(TimeSpan::from_ticks(self.shown_source_end.ticks()))
            .saturating_sub(1)
            .max(first);
        (first, last)
    }

    /// How the clip's footage changed since `before` (its footage when an
    /// analysis started) in a way the analysis does not fit; `None` when it
    /// still fits the clip. Every host adding an analysis to a project asks
    /// first: a blur added to the first piece of a clip cut meanwhile would
    /// leave the face visible in the other pieces, which hold no copy of it.
    ///
    /// Handles that only got shorter (a transition beside the clip removed or
    /// shortened, the clip moved away from one) are no change: they show less
    /// of what was analysed, which still covers everything drawn. Nor is any
    /// change of the clip's own entry and exit transitions: they show its
    /// neighbours past their cuts, never this clip past its own.
    pub fn change_since(&self, before: &Self) -> Option<FootageChange> {
        let same_video = (&self.video_path, self.frame_rate, self.picture_size)
            == (&before.video_path, before.frame_rate, before.picture_size);
        if (self.clip_source_start, self.clip_source_end)
            != (before.clip_source_start, before.clip_source_end)
        {
            Some(FootageChange::CutOrTrimmed)
        } else if !same_video {
            Some(FootageChange::VideoDescribedAgain)
        } else if self.shown_source_start < before.shown_source_start
            || self.shown_source_end > before.shown_source_end
        {
            Some(FootageChange::TransitionsChanged)
        } else {
            None
        }
    }
}

/// How a clip's footage changed while it was analysed ([`ClipFootage::change_since`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootageChange {
    /// Cut (split, silences removed) or trimmed: the clip shows another part
    /// of its video, and the pieces cut from it show the rest.
    CutOrTrimmed,
    /// Its handles, where the transitions of the clips touching it show it
    /// past its cuts (the entry of the clip after it, the exit of the clip
    /// before it), show moments of its video that were not analysed: such a
    /// transition added or made longer (at a cut, the one after this clip),
    /// the clip sped up or moved next to one, or the neighbour holding it,
    /// shorter than its two transitions (drawn shortened in proportion),
    /// changed so that this one is drawn longer. The clip's own entry and exit
    /// never widen its handles: they show its neighbours.
    TransitionsChanged,
    /// Its video was described again (another file, size or frame rate).
    VideoDescribedAgain,
}

/// Clip `clip_id` of `project`, and what it shows (see [`ClipFootage::of_clip`]).
fn clip_and_its_footage(
    project: &Project,
    clip_id: ClipId,
) -> Result<(&Clip, ClipFootage), RegionTrackingError> {
    let (track, clip) = project.timeline().find_clip(clip_id).ok_or_else(|| {
        RegionTrackingError::Edit(EditError::ClipNotFound {
            clip_id,
            existing_clip_ids: project.timeline().clip_ids(),
        })
    })?;
    // A video placed on an audio track only gives its sound: it is never drawn.
    let ClipContent::Media(segment) = &clip.content else {
        return Err(RegionTrackingError::NotAVideoClip { clip_id });
    };
    if track.kind != TrackKind::Video {
        return Err(RegionTrackingError::NotAVideoClip { clip_id });
    }
    let description = project
        .media_asset(segment.media_asset_id)
        .map(|asset| &asset.description)
        .ok_or(RegionTrackingError::NotAVideoClip { clip_id })?;
    let (Some(picture_size), Some(frame_rate)) = (description.picture_size, description.frame_rate)
    else {
        return Err(RegionTrackingError::NotAVideoClip { clip_id });
    };
    let (shown_source_start, shown_source_end) =
        source_range_shown(track, clip, segment, description.duration);
    let footage = ClipFootage {
        video_path: description.file_path.clone(),
        frame_rate,
        picture_size,
        clip_source_start: segment.source_start,
        clip_source_end: segment.source_end,
        shown_source_start,
        shown_source_end,
    };
    Ok((clip, footage))
}

/// The part of the file `track` shows of `clip` (which shows `segment`), start
/// included and end excluded: the clip's own range, widened by the handles the
/// transitions of the clips touching it show (`timeline_range_showing` in
/// `export/clip_layers.rs`), kept inside a file lasting `file_duration`. Without
/// a known duration, nothing is added past the clip's end.
pub(crate) fn source_range_shown(
    track: &Track,
    clip: &Clip,
    segment: &MediaSegment,
    file_duration: Option<TimeSpan>,
) -> (Timestamp, Timestamp) {
    let (shown_from, shown_until) = timeline_range_showing(track, clip);
    // Played forwards, the handle before the clip shows earlier moments and the
    // one after it later ones; played backwards, the other way round, and the
    // moment shown at `shown_from` is the last one (included).
    let (earliest, end) = if segment.direction.is_reversed() {
        (
            shown_until
                .checked_sub(TimeSpan::from_ticks(1))
                .and_then(|last_moment| clip.source_time_continued_at(last_moment)),
            clip.source_time_continued_at(shown_from)
                .map(|latest| latest + TimeSpan::from_ticks(1)),
        )
    } else {
        (
            clip.source_time_continued_at(shown_from),
            clip.source_time_continued_at(shown_until),
        )
    };
    let source_start = earliest.map_or(segment.source_start, |start| {
        start.min(segment.source_start)
    });
    let file_end = file_duration.map_or(segment.source_end, |duration| Timestamp::ZERO + duration);
    let source_end = end
        .map_or(segment.source_end, |end| end.min(file_end))
        .max(segment.source_end);
    (source_start, source_end)
}

/// The stretches of `blur`, a tracked blur of clip `clip_id`, to check, in the
/// file's time and in time order: where the tracker was not confident
/// ([`TrackedBlur::unsure_ranges`]), and, as lost, the frames the clip shows
/// (its handles under its neighbours' transitions included) that the blur's
/// samples do not reach. Those were never analysed: shown since the blur was
/// made (a transition set or made longer beside the clip, the clip made
/// longer), they keep the region of the blur's first or last sample, whatever
/// the face does there. A correction there analyses them
/// ([`RegionTrackingRequest::for_correction`] runs on to the end of what the
/// clip shows). Computed when asked, never stored: every interface lists
/// these, so the user and Claude check and correct the same moments.
///
/// The blur's stretches without blur are left out (decision record 0130): it
/// hides nothing there, so there is nothing to check.
pub fn tracked_blur_ranges_to_check(
    project: &Project,
    clip_id: ClipId,
    blur: &TrackedBlur,
) -> Vec<UnsureRange> {
    outside_off_stretches(
        ranges_to_check_before_off_stretches(project, clip_id, blur),
        blur,
    )
}

/// [`tracked_blur_ranges_to_check`], stretches without blur included.
fn ranges_to_check_before_off_stretches(
    project: &Project,
    clip_id: ClipId,
    blur: &TrackedBlur,
) -> Vec<UnsureRange> {
    let mut ranges = blur.unsure_ranges();
    let (Some(first_sample), Some(last_sample)) =
        (blur.region_samples.first(), blur.region_samples.last())
    else {
        return ranges;
    };
    for never_analysed in tracked_blur_frames_never_analysed(project, clip_id, blur) {
        if never_analysed.first_source_time < first_sample.source_time {
            match ranges.first_mut() {
                // One stretch with an unsure one starting at the first sample.
                Some(range) if range.first_source_time == first_sample.source_time => {
                    range.first_source_time = never_analysed.first_source_time;
                    range.confidence = TrackingConfidence::Lost;
                }
                _ => ranges.insert(0, never_analysed),
            }
        } else {
            match ranges.last_mut() {
                // One stretch with an unsure one ending at the last sample.
                Some(range) if range.last_source_time == last_sample.source_time => {
                    range.last_source_time = never_analysed.last_source_time;
                    range.confidence = TrackingConfidence::Lost;
                }
                _ => ranges.push(never_analysed),
            }
        }
    }
    ranges
}

/// `ranges` without the moments `blur` hides nothing at: the parts of each
/// range before and after each of its stretches without blur.
fn outside_off_stretches(ranges: Vec<UnsureRange>, blur: &TrackedBlur) -> Vec<UnsureRange> {
    blur.off_stretches.iter().fold(ranges, |ranges, stretch| {
        ranges
            .into_iter()
            .flat_map(|range| parts_outside(range, stretch))
            .collect()
    })
}

/// The parts of `range` before and after `stretch`, none if it is inside.
fn parts_outside(range: UnsureRange, stretch: &BlurOffStretch) -> Vec<UnsureRange> {
    let mut parts = Vec::new();
    if range.first_source_time < stretch.start_source_time
        && let Some(just_before) = stretch
            .start_source_time
            .checked_sub(TimeSpan::from_ticks(1))
    {
        parts.push(UnsureRange {
            last_source_time: range.last_source_time.min(just_before),
            ..range
        });
    }
    if let Some(end) = stretch.end_source_time
        && range.last_source_time >= end
    {
        parts.push(UnsureRange {
            first_source_time: range.first_source_time.max(end),
            ..range
        });
    }
    parts
}

/// The frames clip `clip_id` shows (its handles under its neighbours'
/// transitions included) that `blur`, one of its tracked blurs, never
/// analysed, as lost ranges in the file's time, in time order: those before
/// the frame of its first sample, and those after the frame of its last one.
/// The clip shows them since the blur was made (a transition set or made
/// longer beside it, the clip made longer): the blur holds its first or last
/// region there, whatever the face does, and the render treats them as lost
/// frames ([`TrackedBlur::region_shown_at`]). Empty when the blur covers what
/// the clip shows, has no samples, or the clip shows no video.
pub fn tracked_blur_frames_never_analysed(
    project: &Project,
    clip_id: ClipId,
    blur: &TrackedBlur,
) -> Vec<UnsureRange> {
    let (Ok(footage), Some(first_sample), Some(last_sample)) = (
        ClipFootage::of_clip(project, clip_id),
        blur.region_samples.first(),
        blur.region_samples.last(),
    ) else {
        return Vec::new();
    };
    let frame_rate = footage.frame_rate;
    let (first_shown, last_shown) = footage.frames_shown();
    let first_sampled = frame_rate.frame_index_at(first_sample.source_time);
    let last_sampled = frame_rate.frame_index_at(last_sample.source_time);
    let not_analysed = |first_frame: u64, last_frame: u64| UnsureRange {
        first_source_time: frame_rate.timestamp_of_frame(first_frame),
        last_source_time: frame_rate.timestamp_of_frame(last_frame),
        confidence: TrackingConfidence::Lost,
    };
    let mut ranges = Vec::new();
    if first_shown < first_sampled {
        ranges.push(not_analysed(
            first_shown,
            (first_sampled - 1).min(last_shown),
        ));
    }
    if last_sampled < last_shown {
        ranges.push(not_analysed(
            (last_sampled + 1).max(first_shown),
            last_shown,
        ));
    }
    ranges
}

/// How many of the frames a clip shows (its handles included) a tracked blur
/// analysed, and how many are in its ranges to check
/// ([`tracked_blur_ranges_to_check`]), counted as the interfaces list them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackedBlurFrameCounts {
    /// Frames shown that the blur analysed.
    pub analysed: u64,
    /// Frames shown that the blur never analysed (all of them lost).
    pub never_analysed: u64,
    /// Frames shown in an uncertain range to check.
    pub uncertain: u64,
    /// Frames shown in a lost range to check: lost by the tracker, never
    /// analysed, or unsure in one stretch with frames never analysed.
    pub lost: u64,
}

/// The frame counts of `blur`, a tracked blur of clip `clip_id` (see
/// [`TrackedBlurFrameCounts`]). All zero when the clip shows no video.
pub fn tracked_blur_frame_counts(
    project: &Project,
    clip_id: ClipId,
    blur: &TrackedBlur,
) -> TrackedBlurFrameCounts {
    let Ok(footage) = ClipFootage::of_clip(project, clip_id) else {
        return TrackedBlurFrameCounts::default();
    };
    let frame_rate = footage.frame_rate;
    let (first_shown, last_shown) = footage.frames_shown();
    let frames_shown_in = |range: &UnsureRange| {
        let first = frame_rate
            .frame_index_at(range.first_source_time)
            .max(first_shown);
        let last = frame_rate
            .frame_index_at(range.last_source_time)
            .min(last_shown);
        (last + 1).saturating_sub(first)
    };
    let never_analysed: u64 = tracked_blur_frames_never_analysed(project, clip_id, blur)
        .iter()
        .map(frames_shown_in)
        .sum();
    let mut counts = TrackedBlurFrameCounts {
        analysed: if blur.region_samples.is_empty() {
            0
        } else {
            (last_shown - first_shown + 1) - never_analysed
        },
        never_analysed,
        ..TrackedBlurFrameCounts::default()
    };
    for range in tracked_blur_ranges_to_check(project, clip_id, blur) {
        match range.confidence {
            TrackingConfidence::Lost => counts.lost += frames_shown_in(&range),
            TrackingConfidence::Uncertain | TrackingConfidence::Confident => {
                counts.uncertain += frames_shown_in(&range);
            }
        }
    }
    counts
}

/// How many frames each enabled tracked blur of a project shows that it never
/// analysed ([`tracked_blur_frames_never_analysed`]). Taken before an edit, it
/// tells which blurs the edit made show more of them (a transition added or
/// made longer beside their clip), so the answer or notice can say so at once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FramesNeverAnalysedByBlur {
    /// By clip and blur; blurs that show none are left out.
    frame_counts: BTreeMap<(ClipId, EffectId), u64>,
}

impl FramesNeverAnalysedByBlur {
    /// Those of `project`.
    pub fn of(project: &Project) -> Self {
        let mut frame_counts = BTreeMap::new();
        for (_, clip) in project.timeline().all_clips() {
            for effect in clip.effects.iter().filter(|effect| effect.is_enabled) {
                let EffectKind::TrackedBlur(blur) = &effect.kind else {
                    continue;
                };
                let never_analysed =
                    tracked_blur_frame_counts(project, clip.id, blur).never_analysed;
                if never_analysed > 0 {
                    frame_counts.insert((clip.id, effect.id), never_analysed);
                }
            }
        }
        Self { frame_counts }
    }

    /// The enabled tracked blurs of `project` (the same project after an edit)
    /// that show more frames they never analysed than here, by clip and blur.
    pub fn blurs_showing_more_in(&self, project: &Project) -> Vec<(ClipId, EffectId)> {
        Self::of(project)
            .frame_counts
            .into_iter()
            .filter(|(blur, count)| {
                self.frame_counts
                    .get(blur)
                    .is_none_or(|count_before| count > count_before)
            })
            .map(|(blur, _)| blur)
            .collect()
    }
}

/// The shortest side a selection may have in a video `picture_width` pixels
/// wide, in the video's pixels (the tracker needs some detail to follow).
pub fn minimum_selection_side_in_pixels(picture_width: u32) -> f32 {
    MINIMUM_REGION_SIDE_IN_PIXELS * shrink_factor_for_tracking(picture_width as usize) as f32
}

/// How far the analysis has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackingProgress {
    /// Frames analysed so far.
    pub analysed_frame_count: u64,
    /// Frames to analyse in all.
    pub total_frame_count: u64,
}

impl TrackingProgress {
    /// Progress from 0 to 1.
    pub fn fraction(&self) -> f64 {
        if self.total_frame_count == 0 {
            return 1.0;
        }
        self.analysed_frame_count as f64 / self.total_frame_count as f64
    }
}

/// Lets another thread (the interface) stop an analysis. Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct TrackingCancellation {
    is_cancelled: Arc<AtomicBool>,
}

impl TrackingCancellation {
    /// A cancellation switch that is off.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the analysis to stop as soon as possible.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether [`TrackingCancellation::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }
}

/// The tracker's answer for one frame, in the file's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedFrame {
    /// The moment the frame starts, in the file's time.
    pub source_time: Timestamp,
    /// Where the region is (smoothed), or was last seen when lost.
    pub region: PixelRegion,
    /// How sure the tracker was.
    pub confidence: TrackingConfidence,
    /// The user's selection, or the tracker's answer.
    pub origin: RegionSampleOrigin,
    /// How clearly the correlation filter found the region (`None` for the
    /// selected frame).
    pub peak_to_sidelobe_ratio: Option<f32>,
}

/// The result of an analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionTrackingReport {
    /// Every analysed frame, in time order.
    pub frames: Vec<TrackedFrame>,
    /// The samples to store in a [`TrackedBlur`]: the frames, without those a
    /// straight line between their neighbours already gives within a pixel.
    pub region_samples: Vec<RegionSample>,
    /// Where the tracker was not confident.
    pub unsure_ranges: Vec<UnsureRange>,
    /// How much the frames were shrunk for tracking (1 = not at all).
    pub shrink_factor: usize,
}

impl RegionTrackingReport {
    /// How many frames had each confidence: (confident, uncertain, lost).
    pub fn confidence_counts(&self) -> (usize, usize, usize) {
        let count = |confidence| {
            self.frames
                .iter()
                .filter(|frame| frame.confidence == confidence)
                .count()
        };
        (
            count(TrackingConfidence::Confident),
            count(TrackingConfidence::Uncertain),
            count(TrackingConfidence::Lost),
        )
    }

    /// A tracked blur in `style` (shape, margin, softness) holding these samples.
    pub fn tracked_blur_like(&self, style: &TrackedBlur) -> TrackedBlur {
        TrackedBlur {
            region_samples: self.region_samples.clone(),
            ..style.clone()
        }
    }
}

/// Why an analysis failed.
#[derive(Debug, thiserror::Error)]
pub enum RegionTrackingError {
    /// The clip does not exist.
    #[error(transparent)]
    Edit(#[from] EditError),
    /// The clip shows a text, a sound, a still image or a freeze frame, or is
    /// on an audio track.
    #[error(
        "clip {clip_id} does not show a video: only video clips on a video track can be tracked, not a text, a sound, a still image or a freeze frame (a freeze frame keeps the blurs and the stabilisation of the clip it was taken from)"
    )]
    NotAVideoClip {
        /// The clip asked for.
        clip_id: ClipId,
    },
    /// The effect to correct is not a tracked blur.
    #[error("effect {effect_id} of clip {clip_id} is not a tracked blur")]
    NotATrackedBlur {
        /// The clip asked for.
        clip_id: ClipId,
        /// The effect asked for.
        effect_id: EffectId,
    },
    /// The clip is not on screen at the requested time.
    #[error("clip {clip_id} is not on screen at {timeline_time}")]
    TimeOutsideClip {
        /// The clip asked for.
        clip_id: ClipId,
        /// The requested timeline time.
        timeline_time: Timestamp,
    },
    /// The selected region is outside the picture, or not a proper rectangle.
    #[error(
        "the region (left {}, top {}, {} × {} pixels) is not inside the {} × {} picture",
        selection.left_in_pixels,
        selection.top_in_pixels,
        selection.width_in_pixels,
        selection.height_in_pixels,
        picture_size.width_in_pixels,
        picture_size.height_in_pixels
    )]
    SelectionOutsidePicture {
        /// The selected region.
        selection: PixelRegion,
        /// The size of the video's pictures.
        picture_size: PictureSize,
    },
    /// The selected region is too small to follow.
    #[error(
        "the region is {width_in_pixels} × {height_in_pixels} pixels: each side must be at least \
         {minimum_side_in_pixels} pixels to be tracked in this video"
    )]
    SelectionTooSmall {
        /// The region's width.
        width_in_pixels: f32,
        /// The region's height.
        height_in_pixels: f32,
        /// The shortest side accepted for this video.
        minimum_side_in_pixels: f32,
    },
    /// The selected region and its surroundings are uniform.
    #[error("the region and its surroundings are uniform: there is nothing to follow")]
    SelectionWithoutTexture,
    /// The selected region itself is uniform, even if its surroundings are not.
    #[error("the region itself is uniform: it has no detail to recognise it by when it is lost")]
    SelectionWithoutDetail,
    /// The debug video was cancelled.
    #[error("the debug video was cancelled")]
    DebugVideoCancelled,
    /// The finished debug video could not be put in place.
    #[error("could not create \"{}\": {reason}", output_path.display())]
    CannotPlaceDebugVideo {
        /// The requested output file.
        output_path: PathBuf,
        /// What the system said.
        reason: String,
    },
    /// The video's pictures changed size in the middle of the clip.
    #[error(
        "the video's pictures change size in the middle of the clip, which tracking does not support"
    )]
    VideoSizeChanged,
    /// The analysis was cancelled.
    #[error("the analysis was cancelled")]
    Cancelled,
    /// Reading the video failed.
    #[error(transparent)]
    Media(#[from] MediaError),
}

impl From<FrameReadingError> for RegionTrackingError {
    fn from(error: FrameReadingError) -> Self {
        match error {
            FrameReadingError::SizeChanged => Self::VideoSizeChanged,
            FrameReadingError::Media(error) => Self::Media(error),
        }
    }
}

/// The frames of the request, by index.
#[derive(Debug, Clone, Copy)]
struct FrameRange {
    first: u64,
    selected: u64,
    last: u64,
}

impl FrameRange {
    fn of(request: &RegionTrackingRequest) -> Self {
        let frame_rate = request.frame_rate;
        let first = frame_rate.frame_index_at(request.source_start);
        let frames_before_end =
            frame_rate.frame_count_covering(TimeSpan::from_ticks(request.source_end.ticks()));
        let last = frames_before_end.saturating_sub(1).max(first);
        let selected = frame_rate
            .frame_index_at(request.selection_time)
            .clamp(first, last);
        Self {
            first,
            selected,
            last,
        }
    }

    fn count(&self) -> u64 {
        self.last - self.first + 1
    }
}

/// Counts analysed frames, reports progress and checks for cancellation.
struct ProgressCounter<'a> {
    progress: TrackingProgress,
    on_progress: &'a mut dyn FnMut(TrackingProgress),
    cancellation: &'a TrackingCancellation,
}

impl ProgressCounter<'_> {
    fn check_cancellation(&self) -> Result<(), RegionTrackingError> {
        if self.cancellation.is_cancelled() {
            return Err(RegionTrackingError::Cancelled);
        }
        Ok(())
    }

    fn count_one_frame(&mut self) {
        self.progress.analysed_frame_count += 1;
        (self.on_progress)(self.progress);
    }
}

/// Follows `request.selection` through the requested part of the video.
///
/// `on_progress` is called after every frame; `cancellation` is checked before
/// every frame.
///
/// # Errors
///
/// See [`RegionTrackingError`].
pub fn track_region(
    backend: &dyn MediaBackend,
    request: &RegionTrackingRequest,
    on_progress: &mut dyn FnMut(TrackingProgress),
    cancellation: &TrackingCancellation,
) -> Result<RegionTrackingReport, RegionTrackingError> {
    let frames = FrameRange::of(request);
    let shrink_factor = shrink_factor_for_tracking(request.picture_size.width_in_pixels as usize);
    check_selection(request, shrink_factor)?;
    let selection = region_from_pixels(&request.selection).in_shrunk_image(shrink_factor);
    let mut reader = FrameReader::open(
        backend,
        &request.video_path,
        request.frame_rate,
        request.picture_size,
        shrink_factor,
    )?;
    let mut counter = ProgressCounter {
        progress: TrackingProgress {
            analysed_frame_count: 0,
            total_frame_count: frames.count(),
        },
        on_progress,
        cancellation,
    };

    counter.check_cancellation()?;
    let selected_image = reader.grey_frame(frames.selected)?;
    counter.count_one_frame();
    let start = TrackingStart {
        request,
        image: selected_image,
        selection,
        frames,
    };
    let forward = track_forwards(&mut reader, &start, &mut counter)?;
    let backward = track_backwards(&mut reader, &start, &mut counter)?;

    let selection_answer = TrackedRegion {
        region: selection,
        state: TrackingState::Confident,
        peak_to_sidelobe_ratio: f32::INFINITY,
    };
    let track: Vec<TrackedRegion> = backward
        .into_iter()
        .rev()
        .chain(std::iter::once(selection_answer))
        .chain(forward)
        .collect();
    let smoothed = smooth_track(&track, request.frame_rate.as_frames_per_second() as f32);
    let selected_offset = (frames.selected - frames.first) as usize;
    let tracked_frames: Vec<TrackedFrame> = smoothed
        .iter()
        .zip(&track)
        .enumerate()
        .map(|(offset, (smoothed, raw))| {
            let source_time = request
                .frame_rate
                .timestamp_of_frame(frames.first + offset as u64);
            if offset == selected_offset {
                return TrackedFrame {
                    source_time,
                    region: request.selection,
                    confidence: TrackingConfidence::Confident,
                    origin: request.selection_origin,
                    peak_to_sidelobe_ratio: None,
                };
            }
            TrackedFrame {
                source_time,
                region: pixels_from_region(&smoothed.region.in_full_size_image(shrink_factor)),
                confidence: confidence_of(raw.state),
                origin: RegionSampleOrigin::Tracker,
                peak_to_sidelobe_ratio: Some(raw.peak_to_sidelobe_ratio),
            }
        })
        .collect();
    let region_samples = track_samples::simplified_samples(&tracked_frames);
    let unsure_ranges = TrackedBlur {
        region_samples: region_samples.clone(),
        ..TrackedBlur::with_default_style()
    }
    .unsure_ranges();
    Ok(RegionTrackingReport {
        frames: tracked_frames,
        region_samples,
        unsure_ranges,
        shrink_factor,
    })
}

/// Where both passes start: the selected frame and region.
struct TrackingStart<'a> {
    request: &'a RegionTrackingRequest,
    image: GreyImage,
    selection: Region,
    frames: FrameRange,
}

impl TrackingStart<'_> {
    fn start_tracker(&self) -> Result<RegionTracker, RegionTrackingError> {
        RegionTracker::start(self.image.clone(), self.selection)
            .map_err(|error| from_tracking_error(error, self.request))
    }
}

/// Tracks the frames after the selected one, in order.
fn track_forwards(
    reader: &mut FrameReader,
    start: &TrackingStart<'_>,
    counter: &mut ProgressCounter<'_>,
) -> Result<Vec<TrackedRegion>, RegionTrackingError> {
    let (request, frames) = (start.request, start.frames);
    let mut tracker = start.start_tracker()?;
    let mut answers = Vec::new();
    for frame_index in frames.selected + 1..=frames.last {
        counter.check_cancellation()?;
        let image = reader.grey_frame(frame_index)?;
        answers.push(
            tracker
                .track(image)
                .map_err(|error| from_tracking_error(error, request))?,
        );
        counter.count_one_frame();
    }
    Ok(answers)
}

/// Tracks the frames before the selected one, from the nearest to the first.
/// The answers come in that order (reverse time).
fn track_backwards(
    reader: &mut FrameReader,
    start: &TrackingStart<'_>,
    counter: &mut ProgressCounter<'_>,
) -> Result<Vec<TrackedRegion>, RegionTrackingError> {
    let (request, frames) = (start.request, start.frames);
    let mut tracker = start.start_tracker()?;
    let mut answers = Vec::new();
    let mut chunk_end = frames.selected;
    while chunk_end > frames.first {
        let chunk_start = chunk_end
            .saturating_sub(BACKWARD_CHUNK_IN_FRAMES)
            .max(frames.first);
        let mut chunk = Vec::new();
        for frame_index in chunk_start..chunk_end {
            counter.check_cancellation()?;
            chunk.push(reader.grey_frame(frame_index)?);
        }
        for image in chunk.into_iter().rev() {
            counter.check_cancellation()?;
            answers.push(
                tracker
                    .track(image)
                    .map_err(|error| from_tracking_error(error, request))?,
            );
            counter.count_one_frame();
        }
        chunk_end = chunk_start;
    }
    Ok(answers)
}

/// Refuses selections the tracker could not follow, with sizes in the file's
/// pixels (the tracker itself works on shrunk frames).
fn check_selection(
    request: &RegionTrackingRequest,
    shrink_factor: usize,
) -> Result<(), RegionTrackingError> {
    let selection = &request.selection;
    let picture = request.picture_size;
    let center_x = selection.left_in_pixels + selection.width_in_pixels / 2.0;
    let center_y = selection.top_in_pixels + selection.height_in_pixels / 2.0;
    // Shrinking drops the columns and rows left over at the right and bottom
    // edges: the tracker only sees the part of the picture the blocks cover.
    let covered = |side: u32| (side as usize / shrink_factor * shrink_factor) as f32;
    let is_inside = selection.is_well_formed()
        && (0.0..=covered(picture.width_in_pixels)).contains(&center_x)
        && (0.0..=covered(picture.height_in_pixels)).contains(&center_y);
    if !is_inside {
        return Err(RegionTrackingError::SelectionOutsidePicture {
            selection: *selection,
            picture_size: picture,
        });
    }
    let minimum_side_in_pixels = MINIMUM_REGION_SIDE_IN_PIXELS * shrink_factor as f32;
    if selection.width_in_pixels < minimum_side_in_pixels
        || selection.height_in_pixels < minimum_side_in_pixels
    {
        return Err(RegionTrackingError::SelectionTooSmall {
            width_in_pixels: selection.width_in_pixels,
            height_in_pixels: selection.height_in_pixels,
            minimum_side_in_pixels,
        });
    }
    Ok(())
}

/// The tracker's error, told with the request's own numbers (the tracker works
/// on shrunk frames, whose sizes would confuse whoever made the selection).
fn from_tracking_error(
    error: TrackingError,
    request: &RegionTrackingRequest,
) -> RegionTrackingError {
    let selection = request.selection;
    match error {
        // Both are checked beforehand by `check_selection`; kept for completeness.
        TrackingError::RegionTooSmall {
            minimum_side_in_pixels,
            ..
        } => RegionTrackingError::SelectionTooSmall {
            width_in_pixels: selection.width_in_pixels,
            height_in_pixels: selection.height_in_pixels,
            minimum_side_in_pixels: minimum_side_in_pixels
                * shrink_factor_for_tracking(request.picture_size.width_in_pixels as usize) as f32,
        },
        TrackingError::RegionOutsideImage { .. } => RegionTrackingError::SelectionOutsidePicture {
            selection,
            picture_size: request.picture_size,
        },
        TrackingError::RegionWithoutTexture => RegionTrackingError::SelectionWithoutTexture,
        TrackingError::RegionWithoutDetail => RegionTrackingError::SelectionWithoutDetail,
        TrackingError::FrameSizeChanged { .. } => RegionTrackingError::VideoSizeChanged,
    }
}

fn confidence_of(state: TrackingState) -> TrackingConfidence {
    match state {
        TrackingState::Confident => TrackingConfidence::Confident,
        TrackingState::Uncertain => TrackingConfidence::Uncertain,
        TrackingState::Lost => TrackingConfidence::Lost,
    }
}

fn region_from_pixels(region: &PixelRegion) -> Region {
    Region::from_top_left(
        region.left_in_pixels,
        region.top_in_pixels,
        region.width_in_pixels,
        region.height_in_pixels,
    )
}

fn pixels_from_region(region: &Region) -> PixelRegion {
    PixelRegion {
        left_in_pixels: region.left(),
        top_in_pixels: region.top(),
        width_in_pixels: region.width,
        height_in_pixels: region.height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_with(width: u32, selection: PixelRegion) -> RegionTrackingRequest {
        RegionTrackingRequest {
            video_path: PathBuf::from("video.mp4"),
            frame_rate: FrameRate::FPS_30,
            picture_size: PictureSize {
                width_in_pixels: width,
                height_in_pixels: width * 9 / 16,
            },
            source_start: Timestamp::from_whole_seconds(1),
            source_end: Timestamp::from_whole_seconds(3),
            selection_time: Timestamp::from_milliseconds(2_500),
            selection,
            selection_origin: RegionSampleOrigin::UserSelection,
        }
    }

    fn rectangle(left: f32, top: f32, width: f32, height: f32) -> PixelRegion {
        PixelRegion {
            left_in_pixels: left,
            top_in_pixels: top,
            width_in_pixels: width,
            height_in_pixels: height,
        }
    }

    /// Clips of a 10-second video, end to end from 0 s: source 2–4 s, 6–8 s,
    /// 8.5–10 s and 0–1 s. The second and fourth clips enter with a 0.5 s and a
    /// 1 s fade, the second leaves with a 1 s fade.
    fn clips_with_transitions() -> (Project, [ClipId; 4]) {
        use kadr_core::commands::{
            AddClip, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, SetClipTransition,
            TrackPosition,
        };
        use kadr_core::history::EditSession;
        use kadr_core::media_asset::{MediaAssetDescription, MediaKind};
        use kadr_core::project::ProjectSettings;
        use kadr_core::transition::{Transition, TransitionStyle};

        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let video_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("video.mp4"),
                display_name: "video.mp4".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(10)),
                picture_size: Some(PictureSize {
                    width_in_pixels: 1920,
                    height_in_pixels: 1080,
                }),
                frame_rate: Some(FrameRate::FPS_30),
                audio_format: None,
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let mut timeline_end = Timestamp::ZERO;
        let clip_ids = [(2_000, 4_000), (6_000, 8_000), (8_500, 10_000), (0, 1_000)].map(
            |(source_start, source_end)| {
                let clip_id = session
                    .execute(AddClip::media(
                        track_id,
                        video_id,
                        Timestamp::from_milliseconds(source_start),
                        Timestamp::from_milliseconds(source_end),
                        timeline_end,
                    ))
                    .unwrap()
                    .first_clip_id()
                    .unwrap();
                timeline_end =
                    timeline_end + TimeSpan::from_milliseconds(source_end - source_start);
                clip_id
            },
        );
        let fades = [
            (clip_ids[1], ClipEdge::Start, 500),
            (clip_ids[1], ClipEdge::End, 1_000),
            (clip_ids[3], ClipEdge::Start, 1_000),
        ];
        for (clip_id, edge, milliseconds) in fades {
            session
                .execute(SetClipTransition::new(
                    clip_id,
                    edge,
                    Some(Transition {
                        style: TransitionStyle::Fade,
                        duration: TimeSpan::from_milliseconds(milliseconds),
                    }),
                ))
                .unwrap();
        }
        (session.project().clone(), clip_ids)
    }

    #[test]
    fn the_analysis_covers_what_the_neighbours_transitions_show_past_the_cuts() {
        let (project, [first, second, third, _]) = clips_with_transitions();
        let source_range_of = |clip_id, timeline_millisecond| {
            let request = RegionTrackingRequest::for_clip(
                &project,
                clip_id,
                Timestamp::from_milliseconds(timeline_millisecond),
                rectangle(100.0, 100.0, 50.0, 50.0),
            )
            .unwrap();
            (
                request.source_start.ticks(),
                request.source_end.ticks(),
                request.selection_time.ticks(),
            )
        };
        let ticks = |milliseconds| Timestamp::from_milliseconds(milliseconds).ticks();

        // The second clip's entry shows the first one for 0.5 s past its end.
        assert_eq!(
            source_range_of(first, 1_000),
            (ticks(2_000), ticks(4_500), ticks(3_000))
        );
        // The second clip's own transitions show its neighbours, not itself.
        assert_eq!(
            source_range_of(second, 3_000),
            (ticks(6_000), ticks(8_000), ticks(7_000))
        );
        // The second clip's exit shows the third one for 1 s before its start;
        // the fourth one's entry would show it past the end of the file.
        assert_eq!(
            source_range_of(third, 4_500),
            (ticks(7_500), ticks(10_000), ticks(9_000))
        );
    }

    #[test]
    fn a_clip_is_found_in_its_handles_and_only_there() {
        use crate::clip_geometry::{
            clip_source_placement, clip_source_time_shown_at, timeline_range_showing_source,
        };

        let (project, [first, second, third, _]) = clips_with_transitions();
        let milliseconds = Timestamp::from_milliseconds;
        let shown_at = |clip_id, timeline_millisecond| {
            clip_source_time_shown_at(&project, clip_id, milliseconds(timeline_millisecond))
                .unwrap()
        };
        // Inside the clip, and under the second clip's entry, 0.5 s past its end.
        assert_eq!(shown_at(first, 1_000), Some(milliseconds(3_000)));
        assert_eq!(shown_at(first, 2_250), Some(milliseconds(4_250)));
        assert_eq!(shown_at(first, 2_500), None);
        // Under the second clip's exit, 1 s before its start; under the fourth
        // clip's entry, past the end of the file, its last frame is held.
        assert_eq!(shown_at(third, 3_500), Some(milliseconds(8_000)));
        assert_eq!(shown_at(third, 2_500), None);
        let last_moment_of_the_file = milliseconds(10_000)
            .checked_sub(TimeSpan::from_ticks(1))
            .unwrap();
        assert_eq!(shown_at(third, 5_700), Some(last_moment_of_the_file));
        assert_eq!(shown_at(third, 6_500), None);
        // The second clip's own transitions show its neighbours, not itself.
        assert_eq!(shown_at(second, 1_900), None);

        // Back to the timeline, cut to what is drawn.
        let showing = |clip_id, from_millisecond, to_millisecond| {
            timeline_range_showing_source(
                &project,
                clip_id,
                milliseconds(from_millisecond),
                milliseconds(to_millisecond),
            )
            .unwrap()
        };
        assert_eq!(
            showing(first, 3_500, 4_250),
            Some((milliseconds(1_500), milliseconds(2_250)))
        );
        assert_eq!(
            showing(first, 4_000, 6_000),
            Some((milliseconds(2_000), milliseconds(2_500)))
        );
        assert_eq!(
            showing(third, 7_000, 8_000),
            Some((milliseconds(3_000), milliseconds(3_500)))
        );
        assert_eq!(showing(first, 5_000, 6_000), None);

        // A face there is selected, or corrected, where it shows.
        let request = RegionTrackingRequest::for_clip(
            &project,
            third,
            milliseconds(3_500),
            rectangle(100.0, 100.0, 50.0, 50.0),
        )
        .unwrap();
        assert_eq!(request.selection_time, milliseconds(8_000));
        let placement = clip_source_placement(&project, third, milliseconds(3_500))
            .unwrap()
            .unwrap();
        assert_eq!(placement.source_time, milliseconds(8_000));
        assert!(
            clip_source_placement(&project, third, milliseconds(2_500))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn the_files_first_and_last_frames_are_held_where_a_handle_goes_past_them() {
        use kadr_core::commands::{ClipEdge, SetClipTransition};
        use kadr_core::history::EditSession;
        use kadr_core::transition::{Transition, TransitionStyle};

        use crate::clip_geometry::{
            clip_source_placement, clip_source_time_shown_at, timeline_range_showing_source,
        };

        let (project, [_, _, third, fourth]) = clips_with_transitions();
        // The third clip (8.5–10 s of the file, at 4–5.5 s) also fades out
        // over 0.5 s: the fourth one (0–1 s, at 5.5–6.5 s) shows under it from
        // 5 s, half a second before the beginning of the file.
        let mut session = EditSession::new(project).unwrap();
        session
            .execute(SetClipTransition::new(
                third,
                ClipEdge::End,
                Some(Transition {
                    style: TransitionStyle::Fade,
                    duration: TimeSpan::from_milliseconds(500),
                }),
            ))
            .unwrap();
        let project = session.project();
        let milliseconds = Timestamp::from_milliseconds;
        let frame_start = |frame_index| FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let showing = |clip_id, source_start, source_end| {
            timeline_range_showing_source(project, clip_id, source_start, source_end).unwrap()
        };

        // The fourth clip's entry shows the third one past the end of the
        // file, from 5.5 s to 6.5 s: its last frame (299, from 9.967 s) is
        // held there, as the renderer draws it.
        let last_moment_of_the_file = milliseconds(10_000)
            .checked_sub(TimeSpan::from_ticks(1))
            .unwrap();
        let held = clip_source_time_shown_at(project, third, milliseconds(6_000)).unwrap();
        assert_eq!(held, Some(last_moment_of_the_file));
        let placement = clip_source_placement(project, third, milliseconds(6_000))
            .unwrap()
            .expect("the held frame is drawn");
        assert_eq!(placement.source_time, last_moment_of_the_file);
        // A face there is selected, or corrected, on the last frame.
        let request = RegionTrackingRequest::for_clip(
            project,
            third,
            milliseconds(6_000),
            rectangle(100.0, 100.0, 50.0, 50.0),
        )
        .unwrap();
        assert_eq!(FrameRange::of(&request).selected, 299);
        // A range reaching the last frame shows until the transition ends,
        // whether it covers the frame or only its start.
        let last_frame_on_the_timeline =
            milliseconds(4_000) + frame_start(299).span_since(milliseconds(8_500)).unwrap();
        for range_end in [
            milliseconds(10_000),
            frame_start(299) + TimeSpan::from_ticks(1),
        ] {
            assert_eq!(
                showing(third, frame_start(299), range_end),
                Some((last_frame_on_the_timeline, milliseconds(6_500)))
            );
        }
        assert_eq!(
            showing(third, milliseconds(9_000), milliseconds(10_000)),
            Some((milliseconds(4_500), milliseconds(6_500)))
        );
        // One ending before it is not held.
        assert_eq!(
            showing(third, milliseconds(9_000), frame_start(299)),
            Some((milliseconds(4_500), last_frame_on_the_timeline))
        );

        // The third clip's exit shows the fourth one from 5 s: before 5.5 s,
        // which shows the beginning of the file, its first frame is held.
        assert_eq!(
            clip_source_time_shown_at(project, fourth, milliseconds(5_200)).unwrap(),
            Some(Timestamp::ZERO)
        );
        assert_eq!(
            showing(fourth, Timestamp::ZERO, frame_start(1)),
            Some((
                milliseconds(5_000),
                milliseconds(5_500) + TimeSpan::from_ticks(frame_start(1).ticks())
            ))
        );
        // A later range is not.
        assert_eq!(
            showing(fourth, milliseconds(100), milliseconds(200)),
            Some((milliseconds(5_600), milliseconds(5_700)))
        );
    }

    /// A tracked blur with one sample per frame from `first_frame` to
    /// `last_frame`, each with the confidence `confidence_at` gives.
    fn blur_sampled_on_frames(
        first_frame: u64,
        last_frame: u64,
        confidence_at: impl Fn(u64) -> TrackingConfidence,
    ) -> TrackedBlur {
        TrackedBlur {
            region_samples: (first_frame..=last_frame)
                .map(|frame_index| RegionSample {
                    source_time: FrameRate::FPS_30.timestamp_of_frame(frame_index),
                    region: rectangle(100.0, 100.0, 50.0, 50.0),
                    confidence: confidence_at(frame_index),
                    origin: RegionSampleOrigin::Tracker,
                })
                .collect(),
            ..TrackedBlur::with_default_style()
        }
    }

    #[test]
    fn frames_shown_past_a_blurs_samples_are_lost_ranges_to_check() {
        let (project, [first, _, third, _]) = clips_with_transitions();
        let frame_start = |frame_index| FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let range = |first_frame, last_frame, confidence| UnsureRange {
            first_source_time: frame_start(first_frame),
            last_source_time: frame_start(last_frame),
            confidence,
        };
        let confident = |_| TrackingConfidence::Confident;

        // The first clip shows 2–4 s of the file, and 4–4.5 s under the second
        // clip's entry. Analysed before that transition was set, its blur
        // stops at its last frame (119): frames 120 to 134 were never analysed.
        let analysed_before_the_transition = blur_sampled_on_frames(60, 119, confident);
        assert_eq!(
            tracked_blur_ranges_to_check(&project, first, &analysed_before_the_transition),
            [range(120, 134, TrackingConfidence::Lost)]
        );
        // Unsure up to its last sample: one stretch to check, lost.
        let unsure_at_its_end = blur_sampled_on_frames(60, 119, |frame| {
            if frame >= 110 {
                TrackingConfidence::Uncertain
            } else {
                TrackingConfidence::Confident
            }
        });
        assert_eq!(
            tracked_blur_ranges_to_check(&project, first, &unsure_at_its_end),
            [range(110, 134, TrackingConfidence::Lost)]
        );
        // Analysed with the transition: nothing left out.
        let analysed_with_the_transition = blur_sampled_on_frames(60, 134, confident);
        assert!(
            tracked_blur_ranges_to_check(&project, first, &analysed_with_the_transition).is_empty()
        );

        // The third clip shows 8.5–10 s, and 7.5–8.5 s under the second clip's
        // exit: a blur of its own frames leaves out the 30 frames before. Its
        // unsure stretch is kept as it is.
        let analysed_on_its_own_frames = blur_sampled_on_frames(255, 299, |frame| {
            if (270..=275).contains(&frame) {
                TrackingConfidence::Uncertain
            } else {
                TrackingConfidence::Confident
            }
        });
        assert_eq!(
            tracked_blur_ranges_to_check(&project, third, &analysed_on_its_own_frames),
            [
                range(225, 254, TrackingConfidence::Lost),
                range(270, 275, TrackingConfidence::Uncertain),
            ]
        );
        // A blur without samples hides nothing yet: nothing to check.
        assert!(
            tracked_blur_ranges_to_check(&project, third, &TrackedBlur::with_default_style())
                .is_empty()
        );

        // The frames never analysed alone, and the frames shown counted as
        // the ranges to check list them: the 15 frames never analysed are
        // lost, and so are the unsure ones in one stretch with them.
        assert_eq!(
            tracked_blur_frames_never_analysed(&project, first, &unsure_at_its_end),
            [range(120, 134, TrackingConfidence::Lost)]
        );
        assert_eq!(
            tracked_blur_frame_counts(&project, first, &analysed_before_the_transition),
            TrackedBlurFrameCounts {
                analysed: 60,
                never_analysed: 15,
                uncertain: 0,
                lost: 15,
            }
        );
        assert_eq!(
            tracked_blur_frame_counts(&project, first, &unsure_at_its_end),
            TrackedBlurFrameCounts {
                analysed: 60,
                never_analysed: 15,
                uncertain: 0,
                lost: 25,
            }
        );
        assert_eq!(
            tracked_blur_frame_counts(&project, third, &analysed_on_its_own_frames),
            TrackedBlurFrameCounts {
                analysed: 45,
                never_analysed: 30,
                uncertain: 6,
                lost: 30,
            }
        );
        assert_eq!(
            tracked_blur_frame_counts(&project, third, &TrackedBlur::with_default_style()),
            TrackedBlurFrameCounts::default()
        );
    }

    #[test]
    fn a_blur_hiding_nothing_somewhere_has_nothing_to_check_there() {
        let (project, [_, _, third, _]) = clips_with_transitions();
        let frame_start = |frame_index| FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let range = |first_frame, last_frame, confidence| UnsureRange {
            first_source_time: frame_start(first_frame),
            last_source_time: frame_start(last_frame),
            confidence,
        };
        let blur = blur_sampled_on_frames(255, 299, |frame| {
            if (270..=280).contains(&frame) {
                TrackingConfidence::Uncertain
            } else {
                TrackingConfidence::Confident
            }
        });
        // Off on frames 240 to 272, and from 278 to the end: what is left of
        // the frames never analysed (225–239) and of the unsure ones (273–277),
        // each ending just before its stretch without blur.
        let just_before = |frame_index| {
            frame_start(frame_index)
                .checked_sub(TimeSpan::from_ticks(1))
                .unwrap()
        };
        let partly_off = blur.with_off_stretches_added(&[
            BlurOffStretch {
                start_source_time: frame_start(240),
                end_source_time: Some(frame_start(273)),
            },
            BlurOffStretch {
                start_source_time: frame_start(278),
                end_source_time: None,
            },
        ]);
        assert_eq!(
            tracked_blur_ranges_to_check(&project, third, &partly_off),
            [
                UnsureRange {
                    last_source_time: just_before(240),
                    ..range(225, 225, TrackingConfidence::Lost)
                },
                UnsureRange {
                    last_source_time: just_before(278),
                    ..range(273, 273, TrackingConfidence::Uncertain)
                },
            ]
        );
        assert_eq!(
            tracked_blur_frame_counts(&project, third, &partly_off),
            TrackedBlurFrameCounts {
                analysed: 45,
                never_analysed: 30,
                uncertain: 5,
                lost: 15,
            }
        );
        // Off everywhere: nothing at all.
        let all_off = blur.with_off_stretches_added(&[BlurOffStretch {
            start_source_time: Timestamp::ZERO,
            end_source_time: None,
        }]);
        assert!(tracked_blur_ranges_to_check(&project, third, &all_off).is_empty());
    }

    #[test]
    fn the_footage_changes_when_the_clip_is_cut_or_its_neighbours_show_more_of_it() {
        use kadr_core::commands::{ClipEdge, SetClipTransition, SplitClip};
        use kadr_core::history::EditSession;
        use kadr_core::transition::{Transition, TransitionStyle};

        let (project, [first, second, _, _]) = clips_with_transitions();
        let milliseconds = Timestamp::from_milliseconds;
        let footage = ClipFootage::of_clip(&project, first).unwrap();
        assert_eq!(
            (footage.clip_source_start, footage.clip_source_end),
            (milliseconds(2_000), milliseconds(4_000))
        );
        // What the analysis of the clip covers, handles included.
        let request = RegionTrackingRequest::for_clip(
            &project,
            first,
            milliseconds(1_000),
            rectangle(100.0, 100.0, 50.0, 50.0),
        )
        .unwrap();
        assert_eq!(
            (footage.shown_source_start, footage.shown_source_end),
            (request.source_start, request.source_end)
        );
        assert_eq!(
            (
                &footage.video_path,
                footage.picture_size,
                footage.frame_rate
            ),
            (
                &request.video_path,
                request.picture_size,
                request.frame_rate
            )
        );

        // Cut in two: the clip shows less of the file.
        let mut session = EditSession::new(project.clone()).unwrap();
        session
            .execute(SplitClip::new(first, milliseconds(1_000)))
            .unwrap();
        let cut = ClipFootage::of_clip(session.project(), first).unwrap();
        assert_eq!(cut.clip_source_end, milliseconds(3_000));
        assert_eq!(
            cut.change_since(&footage),
            Some(FootageChange::CutOrTrimmed)
        );
        assert_eq!(footage.change_since(&footage), None);

        // A longer fade into the second clip shows more of the first one.
        let fade_into_the_second_clip = |milliseconds| {
            let mut session = EditSession::new(project.clone()).unwrap();
            session
                .execute(SetClipTransition::new(
                    second,
                    ClipEdge::Start,
                    (milliseconds > 0).then_some(Transition {
                        style: TransitionStyle::Fade,
                        duration: TimeSpan::from_milliseconds(milliseconds),
                    }),
                ))
                .unwrap();
            ClipFootage::of_clip(session.project(), first).unwrap()
        };
        let widened = fade_into_the_second_clip(2_000);
        assert_eq!(widened.clip_source_end, footage.clip_source_end);
        assert!(widened.shown_source_end > footage.shown_source_end);
        assert_eq!(
            widened.change_since(&footage),
            Some(FootageChange::TransitionsChanged)
        );

        // A shorter fade, or none, shows less of what was analysed: the
        // analysis still covers everything drawn.
        for milliseconds in [250, 0] {
            let narrowed = fade_into_the_second_clip(milliseconds);
            assert!(narrowed.shown_source_end < footage.shown_source_end);
            assert_eq!(narrowed.change_since(&footage), None);
            // The other way round, it shows more.
            assert_eq!(
                footage.change_since(&narrowed),
                Some(FootageChange::TransitionsChanged)
            );
        }

        // Its picture described again: another size, with less shown or not.
        let described_again = ClipFootage {
            picture_size: PictureSize {
                width_in_pixels: 1080,
                height_in_pixels: 1920,
            },
            ..footage.clone()
        };
        for described_again in [
            described_again.clone(),
            ClipFootage {
                shown_source_end: footage.clip_source_end,
                ..described_again
            },
        ] {
            assert_eq!(
                described_again.change_since(&footage),
                Some(FootageChange::VideoDescribedAgain)
            );
        }
    }

    #[test]
    fn the_frame_range_covers_the_clip_and_holds_the_selection() {
        let frames = FrameRange::of(&request_with(1920, rectangle(0.0, 0.0, 50.0, 50.0)));
        assert_eq!((frames.first, frames.selected, frames.last), (30, 75, 89));
        assert_eq!(frames.count(), 60);
    }

    #[test]
    fn selections_are_checked_in_the_files_pixels() {
        // 1920 pixels wide: frames are shrunk 3 times, so sides need 24 pixels.
        let too_small = request_with(1920, rectangle(100.0, 100.0, 20.0, 80.0));
        assert!(matches!(
            check_selection(&too_small, 3),
            Err(RegionTrackingError::SelectionTooSmall {
                minimum_side_in_pixels: 24.0,
                ..
            })
        ));
        let outside = request_with(1920, rectangle(1950.0, 100.0, 50.0, 50.0));
        assert!(matches!(
            check_selection(&outside, 3),
            Err(RegionTrackingError::SelectionOutsidePicture { .. })
        ));
        let fine = request_with(1920, rectangle(100.0, 100.0, 30.0, 40.0));
        assert!(check_selection(&fine, 3).is_ok());
    }

    #[test]
    fn the_columns_dropped_by_shrinking_are_outside_the_tracked_picture() {
        // 1366 pixels wide, shrunk 3 times: 455 blocks cover 1365 columns.
        let mut request = request_with(1366, rectangle(1340.0, 300.0, 52.0, 60.0));
        request.picture_size.height_in_pixels = 768;
        assert!(matches!(
            check_selection(&request, 3),
            Err(RegionTrackingError::SelectionOutsidePicture { picture_size, .. })
                if picture_size.width_in_pixels == 1366
        ));
    }

    #[test]
    fn tracker_errors_keep_the_selection_and_the_files_size() {
        let request = request_with(1920, rectangle(100.0, 100.0, 30.0, 40.0));
        let outside = TrackingError::RegionOutsideImage {
            center_x: 1.0,
            center_y: 2.0,
            image_width: 640,
            image_height: 360,
        };
        let RegionTrackingError::SelectionOutsidePicture {
            selection,
            picture_size,
        } = from_tracking_error(outside, &request)
        else {
            panic!("expected SelectionOutsidePicture");
        };
        assert_eq!(selection, request.selection);
        assert_eq!(picture_size.width_in_pixels, 1920);
        assert!(matches!(
            from_tracking_error(TrackingError::RegionWithoutDetail, &request),
            RegionTrackingError::SelectionWithoutDetail
        ));
    }

    #[test]
    fn regions_convert_both_ways() {
        let pixels = rectangle(420.0, 180.0, 160.0, 200.0);
        assert_eq!(pixels_from_region(&region_from_pixels(&pixels)), pixels);
    }
}

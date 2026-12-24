//! The decoders open for the clips on screen, and the few kept for the next cut.
//!
//! Each clip shown has a decoder of its own: during a transition, two clips of
//! one file never fight over one position. Opening one is slow (the file is
//! read again, the decoder's threads start, and it decodes from the keyframe
//! before the clip's first frame), and an edit is often one long recording cut
//! into many pieces. So when a clip is over, its decoder is **handed over** to
//! the next clip of the same file, which goes on from there; when no clip wants
//! it at once, a computer keeps a few of them idle, for a file shown again a
//! little later ([`IdleSourceLimits`]). A phone has few decoders and little
//! memory: it only hands them over, and one nobody wants is closed before
//! another one opens (decision record 0075).
//!
//! A decoder is idle only while its clip is in the project and its file is the
//! one it opened: a file written again is opened again. The decoder of a clip
//! played backwards keeps hundreds of megabytes of pictures
//! (`reversed_frames.rs`): it is handed over, never kept idle.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::{MediaBackend, MediaError, VideoFrame, VideoFrameSource};

use crate::reversed_frames::ReversedFrameSource;

/// Pictures with more pixels than this (1920 × 1080) count as large: a decoder
/// of 4K video holds several hundred megabytes.
const MOST_PIXELS_OF_A_SMALL_PICTURE: u64 = 1920 * 1080;

/// Which file a clip's pictures are read from, and how.
#[derive(Clone, Copy)]
pub(super) struct SourceReading<'path> {
    pub(super) file_path: &'path Path,
    /// The size the project describes the file's pictures with.
    pub(super) described_size: Option<PictureSize>,
    /// The size of the pictures read, when known: how much memory the decoder takes.
    pub(super) picture_size: Option<PictureSize>,
    /// Opened for quick jumps.
    pub(super) is_proxy: bool,
    /// How many pixels are enough for the pictures' longer side: `None` for all of
    /// them.
    pub(super) sufficient_longer_side: Option<u32>,
    /// Set for a clip played backwards.
    pub(super) backwards: Option<BackwardsReading>,
    /// Whether the quickest picture near the moment will do.
    pub(super) is_quick: bool,
}

impl SourceReading<'_> {
    fn open(&self, backend: &dyn MediaBackend) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        let source = match self.sufficient_longer_side {
            _ if self.is_proxy => backend.open_video_proxy(self.file_path)?,
            Some(longer_side) => backend.open_video_source_for_preview(
                self.file_path,
                self.described_size,
                longer_side,
            )?,
            None => backend.open_video_source_as_described(self.file_path, self.described_size)?,
        };
        Ok(match self.backwards {
            Some(reading) => Box::new(ReversedFrameSource::new(
                source,
                reading.frame_rate,
                reading.file_duration,
                reading.picture_size,
            )),
            None => source,
        })
    }

    /// Whether the pictures are large, or of a size nobody knows.
    fn has_large_pictures(&self) -> bool {
        self.picture_size.is_none_or(|size| {
            u64::from(size.width_in_pixels) * u64::from(size.height_in_pixels)
                > MOST_PIXELS_OF_A_SMALL_PICTURE
        })
    }
}

/// How to read a clip's file for a clip played backwards: in windows of
/// frames numbered at the file's nominal frame rate.
#[derive(Clone, Copy)]
pub(super) struct BackwardsReading {
    pub(super) frame_rate: FrameRate,
    pub(super) file_duration: Option<TimeSpan>,
    pub(super) picture_size: Option<PictureSize>,
}

/// The most decoders kept idle, waiting for a clip of their file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IdleSourceLimits {
    /// Of pictures larger than 1920 × 1080.
    large_pictures: usize,
    /// Of smaller ones.
    small_pictures: usize,
}

impl IdleSourceLimits {
    /// A computer: an interview and its cutaways, without filling the memory.
    pub(super) const COMPUTER: Self = Self {
        large_pictures: 1,
        small_pictures: 4,
    };
    /// A phone: a decoder no clip wants at once is closed.
    pub(super) const PHONE: Self = Self {
        large_pictures: 0,
        small_pictures: 0,
    };

    /// Those of the device Kadr runs on.
    pub(super) const fn for_this_platform() -> Self {
        if cfg!(target_os = "android") {
            Self::PHONE
        } else {
            Self::COMPUTER
        }
    }
}

/// The length and the modification time of a file, to notice one written again;
/// `None` for a file that cannot be looked at.
type FileState = Option<(u64, Option<SystemTime>)>;

fn state_of(file_path: &Path) -> FileState {
    let metadata = fs::metadata(file_path).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

/// A decoder, with what it reads.
struct OpenVideoSource {
    /// Checked on reuse: after an undo, a clip number can come back for another file.
    file_path: PathBuf,
    /// Checked when it is handed over.
    file_state: FileState,
    /// Checked on reuse too: it says whether the pictures come lying (decision record 0070).
    described_size: Option<PictureSize>,
    /// Checked on reuse too: whether it was opened for quick jumps.
    is_proxy: bool,
    /// Checked on reuse too: how small the pictures may be.
    sufficient_longer_side: Option<u32>,
    /// Checked on reuse too: whether frames are read in windows for a clip
    /// played backwards (decision record 0116).
    reads_backwards: bool,
    has_large_pictures: bool,
    /// The moment of the file asked for last: where the decoder is.
    last_time_asked: Timestamp,
    source: Box<dyn VideoFrameSource>,
}

impl OpenVideoSource {
    fn reads_as(&self, reading: &SourceReading<'_>) -> bool {
        self.file_path == reading.file_path
            && self.described_size == reading.described_size
            && self.is_proxy == reading.is_proxy
            && self.sufficient_longer_side == reading.sufficient_longer_side
            && self.reads_backwards == reading.backwards.is_some()
    }

    /// How far ahead of the decoder `source_time` is; the farthest there is
    /// when it is behind, where a decoder must jump back.
    fn distance_to(&self, source_time: Timestamp) -> TimeSpan {
        source_time
            .span_since(self.last_time_asked)
            .unwrap_or(TimeSpan::from_ticks(u64::MAX))
    }
}

/// The decoders of the clips on screen, and the idle ones.
pub(super) struct OpenVideoSources {
    of_clips: HashMap<ClipId, OpenVideoSource>,
    /// Those of clips no longer shown, the one shown last at the end.
    idle: Vec<(ClipId, OpenVideoSource)>,
    limits: IdleSourceLimits,
}

impl OpenVideoSources {
    pub(super) fn new(limits: IdleSourceLimits) -> Self {
        Self {
            of_clips: HashMap::new(),
            idle: Vec::new(),
            limits,
        }
    }

    /// Closes every decoder.
    pub(super) fn close_all(&mut self) {
        self.of_clips.clear();
        self.idle.clear();
    }

    /// Makes the decoders of the clips that are not among `clips_shown` idle,
    /// ready to be handed over, and closes those of clips `project` no longer has.
    pub(super) fn show_only(&mut self, project: &Project, clips_shown: &HashSet<ClipId>) {
        self.idle.extend(
            self.of_clips
                .extract_if(|clip_id, _| !clips_shown.contains(clip_id)),
        );
        if !self.idle.is_empty() {
            self.idle
                .retain(|(clip_id, _)| project.timeline().find_clip(*clip_id).is_some());
        }
    }

    /// Closes the idle decoders beyond the limits, those shown longest ago first.
    pub(super) fn close_superfluous(&mut self) {
        let IdleSourceLimits {
            mut large_pictures,
            mut small_pictures,
        } = self.limits;
        let mut kept: Vec<_> = std::mem::take(&mut self.idle)
            .into_iter()
            .rev()
            .filter(|(_, idle)| {
                let room = if idle.has_large_pictures {
                    &mut large_pictures
                } else {
                    &mut small_pictures
                };
                let is_kept = !idle.reads_backwards && *room > 0;
                *room -= usize::from(is_kept);
                is_kept
            })
            .collect();
        kept.reverse();
        self.idle = kept;
    }

    /// The picture clip `clip_id` shows of its file at `source_time`. When that
    /// fails, the clip's decoder is closed and a new one tried once: Android takes
    /// the decoders of an app left in the background, and what it took never works
    /// again. The idle ones are closed with it, as they were taken too. One that
    /// fails twice is not kept either.
    pub(super) fn picture_read(
        &mut self,
        backend: &dyn MediaBackend,
        clip_id: ClipId,
        reading: SourceReading<'_>,
        source_time: Timestamp,
    ) -> Result<Arc<VideoFrame>, MediaError> {
        let mut read_once = || {
            let picture = self
                .source_of(backend, clip_id, reading, source_time)
                .and_then(|source| {
                    if reading.is_quick {
                        source.quick_frame_near(source_time)
                    } else {
                        source.frame_at(source_time)
                    }
                });
            if picture.is_err() {
                self.of_clips.remove(&clip_id);
                self.idle.clear();
            }
            picture
        };
        read_once().or_else(|_| read_once())
    }

    /// The decoder of `clip_id`, handed over or opened if it has none reading
    /// the file as `reading` says. For a clip played backwards, it reads windows
    /// of frames forwards and keeps them (`reversed_frames.rs`).
    fn source_of(
        &mut self,
        backend: &dyn MediaBackend,
        clip_id: ClipId,
        reading: SourceReading<'_>,
        source_time: Timestamp,
    ) -> Result<&mut Box<dyn VideoFrameSource>, MediaError> {
        let has_matching_source = self
            .of_clips
            .get(&clip_id)
            .is_some_and(|open_source| open_source.reads_as(&reading));
        if !has_matching_source {
            self.of_clips.remove(&clip_id);
            let source = self.source_handed_over_or_opened(backend, &reading, source_time)?;
            self.of_clips.insert(clip_id, source);
        }
        // Just made sure of; asked again without a panic if it ever were not there.
        let open_source = match self.of_clips.entry(clip_id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(open_source_reading(backend, &reading)?),
        };
        open_source.last_time_asked = source_time;
        Ok(&mut open_source.source)
    }

    /// An idle decoder reading as `reading` says, or a new one. The idle ones
    /// beyond the limits are closed before another one opens: a phone has few.
    fn source_handed_over_or_opened(
        &mut self,
        backend: &dyn MediaBackend,
        reading: &SourceReading<'_>,
        source_time: Timestamp,
    ) -> Result<OpenVideoSource, MediaError> {
        if let Some(source) = take_nearest_reading_as(&mut self.idle, reading, source_time) {
            return Ok(source);
        }
        self.close_superfluous();
        open_source_reading(backend, reading)
    }

    /// How many decoders are open, idle ones included.
    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.of_clips.len() + self.idle.len()
    }
}

fn open_source_reading(
    backend: &dyn MediaBackend,
    reading: &SourceReading<'_>,
) -> Result<OpenVideoSource, MediaError> {
    Ok(OpenVideoSource {
        file_path: reading.file_path.to_path_buf(),
        // Looked at before it is opened: written again in between, it is only
        // opened once more than needed.
        file_state: state_of(reading.file_path),
        described_size: reading.described_size,
        is_proxy: reading.is_proxy,
        sufficient_longer_side: reading.sufficient_longer_side,
        reads_backwards: reading.backwards.is_some(),
        has_large_pictures: reading.has_large_pictures(),
        last_time_asked: Timestamp::ZERO,
        source: reading.open(backend)?,
    })
}

/// Takes the idle decoder reading a file as `reading` says that reaches
/// `source_time` soonest: the one a little before it, or else any. One whose
/// file changed since it was opened is closed instead.
fn take_nearest_reading_as(
    idle: &mut Vec<(ClipId, OpenVideoSource)>,
    reading: &SourceReading<'_>,
    source_time: Timestamp,
) -> Option<OpenVideoSource> {
    if !idle.iter().any(|(_, source)| source.reads_as(reading)) {
        return None;
    }
    let file_state = state_of(reading.file_path);
    idle.retain(|(_, source)| !source.reads_as(reading) || source.file_state == file_state);
    let nearest = idle
        .iter()
        .enumerate()
        .filter(|(_, (_, source))| source.reads_as(reading))
        .min_by_key(|(_, (_, source))| source.distance_to(source_time))
        .map(|(index, _)| index)?;
    Some(idle.remove(nearest).1)
}

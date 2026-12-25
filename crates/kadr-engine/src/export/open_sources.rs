//! The decoders open for the clips on screen, and the few kept for the next cut.
//!
//! Each clip shown has a decoder of its own: during a transition, two clips of
//! one file never fight over one position. Opening one is slow (the file is
//! read again, the decoder's threads start, and it decodes from the keyframe
//! before the clip's first frame), and an edit is often one long recording cut
//! into many pieces. So when a clip is over, its decoder is **handed over** to
//! the next clip of the same file, which goes on from there; when that clip comes
//! only later, a computer keeps a few of them idle until then
//! ([`IdleSourceLimits`]). A phone has few decoders and little memory: it only
//! hands them over, and one nobody wants is closed before another one opens
//! (decision record 0075).
//!
//! A decoder is idle only while its clip is in the project and shows the file it
//! reads, and a clip still to come shows that file too: a file shown once takes no
//! memory after that. A file written again is opened again. The decoder of a clip
//! played backwards closes with it: it keeps hundreds of megabytes of pictures
//! (`reversed_frames.rs`).
//!
//! A clip shown from the very start of its file gets a new decoder, which reads
//! from there without a jump. One handed over would have to jump back, and in some
//! files (MPEG transport streams) a jump lands on a later picture.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use kadr_core::clip::Clip;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_media::{MediaBackend, MediaError, VideoFrame, VideoFrameSource};

use crate::reversed_frames::ReversedFrameSource;

/// Pictures with more pixels than this (1920 × 1080) count as large: a decoder
/// of 4K video holds several hundred megabytes.
const MOST_PIXELS_OF_A_SMALL_PICTURE: u64 = 1920 * 1080;

/// Which file a clip's pictures are read from, and how.
#[derive(Clone, Copy)]
pub(super) struct SourceReading<'path> {
    /// The file the project shows.
    pub(super) media_path: &'path Path,
    /// The file read: that one, or its proxy.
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
    /// The file the project shows, of which `file_path` may be the proxy.
    media_path: PathBuf,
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
    /// Whether a clip still to be shown shows the file, when it is idle.
    is_wanted_later: bool,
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

    /// Whether the decoder may go on for another clip from `source_time`: not where
    /// it would have to jump back to the start of the file, as a new one is there.
    fn may_go_on_at(&self, source_time: Timestamp) -> bool {
        source_time > Timestamp::ZERO || self.last_time_asked == Timestamp::ZERO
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

    /// Whether decoders wait for a clip to come.
    pub(super) fn has_idle(&self) -> bool {
        !self.idle.is_empty()
    }

    /// Closes the decoders that wait for a clip to come.
    pub(super) fn close_idle(&mut self) {
        self.idle.clear();
    }

    /// Makes the decoders of the clips that are not among `clips_shown` at
    /// `timeline_time` idle, ready to be handed over. Closes those of clips played
    /// backwards, and those whose clip is no longer in `project` or shows another
    /// file: another project may have a clip of the same number.
    pub(super) fn show_only(
        &mut self,
        project: &Project,
        clips_shown: &HashSet<ClipId>,
        timeline_time: Timestamp,
    ) {
        self.idle.extend(
            self.of_clips
                .extract_if(|clip_id, _| !clips_shown.contains(clip_id))
                .filter(|(_, source)| !source.reads_backwards),
        );
        let of_clips = &self.of_clips;
        self.idle.retain_mut(|(clip_id, idle)| {
            idle.is_wanted_later = visible_clips(project).any(|clip| {
                let is_to_come = clip.timeline_start > timeline_time
                    || (clips_shown.contains(&clip.id) && !of_clips.contains_key(&clip.id));
                is_to_come && file_shown_by(project, clip) == Some(&idle.media_path)
            });
            project
                .timeline()
                .find_clip(*clip_id)
                .is_some_and(|(_, clip)| file_shown_by(project, clip) == Some(&idle.media_path))
        });
    }

    /// Closes the idle decoders no clip will want, and those beyond the limits,
    /// the ones shown longest ago first.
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
                let is_kept = idle.is_wanted_later && *room > 0;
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

/// The clips that show something at some moment of the timeline.
fn visible_clips(project: &Project) -> impl Iterator<Item = &Clip> {
    project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind != TrackKind::Audio && !track.is_hidden)
        .flat_map(|track| track.clips())
}

/// The file whose pictures a clip shows.
fn file_shown_by<'project>(project: &'project Project, clip: &Clip) -> Option<&'project PathBuf> {
    let media_asset = project.media_asset(clip.media_asset_id()?)?;
    Some(&media_asset.description.file_path)
}

fn open_source_reading(
    backend: &dyn MediaBackend,
    reading: &SourceReading<'_>,
) -> Result<OpenVideoSource, MediaError> {
    Ok(OpenVideoSource {
        media_path: reading.media_path.to_path_buf(),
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
        is_wanted_later: false,
        source: reading.open(backend)?,
    })
}

/// Takes the idle decoder reading a file as `reading` says that reaches
/// `source_time` soonest: the one a little before it, or else any. `None` where
/// a new one would do better. One whose file changed since it was opened is closed
/// instead.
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
        .filter(|(_, (_, source))| source.reads_as(reading) && source.may_go_on_at(source_time))
        .min_by_key(|(_, (_, source))| source.distance_to(source_time))
        .map(|(index, _)| index)?;
    Some(idle.remove(nearest).1)
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};
    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::MediaAssetDescription;
    use kadr_core::project::ProjectSettings;
    use kadr_media::{AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings};

    use super::*;
    use crate::test_media::UnreliableVideos;

    /// Videos whose picture `n` has the grey level `n`, with a keyframe every ten
    /// pictures, in a file where a jump lands on the keyframe **after** the moment
    /// asked for, even at the start, as in an MPEG transport stream.
    struct LateJumps;

    struct LateJumpingDecoder {
        /// The picture read last, if any.
        current: Option<u64>,
    }

    impl VideoFrameSource for LateJumpingDecoder {
        fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
            let asked = FrameRate::FPS_30.frame_index_at(source_time);
            let must_jump = match self.current {
                Some(current) => asked < current || asked > current + 45,
                None => source_time > Timestamp::ZERO,
            };
            let shown = if must_jump {
                (asked / 10 + 1) * 10
            } else {
                asked.max(self.current.unwrap_or(0))
            };
            self.current = Some(shown);
            let grey = u8::try_from(shown).unwrap();
            let picture = RgbaImage::from_pixel(2, 2, Rgba([grey, grey, grey, 255]));
            Ok(Arc::new(VideoFrame::Rgba(picture)))
        }
    }

    impl MediaBackend for LateJumps {
        fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
            Ok(UnreliableVideos::description_of(file_path))
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            Ok(Box::new(LateJumpingDecoder { current: None }))
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("pictures only")
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    fn time_of(frame: u64) -> Timestamp {
        FrameRate::FPS_30.timestamp_of_frame(frame)
    }

    /// Pieces of files, each its first and last frame, end to end on one track.
    fn project_of(pieces: &[(&Path, u64, u64)]) -> Project {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let mut length = 0;
        for &(file, first, last) in pieces {
            let media_id = session
                .execute(ImportMedia::new(UnreliableVideos::description_of(file)))
                .unwrap()
                .first_media_asset_id()
                .unwrap();
            session
                .execute(AddClip::media(
                    track_id,
                    media_id,
                    time_of(first),
                    time_of(last + 1),
                    time_of(length),
                ))
                .unwrap();
            length += last + 1 - first;
        }
        session.into_project()
    }

    /// What a decoder reads for the clips of a file.
    fn reading(file: &Path) -> SourceReading<'_> {
        SourceReading {
            media_path: file,
            file_path: file,
            described_size: None,
            picture_size: Some(PictureSize {
                width_in_pixels: 16,
                height_in_pixels: 8,
            }),
            is_proxy: false,
            sufficient_longer_side: None,
            backwards: None,
            is_quick: false,
        }
    }

    /// Reads the picture of frame `frame` of the timeline as the composer does.
    fn read_frame(
        sources: &mut OpenVideoSources,
        backend: &dyn MediaBackend,
        project: &Project,
        frame: u64,
    ) -> Arc<VideoFrame> {
        let time = time_of(frame);
        let (_, clip) = project
            .timeline()
            .all_clips()
            .find(|(_, clip)| clip.timeline_start <= time && time < clip.timeline_end())
            .unwrap();
        sources.show_only(project, &HashSet::from([clip.id]), time);
        let file = file_shown_by(project, clip).unwrap();
        let source_time = clip.source_time_at(time).unwrap();
        let picture = sources
            .picture_read(backend, clip.id, reading(file), source_time)
            .unwrap();
        sources.close_superfluous();
        picture
    }

    #[test]
    fn a_clip_from_the_start_of_a_file_shows_its_first_pictures_whatever_was_read_before() {
        let video = Path::new("recording.ts");
        let project = project_of(&[
            (video, 0, 24),
            (video, 0, 24),
            (video, 25, 29),
            (video, 0, 9),
        ]);
        let expected = (0..=24).chain(0..=24).chain(25..=29).chain(0..=9);
        for limits in [IdleSourceLimits::PHONE, IdleSourceLimits::COMPUTER] {
            let mut sources = OpenVideoSources::new(limits);
            for (frame, level) in (0..).zip(expected.clone()) {
                let picture = read_frame(&mut sources, &LateJumps, &project, frame);
                assert_eq!(
                    picture.to_rgba().get_pixel(0, 0).0[0],
                    level,
                    "frame {frame} with {limits:?}"
                );
            }
        }
    }

    #[test]
    fn a_decoder_no_clip_will_want_is_closed_when_its_clip_is_over() {
        let (first, second) = (Path::new("a.mp4"), Path::new("b.mp4"));
        let project = project_of(&[
            (first, 0, 9),
            (second, 0, 9),
            (first, 20, 29),
            (second, 5, 9),
        ]);
        let mut sources = OpenVideoSources::new(IdleSourceLimits::COMPUTER);
        let backend = UnreliableVideos::default();
        let open_counts: Vec<_> = [0, 10, 20, 30]
            .into_iter()
            .map(|frame| {
                read_frame(&mut sources, &backend, &project, frame);
                sources.count()
            })
            .collect();
        // The third clip is the last of its file.
        assert_eq!(open_counts, [1, 2, 2, 1]);
        assert_eq!(backend.files_opened(), [first, second]);

        // Back to the start: each decoder is wanted again, by its own clip.
        read_frame(&mut sources, &backend, &project, 0);
        assert_eq!(sources.count(), 2);
        assert!(sources.has_idle());
        sources.close_idle();
        assert_eq!(sources.count(), 1);
    }

    #[test]
    fn no_file_of_another_project_stays_open() {
        let (first, second) = (Path::new("a.mp4"), Path::new("b.mp4"));
        let backend = UnreliableVideos::default();
        let mut sources = OpenVideoSources::new(IdleSourceLimits::COMPUTER);
        let project = project_of(&[(first, 0, 9), (second, 0, 9), (first, 0, 9), (second, 0, 9)]);
        read_frame(&mut sources, &backend, &project, 0);
        read_frame(&mut sources, &backend, &project, 10);
        assert_eq!(sources.count(), 2);

        // Its clips have the same numbers, and show other files.
        let other = Path::new("other.mp4");
        let project = project_of(&[(other, 0, 9), (other, 0, 9), (other, 0, 9), (other, 0, 9)]);
        read_frame(&mut sources, &backend, &project, 25);
        assert_eq!(sources.count(), 1);
    }
}

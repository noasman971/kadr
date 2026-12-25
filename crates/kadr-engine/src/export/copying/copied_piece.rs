//! Reading the pictures an export copies, with the time each one is shown at.

use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_media::compressed_video::{CompressedPicture, CompressedVideoSource};
use kadr_media::{MediaBackend, MediaError};

use super::plan::{CopiedPiece, CopiedVideo, CopyPlan};

/// Reads the pictures of the copied pieces of an export, one piece after the other.
pub(in super::super) struct PictureCopier<'export> {
    backend: &'export dyn MediaBackend,
    videos: &'export [CopiedVideo],
    frame_rate: FrameRate,
    /// The video of the last piece, kept for the next one.
    open: Option<(usize, Box<dyn CompressedVideoSource>)>,
}

impl<'export> PictureCopier<'export> {
    pub(in super::super) fn new(
        plan: &'export CopyPlan,
        backend: &'export dyn MediaBackend,
        frame_rate: FrameRate,
    ) -> Self {
        Self {
            backend,
            videos: &plan.videos,
            frame_rate,
            open: None,
        }
    }

    /// The pictures of `piece` in decoding order, with their times in the export.
    pub(in super::super) fn pictures_of<'copier>(
        &'copier mut self,
        piece: &'copier CopiedPiece,
    ) -> Result<CopiedPictures<'copier>, MediaError> {
        let video = &self.videos[piece.video];
        let source = match self.open.take() {
            Some((index, source)) if index == piece.video => source,
            _ => self
                .backend
                .open_compressed_video(&video.file_path, Some(video.described_size))
                .map_err(|obstacle| failure(video, &obstacle.to_string()))?,
        };
        let (_, source) = self.open.insert((piece.video, source));
        if source.stream() != &video.stream {
            return Err(failure(video, "the file has just changed"));
        }
        source.jump_to(piece.stretch.first_decoded)?;
        Ok(CopiedPictures {
            source: source.as_mut(),
            video,
            piece,
            frame_rate: self.frame_rate,
            place: Place::Before,
        })
    }
}

fn failure(video: &CopiedVideo, reason: &str) -> MediaError {
    MediaError::DecodingFailed {
        file_path: video.file_path.clone(),
        reason: format!("copying its pictures: {reason}"),
    }
}

/// The least time between the first two pictures of a piece: a file counts in units of
/// 11 µs at most.
const SHORTEST_TIME_ON_SCREEN: TimeSpan = TimeSpan::from_ticks(TICKS_PER_SECOND / 25_000);

/// Where the reading is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Before the first picture of the piece: a jump lands at it or earlier.
    Before,
    Inside,
    After,
}

/// The pictures of a piece, see [`PictureCopier::pictures_of`].
pub(in super::super) struct CopiedPictures<'copier> {
    source: &'copier mut dyn CompressedVideoSource,
    video: &'copier CopiedVideo,
    piece: &'copier CopiedPiece,
    frame_rate: FrameRate,
    place: Place,
}

impl CopiedPictures<'_> {
    fn next_picture(&mut self) -> Result<(CompressedPicture, Timestamp), MediaError> {
        let stretch = &self.piece.stretch;
        loop {
            let picture = self
                .source
                .next_picture()?
                .ok_or_else(|| failure(self.video, "some are missing"))?;
            if self.place == Place::Before {
                if picture.start != stretch.first_decoded || !picture.is_keyframe {
                    continue;
                }
                self.place = Place::Inside;
            }
            if picture.start == stretch.last_decoded {
                self.place = Place::After;
            }
            let start = self
                .start_in_export(picture.start)
                .filter(|_| picture.is_shown)
                .ok_or_else(|| failure(self.video, "one is not where it was"))?;
            return Ok((picture, start));
        }
    }

    /// When the picture shown at `moment` in its video is shown in the export: as long
    /// after the start of the clip as in the video, whatever the pace of its pictures. Those
    /// of a video as regular as the project's frames are all shown at the start of one.
    /// `None` outside the stretch.
    fn start_in_export(&self, moment: Timestamp) -> Option<Timestamp> {
        let CopiedPiece {
            frames,
            anchor,
            stretch,
            ..
        } = self.piece;
        if !(stretch.start..stretch.end).contains(&moment) {
            return None;
        }
        let start = anchor.time_in_export(moment, self.frame_rate);
        let earliest = self.earliest_start(frames.start);
        // The one on screen as the clip starts is shown then. Another may start so soon
        // after that a file could not tell their times apart.
        let earliest = if moment > anchor.moment {
            earliest + SHORTEST_TIME_ON_SCREEN
        } else {
            earliest
        };
        Some(start.max(earliest))
    }

    /// The first picture may start between two frames: a little before the first one that
    /// shows it, and after the encoded one that comes before, which must stay on screen.
    fn earliest_start(&self, first_frame: u64) -> Timestamp {
        let start_of = |frame| self.frame_rate.timestamp_of_frame(frame);
        if first_frame == self.piece.anchor.frame {
            return start_of(first_frame);
        }
        let (before, first) = (start_of(first_frame - 1), start_of(first_frame));
        Timestamp::from_ticks(before.ticks() + (first.ticks() - before.ticks()) / 4)
    }
}

impl Iterator for CopiedPictures<'_> {
    type Item = Result<(CompressedPicture, Timestamp), MediaError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.place == Place::After {
            return None;
        }
        let picture = self.next_picture();
        if picture.is_err() {
            self.place = Place::After;
        }
        Some(picture)
    }
}

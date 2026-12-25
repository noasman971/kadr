//! Reading the pictures an export copies, with the time each one is shown at.

use kadr_core::time::{FrameRate, Timestamp};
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

    /// When the picture shown at `moment` in its video is shown in the export: the stretch
    /// of the video covers its frames exactly, from the start of the first to the end of
    /// the last. The pictures of a video as regular as the project's frames are all shown
    /// at the start of one; those of a phone keep their own pace. `None` outside the
    /// stretch.
    fn start_in_export(&self, moment: Timestamp) -> Option<Timestamp> {
        let CopiedPiece {
            frames, stretch, ..
        } = self.piece;
        let elapsed = u128::from(moment.span_since(stretch.start)?.ticks());
        let length = u128::from(stretch.end.span_since(stretch.start)?.ticks());
        let start = self.frame_rate.timestamp_of_frame(frames.start);
        let end = self.frame_rate.timestamp_of_frame(frames.end);
        let length_in_export = u128::from(end.span_since(start)?.ticks());
        if elapsed >= length {
            return None;
        }
        let elapsed_in_export = (elapsed * length_in_export + length / 2) / length;
        let ticks = u128::from(start.ticks()) + elapsed_in_export;
        u64::try_from(ticks).ok().map(Timestamp::from_ticks)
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

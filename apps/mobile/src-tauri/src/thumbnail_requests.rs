//! The timeline's thumbnails and the home screen's covers, asked of the thumbnail
//! thread and waited for without holding a thread each: a timeline asks for tens
//! of them at once, and the threads for blocking work are also the ones that read
//! projects and mix the sound.

use std::path::PathBuf;

use kadr_app_backend::command_error::{CommandError, CommandResult};
use kadr_app_backend::media_workers::{PictureReply, ThumbnailUse, ThumbnailWorker};
use kadr_core::media_asset::PictureSize;
use kadr_core::time::Timestamp;
use tauri::async_runtime::{Receiver, channel};

/// A thumbnail or a cover asked of the thumbnail thread.
pub struct ThumbnailAsked {
    answer: Receiver<PictureReply>,
}

impl ThumbnailAsked {
    /// Asks `thumbnails` for the picture of `file_path` at `source_time`, within
    /// `maximum_size`. Its place in line, which `shown_in` decides, is taken when
    /// this returns.
    pub fn of(
        thumbnails: &ThumbnailWorker,
        shown_in: ThumbnailUse,
        file_path: PathBuf,
        source_time: Timestamp,
        maximum_size: PictureSize,
    ) -> Self {
        let (reply, answer) = channel(1);
        thumbnails.tell_thumbnail(
            shown_in,
            file_path,
            source_time,
            maximum_size,
            Box::new(move |picture| {
                // There is room for the one answer; the page may be gone.
                let _ = reply.try_send(picture);
            }),
        );
        Self { answer }
    }

    /// The encoded picture, once made.
    ///
    /// # Errors
    ///
    /// When it could not be made, was dropped before its turn
    /// (`ErrorCode::Superseded`), or the thread has stopped.
    pub async fn bytes(mut self) -> PictureReply {
        let answer: Option<CommandResult<Vec<u8>>> = self.answer.recv().await;
        answer.ok_or_else(|| CommandError::internal("the thumbnail thread did not answer"))?
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use kadr_app_backend::command_error::ErrorCode;
    use kadr_app_backend::media_workers::bounded_size;
    use kadr_engine::create_platform_media_backend;
    use kadr_engine::overview_cache::OverviewCache;
    use kadr_engine::proxies::ReadyProxies;
    use kadr_media::MediaBackend;

    use super::*;

    #[test]
    fn many_thumbnails_are_waited_for_at_once_and_each_is_answered() {
        let backend: Arc<dyn MediaBackend> = Arc::from(create_platform_media_backend().unwrap());
        let folder = tempfile::tempdir().unwrap();
        let overviews = OverviewCache::start(folder.path().join("overviews"), 1_000_000).unwrap();
        let worker = ThumbnailWorker::start_with_short_line(
            backend,
            Arc::new(ReadyProxies::new()),
            Arc::new(overviews),
            4,
        )
        .unwrap();
        // More than the threads the runtime has for blocking work (512).
        let asked: Vec<ThumbnailAsked> = (0..600)
            .map(|second| {
                ThumbnailAsked::of(
                    &worker,
                    ThumbnailUse::Timeline,
                    PathBuf::from("missing.mp4"),
                    Timestamp::from_whole_seconds(second),
                    bounded_size(64, 64, 64),
                )
            })
            .collect();
        let started = Instant::now();
        let codes: Vec<ErrorCode> = tauri::async_runtime::block_on(async {
            let mut codes = Vec::new();
            for picture in asked {
                codes.push(picture.bytes().await.unwrap_err().code);
            }
            codes
        });
        assert!(started.elapsed() < Duration::from_secs(20));
        // The last ones asked had their turn: their file is missing.
        assert!(
            codes[596..]
                .iter()
                .all(|code| *code == ErrorCode::PreviewFailed)
        );
        assert!(codes.contains(&ErrorCode::Superseded));
    }
}

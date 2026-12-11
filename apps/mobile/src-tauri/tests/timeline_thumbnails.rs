//! The touch timeline's thumbnails (decision record 0049): the open project's
//! video at a moment of its file, from the thumbnail thread the desktop shares,
//! in the bytes the front end receives. On the phone the same code runs with
//! MediaCodec.

// Test helpers unwrap: a failure should stop the test at once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use image::RgbaImage;
use kadr_app_backend::command_error::ErrorCode;
use kadr_app_backend::media_workers::{
    LARGEST_THUMBNAIL_SIDE_IN_PIXELS, ThumbnailWorker, bounded_size,
};
use kadr_core::ids::MediaAssetId;
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_engine::proxies::ReadyProxies;
use kadr_engine::{MediaBackend, create_platform_media_backend};
use kadr_media::VideoFrame;
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, read_frame_index_barcode, write_test_video,
};
use kadr_mobile_lib::app_folders::AppFolders;
use kadr_mobile_lib::editor::{create_project_from_video, media_file_path};

const FRAMES_PER_SECOND: u32 = 30;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

/// The picture in the bytes the front end receives: its size, then its RGBA rows.
fn picture_in(bytes: &[u8]) -> RgbaImage {
    let width = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    RgbaImage::from_raw(width, height, bytes[8..].to_vec()).unwrap()
}

#[test]
fn a_thumbnail_shows_its_moment_of_the_project_s_video_within_its_size() {
    let directory = tempfile::tempdir().unwrap();
    let folders = AppFolders::create(directory.path().join("app")).unwrap();
    let backend: Arc<dyn MediaBackend> = Arc::from(create_platform_media_backend().unwrap());
    let video = folders.media_folder().join("VID_0003.mp4");
    write_test_video(
        backend.as_ref(),
        &TestVideoDescription {
            output_path: video.clone(),
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
            frame_rate: FrameRate::new(FRAMES_PER_SECOND, 1).unwrap(),
            duration: TimeSpan::from_whole_seconds(3),
            audio_sample_rate_in_hertz: 48_000,
            sound: BeepPattern::every_second(
                1_000.0,
                0.5,
                TimeSpan::from_whole_seconds(3),
                TimeSpan::from_milliseconds(100),
            ),
        },
    )
    .unwrap();
    let open_project = create_project_from_video(
        backend.as_ref(),
        &video,
        folders.new_project_path_for(&video),
    )
    .unwrap();
    let project = open_project.snapshot();
    let media_id = project.media_assets()[0].id;
    let file_path = media_file_path(&project, media_id).unwrap();

    let worker =
        ThumbnailWorker::start(Arc::clone(&backend), Arc::new(ReadyProxies::new())).unwrap();
    // Full size, so the barcode stays readable; out of order on purpose.
    for frame_index in [45_u32, 0, 89] {
        let moment = Timestamp::from_ticks(
            u64::from(frame_index) * TICKS_PER_SECOND / u64::from(FRAMES_PER_SECOND),
        );
        let bytes = worker
            .request_thumbnail(
                file_path.clone(),
                moment,
                bounded_size(WIDTH, HEIGHT, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
            )
            .recv()
            .unwrap()
            .unwrap();
        let picture = picture_in(&bytes);
        assert_eq!(picture.dimensions(), (WIDTH, HEIGHT));
        assert_eq!(
            read_frame_index_barcode(&VideoFrame::Rgba(picture)),
            frame_index,
            "the thumbnail of frame {frame_index}"
        );
    }

    // A tile of the strip: the picture fits it, its proportions kept.
    let bytes = worker
        .request_thumbnail(
            file_path,
            Timestamp::from_ticks(0),
            bounded_size(160, 90, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
        )
        .recv()
        .unwrap()
        .unwrap();
    assert_eq!(picture_in(&bytes).dimensions(), (120, 90));
    drop(worker);

    // Another project's media number is refused, not read as this one's.
    assert_eq!(
        media_file_path(&project, MediaAssetId::from_raw(9_999))
            .unwrap_err()
            .code,
        ErrorCode::PreviewFailed
    );
}

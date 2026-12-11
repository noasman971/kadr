//! The sound the mobile editor plays (decision record 0049): the open project's
//! mix, asked a second at a time as playback does, is the cut edit's, its
//! pieces join exactly, and past the end it is silence. On the phone the same
//! code runs with MediaCodec.

// Test helpers unwrap: a failure should stop the test at once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kadr_app_backend::editing::{EditRequest, apply_edit_request};
use kadr_app_backend::playback_sound::{LONGEST_SOUND_REQUEST_IN_SAMPLES, PlaybackSound};
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_engine::{MediaBackend, create_platform_media_backend};
use kadr_media::AudioBuffer;
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, find_beep_starts, write_test_video,
};
use kadr_mobile_lib::app_folders::AppFolders;
use kadr_mobile_lib::editor::create_project_from_video;

const SAMPLE_RATE: u32 = 48_000;
const SECOND_OF_SAMPLES: u32 = SAMPLE_RATE;
const BEEP_HERTZ: f32 = 1_000.0;

/// The interleaved stereo samples of an answer.
fn samples_of(bytes: &[u8]) -> Vec<f32> {
    let (samples, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty(), "a partial sample");
    samples
        .iter()
        .map(|sample| f32::from_le_bytes(*sample))
        .collect()
}

#[test]
fn playback_hears_the_cut_edit_a_second_at_a_time() {
    let directory = tempfile::tempdir().unwrap();
    let folders = AppFolders::create(directory.path().join("app")).unwrap();
    let backend: Arc<dyn MediaBackend> = Arc::from(create_platform_media_backend().unwrap());
    // Beeps at 0.5 s, 1.95 s and 3.2 s of a 4 s video: the second one crosses
    // a second's boundary once the first second is cut.
    let video = folders.media_folder().join("VID_0002.mp4");
    write_test_video(
        backend.as_ref(),
        &TestVideoDescription {
            output_path: video.clone(),
            width_in_pixels: 160,
            height_in_pixels: 120,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: TimeSpan::from_whole_seconds(4),
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            sound: BeepPattern {
                frequency_in_hertz: BEEP_HERTZ,
                amplitude: 0.5,
                beep_starts: vec![
                    Timestamp::from_milliseconds(500),
                    Timestamp::from_milliseconds(1_950),
                    Timestamp::from_milliseconds(3_200),
                ],
                beep_length: TimeSpan::from_milliseconds(100),
            },
        },
    )
    .unwrap();
    let mut open_project = create_project_from_video(
        backend.as_ref(),
        &video,
        folders.new_project_path_for(&video),
    )
    .unwrap();
    // Cut the first second away, as the touch timeline does.
    let first_clip = open_project.view().tracks.last().unwrap().clips[0].id;
    for request in [
        EditRequest::SplitClips {
            clip_ids: Vec::new(),
            time_ticks: TICKS_PER_SECOND,
        },
        EditRequest::RemoveClips {
            clip_ids: vec![first_clip],
            close_gaps: true,
        },
    ] {
        open_project
            .edit(|session, adopts_format| apply_edit_request(session, adopts_format, &request))
            .unwrap();
    }
    let project = open_project.snapshot();
    assert_eq!(
        project.timeline().duration(),
        TimeSpan::from_whole_seconds(3)
    );

    // Four seconds, asked a second at a time: the edit's three, then silence.
    let sound = PlaybackSound::new();
    let mut pieces = Vec::new();
    for second in 0..4_u64 {
        let bytes = sound
            .mix_range(
                &project,
                backend.as_ref(),
                second * u64::from(SECOND_OF_SAMPLES),
                SECOND_OF_SAMPLES,
            )
            .unwrap();
        assert_eq!(bytes.len(), SECOND_OF_SAMPLES as usize * 2 * 4);
        pieces.extend(samples_of(&bytes));
    }
    let heard = AudioBuffer::from_interleaved_stereo(SAMPLE_RATE, pieces.clone());
    let beeps: Vec<i64> = find_beep_starts(&heard, BEEP_HERTZ)
        .into_iter()
        .map(|start| i64::try_from(start.ticks() * 1_000 / TICKS_PER_SECOND).unwrap())
        .collect();
    assert_eq!(beeps.len(), 2, "the cut beep is gone: {beeps:?} ms");
    for (found, expected) in beeps.iter().zip([950_i64, 2_200]) {
        assert!(
            (found - expected).abs() <= 10,
            "a beep at {found} ms, expected {expected} ms"
        );
    }
    let past_the_end = &pieces[3 * SECOND_OF_SAMPLES as usize * 2..];
    assert!(
        past_the_end.iter().all(|sample| *sample == 0.0),
        "past the end of the timeline is silence"
    );

    // The pieces join exactly: they are the same as the whole range at once.
    let whole = samples_of(
        &sound
            .mix_range(&project, backend.as_ref(), 0, 4 * SECOND_OF_SAMPLES)
            .unwrap(),
    );
    assert_eq!(whole, pieces);
}

#[test]
fn one_answer_is_at_most_thirty_seconds() {
    let directory = tempfile::tempdir().unwrap();
    let folders = AppFolders::create(directory.path().join("app")).unwrap();
    let backend: Arc<dyn MediaBackend> = Arc::from(create_platform_media_backend().unwrap());
    let video = folders.media_folder().join("VID_0003.mp4");
    write_test_video(
        backend.as_ref(),
        &TestVideoDescription {
            output_path: video.clone(),
            width_in_pixels: 160,
            height_in_pixels: 120,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: TimeSpan::from_whole_seconds(1),
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            sound: BeepPattern::continuous(BEEP_HERTZ, 0.5, TimeSpan::from_whole_seconds(1)),
        },
    )
    .unwrap();
    let open_project = create_project_from_video(
        backend.as_ref(),
        &video,
        folders.new_project_path_for(&video),
    )
    .unwrap();

    let bytes = PlaybackSound::new()
        .mix_range(&open_project.snapshot(), backend.as_ref(), 0, u32::MAX)
        .unwrap();

    assert_eq!(
        bytes.len(),
        LONGEST_SOUND_REQUEST_IN_SAMPLES as usize * 2 * 4
    );
}

//! Sounds found on the internet, once their file is on the device (decision
//! record 0156): placed at a moment of the timeline, and any sound ended with
//! the video.
//!
//! A piece of music usually lasts longer than the video it goes under, and the
//! timeline lasts as long as its longest track: a three-minute song under
//! twenty seconds of pictures would export three minutes, most of them black.

use kadr_core::commands::{AddClip, ClipEdge, CreatedObjectsExt, SetSoundFades, TrimClip};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::media_asset::MediaAssetDescription;
use kadr_core::project::Project;
use kadr_core::sound_fades::SoundFades;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;

use super::{EditOutcome, imported_media_id, missing_created_object, new_track_on_top};

/// Undo label of a found sound added to the project.
const ADD_FOUND_SOUND_UNDO_LABEL: &str = "addFoundSound";
/// Undo label of a sound ended with the video.
const FIT_SOUND_TO_VIDEO_UNDO_LABEL: &str = "fitSoundToVideo";
/// How long the sound takes to go silent when Kadr ends it with the video.
const ENDING_FADE: TimeSpan = TimeSpan::from_whole_seconds(1);
/// Music is ended with the video only when this much of it is left: with less,
/// the user is adding it after the last picture.
const SHORTEST_PICTURE_UNDER_MUSIC: TimeSpan = TimeSpan::from_whole_seconds(1);

/// Whether a sound added is ended with the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundSoundLength {
    /// Music: it ends with the last picture, fading out, when it would last
    /// longer. Its edge can be pulled out again.
    UntilTheVideoEnds,
    /// An effect: all of it.
    Whole,
}

/// Where a sound asked for at `asked_start` starts, now that its file is there.
///
/// It comes seconds or minutes after the tap, and the video may have been cut
/// meanwhile (`asked_in` is the project then, `project` the one now). A moment
/// inside the video then, and past its last picture now, no longer exists: the
/// sound starts with the video, rather than go on alone over black.
pub fn start_still_in_video(
    asked_in: &Project,
    project: &Project,
    asked_start: Timestamp,
) -> Timestamp {
    let was_in_video = asked_start < end_of_pictures(asked_in);
    if was_in_video && asked_start >= end_of_pictures(project) {
        Timestamp::ZERO
    } else {
        asked_start
    }
}

/// Puts the sound `description` at `start`, on the first audio track free there
/// (a new one when none is), as one undo step. A file already in the project
/// is not imported twice. The new clip is the created clip.
///
/// # Errors
///
/// The engine's refusal: a description without a duration, a file that is not a
/// sound.
pub fn add_found_sound(
    session: &mut EditSession,
    description: &MediaAssetDescription,
    length: FoundSoundLength,
    start: Timestamp,
) -> Result<EditOutcome, EditError> {
    let whole = description.duration.unwrap_or(TimeSpan::ZERO);
    let ending = match length {
        FoundSoundLength::UntilTheVideoEnds => time_left_in_video(session.project(), start)
            .filter(|left| *left >= SHORTEST_PICTURE_UNDER_MUSIC && *left < whole),
        FoundSoundLength::Whole => None,
    };
    let played = ending.unwrap_or(whole);
    session.transaction(ADD_FOUND_SOUND_UNDO_LABEL, |transaction| {
        let media_id = imported_media_id(transaction, description)?;
        let track_id = match free_audio_track(transaction.project(), start, played) {
            Some(track_id) => track_id,
            None => new_track_on_top(transaction, TrackKind::Audio)?,
        };
        let clip_id = transaction
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::ZERO + played,
                start,
            ))?
            .first_clip_id()
            .ok_or_else(missing_created_object)?;
        if ending.is_some() {
            transaction.execute(SetSoundFades::new(
                clip_id,
                SoundFades {
                    fade_out: ENDING_FADE,
                    ..SoundFades::default()
                },
            ))?;
        }
        Ok(EditOutcome {
            created_clip_ids: vec![clip_id],
            notices: Vec::new(),
        })
    })
}

/// Ends the sound `clip_id` with the last picture of the video, as one undo
/// step, with a fade-out unless it has one already. Changes nothing (and adds
/// no step) when the sound ends before, or starts after the last picture.
///
/// # Errors
///
/// When the clip does not exist.
pub fn fit_sound_to_video(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    let project = session.project();
    let (_, clip) = project.require_clip(clip_id)?;
    let fades = clip.sound_fades;
    let end = end_of_pictures(project);
    if clip.timeline_end() <= end || clip.timeline_start >= end {
        return Ok(EditOutcome::default());
    }
    session.transaction(FIT_SOUND_TO_VIDEO_UNDO_LABEL, |transaction| {
        transaction.execute(TrimClip::new(clip_id, ClipEdge::End, end))?;
        if fades.fade_out.is_zero() {
            transaction.execute(SetSoundFades::new(
                clip_id,
                SoundFades {
                    fade_out: ENDING_FADE,
                    ..fades
                },
            ))?;
        }
        Ok(EditOutcome::default())
    })
}

/// Where the last clip of the video tracks ends (a video, a picture, a title).
fn end_of_pictures(project: &Project) -> Timestamp {
    project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .map(kadr_core::timeline::Track::end)
        .max()
        .unwrap_or(Timestamp::ZERO)
}

/// How long the pictures go on after `start`, `None` when they are over.
fn time_left_in_video(project: &Project, start: Timestamp) -> Option<TimeSpan> {
    end_of_pictures(project).span_since(start)
}

/// The first audio track with nothing from `start` for `length`. A muted track
/// is not one: the sound just added would not be heard.
fn free_audio_track(project: &Project, start: Timestamp, length: TimeSpan) -> Option<TrackId> {
    let end = start + length;
    project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Audio && !track.is_muted)
        .find(|track| {
            track
                .clips()
                .iter()
                .all(|clip| clip.timeline_end() <= start || clip.timeline_start >= end)
        })
        .map(|track| track.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::{EditRequest, apply_edit_request};
    use kadr_core::commands::{AddTrack, SetTrackMuted, TrackPosition};
    use kadr_core::media_asset::{AudioFormat, MediaKind};
    use kadr_core::project::ProjectSettings;
    use std::path::PathBuf;

    fn sound(name: &str, seconds: u64) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/sounds/{name}.mp3")),
            display_name: name.to_string(),
            kind: MediaKind::Audio,
            duration: Some(TimeSpan::from_whole_seconds(seconds)),
            picture_size: None,
            frame_rate: None,
            audio_format: Some(AudioFormat {
                sample_rate_in_hertz: 44_100,
                channel_count: 2,
            }),
        }
    }

    /// A project with `seconds` of pictures (a title, which needs no file).
    fn session_with_pictures(seconds: u64) -> EditSession {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        if seconds > 0 {
            let picture = MediaAssetDescription {
                kind: MediaKind::Image,
                duration: None,
                picture_size: Some(kadr_core::media_asset::PictureSize {
                    width_in_pixels: 1920,
                    height_in_pixels: 1080,
                }),
                audio_format: None,
                ..sound("picture", 1)
            };
            session
                .transaction("test", |transaction| {
                    let track_id = new_track_on_top(transaction, TrackKind::Video)?;
                    let media_id = imported_media_id(transaction, &picture)?;
                    transaction.execute(AddClip::media(
                        track_id,
                        media_id,
                        Timestamp::ZERO,
                        Timestamp::from_whole_seconds(seconds),
                        Timestamp::ZERO,
                    ))
                })
                .unwrap();
        }
        session
    }

    fn add(
        session: &mut EditSession,
        description: &MediaAssetDescription,
        length: FoundSoundLength,
        start_in_seconds: u64,
    ) -> ClipId {
        let start = Timestamp::from_whole_seconds(start_in_seconds);
        let outcome = add_found_sound(session, description, length, start).unwrap();
        assert_eq!(outcome.created_clip_ids.len(), 1);
        outcome.created_clip_ids[0]
    }

    /// The track's number, then the clip's start, end and fade-out in seconds.
    fn place_of(session: &EditSession, clip_id: ClipId) -> (usize, f64, f64, f64) {
        let project = session.project();
        let (track, clip) = project.require_clip(clip_id).unwrap();
        (
            project.timeline().track_index(track.id).unwrap(),
            clip.timeline_start.as_seconds(),
            clip.timeline_end().as_seconds(),
            clip.sound_fades.fade_out.as_seconds(),
        )
    }

    use FoundSoundLength::{UntilTheVideoEnds, Whole};

    #[test]
    fn music_ends_with_the_video_in_one_undo_step() {
        let mut session = session_with_pictures(20);
        let before = session.project().clone();
        let music = add(&mut session, &sound("Night", 180), UntilTheVideoEnds, 5);
        assert_eq!(place_of(&session, music), (1, 5.0, 20.0, 1.0));
        assert_eq!(session.next_undo_label(), Some("addFoundSound"));
        session.undo().unwrap();
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn music_stays_whole_without_pictures_to_follow() {
        for (pictures, music_length, start) in [
            (0, 180, 0),   // No picture at all.
            (20, 180, 20), // After the last one.
            (20, 10, 5),   // Shorter than what is left.
            (20, 20, 0),   // Exactly as long.
        ] {
            let mut session = session_with_pictures(pictures);
            let music = sound("Night", music_length);
            let clip_id = add(&mut session, &music, UntilTheVideoEnds, start);
            let (_, _, end, fade) = place_of(&session, clip_id);
            #[allow(clippy::cast_precision_loss)]
            let expected_end = (start + music_length) as f64;
            assert_eq!((end, fade), (expected_end, 0.0), "{pictures} s of pictures");
        }
    }

    #[test]
    fn a_sound_starts_with_the_video_only_when_its_moment_was_cut_out() {
        let (long, short) = (session_with_pictures(20), session_with_pictures(5));
        for (asked, expected) in [
            (4, 4),   // Still there.
            (5, 0),   // The first moment without a picture now.
            (12, 0),  // Cut out.
            (20, 20), // After the last picture already when it was asked for.
        ] {
            let start = start_still_in_video(
                long.project(),
                short.project(),
                Timestamp::from_whole_seconds(asked),
            );
            assert_eq!(start, Timestamp::from_whole_seconds(expected), "{asked} s");
        }
    }

    #[test]
    fn an_effect_is_whole_even_past_the_last_picture() {
        let mut session = session_with_pictures(20);
        let effect = add(&mut session, &sound("Thunder", 8), Whole, 18);
        assert_eq!(place_of(&session, effect), (1, 18.0, 26.0, 0.0));
    }

    #[test]
    fn sounds_take_the_first_track_free_there() {
        let mut session = session_with_pictures(20);
        let first = add(&mut session, &sound("Rain", 5), Whole, 0);
        let after = add(&mut session, &sound("Door", 2), Whole, 5);
        let over = add(&mut session, &sound("Dog", 2), Whole, 4);
        let music = add(&mut session, &sound("Night", 180), UntilTheVideoEnds, 0);
        let track = |clip_id| place_of(&session, clip_id).0;
        assert_eq!((track(first), track(after)), (1, 1));
        assert_eq!((track(over), track(music)), (2, 3));
    }

    #[test]
    fn a_muted_track_is_not_free() {
        let mut session = session_with_pictures(20);
        session
            .transaction("test", |transaction| {
                let track_id = transaction
                    .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))?
                    .first_track_id()
                    .unwrap();
                transaction.execute(SetTrackMuted::new(track_id, true))
            })
            .unwrap();
        let effect = add(&mut session, &sound("Dog", 2), Whole, 0);
        assert_eq!(place_of(&session, effect).0, 2);
    }

    #[test]
    fn the_same_sound_twice_is_one_media() {
        let mut session = session_with_pictures(20);
        add(&mut session, &sound("Dog", 2), Whole, 0);
        add(&mut session, &sound("Dog", 2), Whole, 10);
        let sounds = session
            .project()
            .media_assets()
            .iter()
            .filter(|media| media.description.kind == MediaKind::Audio)
            .count();
        assert_eq!(sounds, 1);
    }

    #[test]
    fn a_sound_is_ended_with_the_video_on_demand() {
        let mut session = session_with_pictures(20);
        let clip_id = add(&mut session, &sound("Night", 180), Whole, 5);
        let request = EditRequest::FitSoundToVideo { clip_id };
        apply_edit_request(&mut session, &mut false, &request).unwrap();
        assert_eq!(place_of(&session, clip_id), (1, 5.0, 20.0, 1.0));
        assert_eq!(session.next_undo_label(), Some("fitSoundToVideo"));
        // Again: nothing to change, no step.
        let steps = session.project().clone();
        apply_edit_request(&mut session, &mut false, &request).unwrap();
        assert_eq!(session.project(), &steps);
        session.undo().unwrap();
        assert_eq!(place_of(&session, clip_id), (1, 5.0, 185.0, 0.0));
        assert_eq!(session.next_undo_label(), Some("addFoundSound"));
    }

    #[test]
    fn the_users_own_fade_is_kept_and_a_sound_after_the_video_left_alone() {
        let mut session = session_with_pictures(20);
        let clip_id = add(&mut session, &sound("Night", 180), Whole, 5);
        let own = SoundFades {
            fade_in: TimeSpan::from_whole_seconds(2),
            fade_out: TimeSpan::from_whole_seconds(4),
        };
        session
            .transaction("test", |transaction| {
                transaction.execute(SetSoundFades::new(clip_id, own))
            })
            .unwrap();
        fit_sound_to_video(&mut session, clip_id).unwrap();
        let fades = session
            .project()
            .require_clip(clip_id)
            .unwrap()
            .1
            .sound_fades;
        assert_eq!(fades, own);

        let after = add(&mut session, &sound("Dog", 2), Whole, 30);
        fit_sound_to_video(&mut session, after).unwrap();
        assert_eq!(session.next_undo_label(), Some("addFoundSound"));
    }
}

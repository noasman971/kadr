//! The parts of a project view worked out one clip at a time, searching the
//! whole timeline for each, as they were until decision record 0076. They say
//! what the single pass of `project_view.rs` must answer, on projects of every
//! shape.

use kadr_core::clip::Clip;
use kadr_core::cuts::{TransitionSelection, find_cuts, source_left_after_end};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::timeline::{Track, TrackKind};
use kadr_core::validation::reason_clip_takes_no_transition;

use crate::generated_projects::{ProjectShape, generated_project};
use crate::project_view::{
    ClipTransitionsView, LongestTransitionsView, ViewContext, build_project_view,
    tracks_in_display_order,
};

const LONGEST_TRANSITION: TimeSpan = TimeSpan::from_whole_seconds(5);
const PART_KEPT_BETWEEN_TRANSITIONS: TimeSpan = TimeSpan::from_milliseconds(100);

fn what_is_left(first: TimeSpan, second: TimeSpan) -> TimeSpan {
    first.checked_sub(second).unwrap_or(TimeSpan::ZERO)
}

fn is_main_track(project: &Project, track: &Track) -> bool {
    let tracks = project.timeline().tracks();
    let main_track = tracks.iter().find(|track| track.kind == TrackKind::Video);
    main_track.is_some_and(|main_track| main_track.id == track.id)
}

fn clip_touching_start<'track>(track: &'track Track, clip: &Clip) -> Option<&'track Clip> {
    let mut clips = track.clips().iter();
    clips.find(|other| other.id != clip.id && other.timeline_end() == clip.timeline_start)
}

fn clip_touching_end<'track>(track: &'track Track, clip: &Clip) -> Option<&'track Clip> {
    let mut clips = track.clips().iter();
    clips.find(|other| other.id != clip.id && other.timeline_start == clip.timeline_end())
}

fn entry_duration_of(clip: &Clip) -> TimeSpan {
    let entry = clip.entry_transition;
    entry.map_or(TimeSpan::ZERO, |entry| entry.duration)
}

fn room_for_entry(track: &Track, clip: &Clip) -> TimeSpan {
    let own_exit = if clip_touching_end(track, clip).is_some() {
        TimeSpan::ZERO
    } else {
        let exit = clip.exit_transition;
        exit.map_or(TimeSpan::ZERO, |exit| exit.duration)
    };
    let kept = if clip.lent_to_transition.is_zero() {
        TimeSpan::ZERO
    } else {
        PART_KEPT_BETWEEN_TRANSITIONS
    };
    what_is_left(clip.timeline_duration(), own_exit + kept)
}

/// The clip before a cut once it has taken back what it lent, and the earliest
/// moment it can end at.
fn whole_clip_and_earliest_end(project: &Project, track: &Track, clip: &Clip) -> (Clip, Timestamp) {
    let lends = is_main_track(project, track);
    let taken_back = if lends {
        source_left_after_end(project, clip).map_or(clip.lent_to_transition, |left| {
            clip.lent_to_transition.min(left)
        })
    } else {
        TimeSpan::ZERO
    };
    let whole_clip = clip
        .with_end_moved_to(clip.timeline_end() + taken_back)
        .unwrap_or_else(|_| clip.clone());
    let whole_end = whole_clip.timeline_end();
    if !lends {
        return (whole_clip, whole_end);
    }
    let kept_until = clip.timeline_start + entry_duration_of(clip) + PART_KEPT_BETWEEN_TRANSITIONS;
    let frame_rate = project.settings().frame_rate;
    let earliest_end = frame_rate.frame_start_at_or_after(kept_until);
    (whole_clip, earliest_end.min(whole_end))
}

fn longest_entry(project: &Project, track: &Track, clip: &Clip) -> TimeSpan {
    if reason_clip_takes_no_transition(project, track, clip).is_some() {
        return TimeSpan::ZERO;
    }
    let room = room_for_entry(track, clip).min(LONGEST_TRANSITION);
    let Some(clip_before) = clip_touching_start(track, clip) else {
        return room;
    };
    let (whole_clip, earliest_end) = whole_clip_and_earliest_end(project, track, clip_before);
    whole_clip
        .with_end_moved_to(earliest_end)
        .map_or(Some(TimeSpan::ZERO), |ended| {
            source_left_after_end(project, &ended)
        })
        .map_or(room, |pictures| room.min(pictures))
}

fn longest_transitions(project: &Project, track: &Track, clip: &Clip) -> LongestTransitionsView {
    let takes_none = |clip: &Clip| reason_clip_takes_no_transition(project, track, clip).is_some();
    let at_end = match clip_touching_end(track, clip) {
        Some(next_clip) if !takes_none(next_clip) => longest_entry(project, track, next_clip),
        _ if takes_none(clip) => TimeSpan::ZERO,
        _ => {
            what_is_left(clip.timeline_duration(), entry_duration_of(clip)).min(LONGEST_TRANSITION)
        }
    };
    LongestTransitionsView {
        start: longest_entry(project, track, clip).ticks(),
        end: at_end.ticks(),
    }
}

/// What the view of `clip` must say of its transitions; the transitions
/// themselves are the clip's own, taken from `view`.
fn transitions_of(
    project: &Project,
    track: &Track,
    clip: &Clip,
    view: &ClipTransitionsView,
) -> ClipTransitionsView {
    let cuts = find_cuts(project, &TransitionSelection::WholeTimeline).unwrap();
    let cut_before = cuts.iter().find(|cut| cut.clip_after_id == clip.id);
    let previous_clip = cut_before
        .and_then(|cut| project.require_clip(cut.clip_before_id?).ok())
        .map(|(_, previous_clip)| previous_clip);
    ClipTransitionsView {
        can_have_transitions: reason_clip_takes_no_transition(project, track, clip).is_none(),
        entry: view.entry,
        exit: view.exit,
        previous_clip_id: previous_clip.map(|previous| previous.id),
        next_clip_id: cuts
            .iter()
            .find(|cut| cut.clip_before_id == Some(clip.id) && cut.takes_transition())
            .map(|cut| cut.clip_after_id),
        held_frame_ticks: cut_before.map_or(0, |cut| cut.held_frame_duration(project).ticks()),
        handle_ticks: cut_before
            .and_then(|cut| cut.source_left_after_cut)
            .map(TimeSpan::ticks),
        borrowed_ticks: previous_clip.map_or(0, |previous| previous.lent_to_transition.ticks()),
        longest_transition_ticks: longest_transitions(project, track, clip),
    }
}

/// Compares every clip and media file of the project's view.
fn check_view_of(project: &Project) {
    let context = ViewContext {
        opening_identity: 1,
        revision: 1,
        file_path: std::path::Path::new("generated.kadr"),
        save_failure: None,
        adopts_first_video_format: false,
        undo_label: None,
        redo_label: None,
        files: &crate::known_files::KnownFiles::default(),
    };
    let view = build_project_view(project, &context);
    for (media, asset) in view.media.iter().zip(project.media_assets()) {
        let clip_ids = project.clips_using_media_asset(asset.id);
        assert_eq!((media.id, media.use_count), (asset.id, clip_ids.len()));
    }
    let tracks = tracks_in_display_order(project);
    assert_eq!(view.tracks.len(), tracks.len());
    for (track_view, track) in view.tracks.iter().zip(tracks) {
        assert_eq!(track_view.clips.len(), track.clips().len());
        for (clip_view, clip) in track_view.clips.iter().zip(track.clips()) {
            assert_eq!(clip_view.id, clip.id);
            let expected = transitions_of(project, track, clip, &clip_view.transitions);
            assert_eq!(clip_view.transitions, expected, "clip {}", clip.id);
        }
    }
}

#[test]
fn one_pass_answers_what_a_search_for_each_clip_did() {
    for seed in 1..=12 {
        check_view_of(&generated_project(&ProjectShape {
            clip_count: 40 + 10 * seed as usize,
            cue_count: 15,
            blurred_minutes: usize::from(seed % 4 == 0),
            seed,
        }));
    }
}

#[test]
fn the_generated_projects_hold_every_case() {
    let project = generated_project(&ProjectShape {
        clip_count: 160,
        cue_count: 10,
        blurred_minutes: 1,
        seed: 3,
    });
    let clips: Vec<&Clip> = project
        .timeline()
        .all_clips()
        .map(|(_, clip)| clip)
        .collect();
    let has = |is_case: &dyn Fn(&Clip) -> bool| clips.iter().any(|clip| is_case(clip));
    assert!(has(&|clip| !clip.lent_to_transition.is_zero()));
    assert!(has(&|clip| clip.entry_transition.is_some()));
    assert!(has(&|clip| clip.exit_transition.is_some()));
    assert!(has(&|clip| !clip.effects.is_empty()));
    let cuts = find_cuts(&project, &TransitionSelection::WholeTimeline).unwrap();
    assert!(cuts.iter().any(|cut| cut.clip_before_id.is_some()));
    assert!(
        cuts.iter()
            .any(|cut| !cut.held_frame_duration(&project).is_zero())
    );
    assert!(cuts.iter().any(|cut| !cut.takes_transition()));
}

//! Transitions from the inspector: the one at a clip edge (at a cut, the cut's
//! own), and the same transition at every cut at once (decision records 0050
//! and 0058). Each function is one undo step.
//!
//! "The transition at the end of a clip" is, at a cut, the entry of the clip
//! after it ([`edge_holding_transition`]): whichever of the two clips is
//! selected, the inspector shows and changes the same transition. A change names
//! only what changes ([`TransitionChanges`]); the rest is read from the project
//! when it is applied.
//!
//! A transition shows the clip touching it past its cut: a blurred clip may
//! then show frames its blur never analysed. Each change says so at once
//! ([`EditNotice::BlurFramesNeverAnalysedShown`]), as Claude's tools do.

use kadr_core::commands::{ClipEdge, RemoveTransitions, SetClipTransition, SetTransitionsAtCuts};
use kadr_core::cuts::{TransitionSelection, edge_holding_transition, find_cuts};
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_core::transition::{Transition, TransitionDirection, TransitionKind, TransitionStyle};
use kadr_engine::FramesNeverAnalysedByBlur;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{BlurOfClip, EditNotice, EditOutcome};

/// How long a new transition lasts.
pub const NEW_TRANSITION_DURATION: TimeSpan = TimeSpan::from_milliseconds(500);

/// One edge of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeChoice {
    /// The clip's first moments.
    Start,
    /// The clip's last moments.
    End,
}

impl From<EdgeChoice> for ClipEdge {
    fn from(edge: EdgeChoice) -> Self {
        match edge {
            EdgeChoice::Start => ClipEdge::Start,
            EdgeChoice::End => ClipEdge::End,
        }
    }
}

/// A kind of transition, named in requests and views in camelCase
/// (`"whipPan"`): the kinds of [`TransitionKind`], with no list of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionKindChoice(pub TransitionKind);

/// Which way a transition goes, named like [`TransitionKindChoice`]
/// (`"left"`, `"in"`, `"horizontal"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionDirectionChoice(pub TransitionDirection);

/// `whip_pan` as `whipPan`.
fn camel_case_of(snake_case_name: &str) -> String {
    let mut name = String::with_capacity(snake_case_name.len());
    let mut starts_a_word = false;
    for character in snake_case_name.chars() {
        if character == '_' {
            starts_a_word = true;
        } else if starts_a_word {
            name.push(character.to_ascii_uppercase());
            starts_a_word = false;
        } else {
            name.push(character);
        }
    }
    name
}

impl Serialize for TransitionKindChoice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&camel_case_of(self.0.name()))
    }
}

impl<'de> Deserialize<'de> for TransitionKindChoice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        TransitionKind::ALL
            .iter()
            .find(|kind| camel_case_of(kind.name()) == name)
            .map(|&kind| Self(kind))
            .ok_or_else(|| D::Error::custom(format!("unknown kind of transition `{name}`")))
    }
}

impl Serialize for TransitionDirectionChoice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&camel_case_of(self.0.name()))
    }
}

impl<'de> Deserialize<'de> for TransitionDirectionChoice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        TransitionDirection::ALL
            .iter()
            .find(|direction| camel_case_of(direction.name()) == name)
            .map(|&direction| Self(direction))
            .ok_or_else(|| D::Error::custom(format!("unknown transition direction `{name}`")))
    }
}

/// A transition as the interface shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionView {
    /// What the pictures do.
    pub kind: TransitionKindChoice,
    /// Its direction; `None` for a kind that has none.
    pub direction: Option<TransitionDirectionChoice>,
    /// How long it lasts.
    pub duration_ticks: u64,
}

impl TransitionView {
    /// The view of `transition`.
    pub fn of(transition: Transition) -> Self {
        Self {
            kind: TransitionKindChoice(transition.style.kind()),
            direction: transition.style.direction().map(TransitionDirectionChoice),
            duration_ticks: transition.duration.ticks(),
        }
    }
}

/// The settings of a transition that change; the others keep the value they
/// have in the project when the change is applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransitionChanges {
    /// What the pictures do.
    pub kind: Option<TransitionKindChoice>,
    /// Which way.
    pub direction: Option<TransitionDirectionChoice>,
    /// How long it lasts.
    pub duration_ticks: Option<u64>,
}

impl TransitionChanges {
    /// `current` (or a new half-second fade) with these changes. A direction
    /// that does not fit the kind (a zoom "left") gives the kind's default one.
    pub(super) fn applied_to(self, current: Option<Transition>) -> Transition {
        let current = current.unwrap_or(Transition {
            style: TransitionStyle::Fade,
            duration: NEW_TRANSITION_DURATION,
        });
        let kind = self.kind.map_or(current.style.kind(), |choice| choice.0);
        let direction = self
            .direction
            .map(|choice| choice.0)
            .or(current.style.direction());
        Transition {
            style: TransitionStyle::of_kind(kind, direction),
            duration: self
                .duration_ticks
                .map_or(current.duration, TimeSpan::from_ticks),
        }
    }
}

/// Where the transition put at every cut comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TransitionSource {
    /// The transition at one edge of a clip, as the project has it when the
    /// request is applied.
    Edge {
        /// The clip.
        clip_id: ClipId,
        /// Its start or its end.
        edge: EdgeChoice,
    },
    /// A transition chosen in the interface.
    Chosen {
        /// What the pictures do.
        kind: TransitionKindChoice,
        /// Which way (the kind's default when `None`).
        direction: Option<TransitionDirectionChoice>,
        /// How long it lasts.
        duration_ticks: u64,
    },
}

impl TransitionSource {
    /// The transition, read from `project` for an edge.
    pub(super) fn transition_in(
        self,
        project: &Project,
        selection: &TransitionSelection,
    ) -> Result<Transition, EditError> {
        match self {
            TransitionSource::Edge { clip_id, edge } => {
                let (_, _, transition) = transition_at_edge(project, clip_id, edge.into())?;
                transition.ok_or_else(|| EditError::NoPlaceForTransition {
                    selection: selection.to_string(),
                    reason: format!(
                        "the {} of clip {clip_id} has no transition to copy",
                        ClipEdge::from(edge).display_name()
                    ),
                })
            }
            TransitionSource::Chosen {
                kind,
                direction,
                duration_ticks,
            } => Ok(TransitionChanges {
                kind: Some(kind),
                direction,
                duration_ticks: Some(duration_ticks),
            }
            .applied_to(None)),
        }
    }
}

/// The part of the timeline an "everywhere" action covers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TransitionScope {
    /// Every video track.
    WholeTimeline,
    /// One track.
    Track {
        /// The track.
        track_id: TrackId,
    },
    /// Some clips (the selection).
    Clips {
        /// The clips.
        clip_ids: Vec<ClipId>,
    },
}

impl TransitionScope {
    fn selection(&self) -> TransitionSelection {
        match self {
            TransitionScope::WholeTimeline => TransitionSelection::WholeTimeline,
            TransitionScope::Track { track_id } => TransitionSelection::Tracks(vec![*track_id]),
            TransitionScope::Clips { clip_ids } => TransitionSelection::Clips(clip_ids.clone()),
        }
    }
}

/// The transition at `edge` of a clip in `project`, wherever it is stored.
pub(super) fn transition_at_edge(
    project: &Project,
    clip_id: ClipId,
    edge: ClipEdge,
) -> Result<(ClipId, ClipEdge, Option<Transition>), EditError> {
    let (holder_id, holder_edge) = edge_holding_transition(project, clip_id, edge)?;
    let (_, holder) = project.require_clip(holder_id)?;
    let transition = match holder_edge {
        ClipEdge::Start => holder.entry_transition,
        ClipEdge::End => holder.exit_transition,
    };
    Ok((holder_id, holder_edge, transition))
}

/// Sets `transition` at an edge already resolved by [`edge_holding_transition`]:
/// a start also clears the exit of the clip before it, so a cut has one transition.
pub(super) fn set_transition_at(
    transaction: &mut Transaction<'_>,
    holder_id: ClipId,
    holder_edge: ClipEdge,
    transition: Transition,
) -> Result<(), EditError> {
    match holder_edge {
        ClipEdge::Start => transaction.execute(SetTransitionsAtCuts::new(
            TransitionSelection::ClipStarts(vec![holder_id]),
            transition,
        ))?,
        ClipEdge::End => transaction.execute(SetClipTransition::new(
            holder_id,
            ClipEdge::End,
            Some(transition),
        ))?,
    };
    Ok(())
}

/// The notice naming the tracked blurs of `project` that show more frames
/// they never analysed than `before` (taken at the start of the change).
pub(super) fn frames_never_analysed_notice(
    before: &FramesNeverAnalysedByBlur,
    project: &Project,
) -> Option<EditNotice> {
    let blurs: Vec<BlurOfClip> = before
        .blurs_showing_more_in(project)
        .into_iter()
        .map(|(clip_id, effect_id)| BlurOfClip { clip_id, effect_id })
        .collect();
    (!blurs.is_empty()).then_some(EditNotice::BlurFramesNeverAnalysedShown { blurs })
}

/// The outcome of a change with no notice of its own.
pub(super) fn outcome_of_change(
    before: &FramesNeverAnalysedByBlur,
    project: &Project,
) -> EditOutcome {
    EditOutcome {
        notices: frames_never_analysed_notice(before, project)
            .into_iter()
            .collect(),
        ..EditOutcome::default()
    }
}

/// Sets or changes the transition at one edge of a clip (at a cut, the cut's).
///
/// # Errors
///
/// When the clip does not exist or takes no transition (a text, a sound).
pub fn set_edge_transition(
    session: &mut EditSession,
    clip_id: ClipId,
    edge: EdgeChoice,
    changes: TransitionChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("setTransition", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let (holder_id, holder_edge, current) =
            transition_at_edge(transaction.project(), clip_id, edge.into())?;
        set_transition_at(
            transaction,
            holder_id,
            holder_edge,
            changes.applied_to(current),
        )?;
        Ok(outcome_of_change(
            &never_analysed_before,
            transaction.project(),
        ))
    })
}

/// Removes the transition at one edge of a clip (at a cut, the cut's).
///
/// # Errors
///
/// When the clip does not exist or has no transition there.
pub fn remove_edge_transition(
    session: &mut EditSession,
    clip_id: ClipId,
    edge: EdgeChoice,
) -> Result<EditOutcome, EditError> {
    session.transaction("removeTransition", |transaction| {
        // A clip shorter than its two transitions draws them shortened:
        // removing one can draw the other longer.
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let (holder_id, holder_edge, _) =
            transition_at_edge(transaction.project(), clip_id, edge.into())?;
        match holder_edge {
            ClipEdge::Start => transaction.execute(RemoveTransitions::new(
                TransitionSelection::ClipStarts(vec![holder_id]),
            ))?,
            ClipEdge::End => {
                transaction.execute(SetClipTransition::new(holder_id, ClipEdge::End, None))?
            }
        };
        Ok(outcome_of_change(
            &never_analysed_before,
            transaction.project(),
        ))
    })
}

/// Puts a transition at every cut of `scope`: one chosen in the interface, or
/// the one at a clip edge, read from the project when the change is applied.
///
/// # Errors
///
/// When that edge has no transition, or the scope has no cut taking one.
pub fn apply_transition_to_cuts(
    session: &mut EditSession,
    source: TransitionSource,
    scope: &TransitionScope,
) -> Result<EditOutcome, EditError> {
    let selection = scope.selection();
    session.transaction("applyTransitionToCuts", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let transition = source.transition_in(transaction.project(), &selection)?;
        transaction.execute(SetTransitionsAtCuts::new(selection.clone(), transition))?;
        let project = transaction.project();
        let cuts = find_cuts(project, &selection)?;
        let changed: Vec<_> = cuts.iter().filter(|cut| cut.takes_transition()).collect();
        let held_frame_cut_count = changed
            .iter()
            .filter(|cut| !cut.held_frame_duration(project).is_zero())
            .count();
        let mut notices = vec![EditNotice::TransitionsApplied {
            cut_count: changed.len(),
            held_frame_cut_count,
            skipped_cut_count: 0,
        }];
        notices.extend(frames_never_analysed_notice(
            &never_analysed_before,
            project,
        ));
        Ok(EditOutcome {
            notices,
            ..EditOutcome::default()
        })
    })
}

/// Removes every transition of `scope`.
///
/// # Errors
///
/// When there is none.
pub fn remove_transitions(
    session: &mut EditSession,
    scope: &TransitionScope,
) -> Result<EditOutcome, EditError> {
    session.transaction("removeTransitions", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        transaction.execute(RemoveTransitions::new(scope.selection()))?;
        Ok(outcome_of_change(
            &never_analysed_before,
            transaction.project(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, Timestamp};
    use kadr_core::timeline::TrackKind;
    use kadr_core::transition::{SlideDirection, ZoomDirection};
    use std::path::PathBuf;

    /// Three 2-second clips of a 4-second video touching at 2 s and 4 s; the
    /// second one ends with the file.
    fn three_clips() -> (EditSession, TrackId, [ClipId; 3]) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("C:/videos/a.mp4"),
                display_name: "a.mp4".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(4)),
                picture_size: Some(PictureSize {
                    width_in_pixels: 1920,
                    height_in_pixels: 1080,
                }),
                frame_rate: Some(FrameRate::FPS_25),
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
        let mut add = |source_start: u64, timeline_start: u64| {
            session
                .execute(AddClip::media(
                    track_id,
                    media_id,
                    Timestamp::from_whole_seconds(source_start),
                    Timestamp::from_whole_seconds(source_start + 2),
                    Timestamp::from_whole_seconds(timeline_start),
                ))
                .unwrap()
                .first_clip_id()
                .unwrap()
        };
        let clips = [add(0, 0), add(2, 2), add(0, 4)];
        (session, track_id, clips)
    }

    fn entry_of(session: &EditSession, clip_id: ClipId) -> Option<Transition> {
        session
            .project()
            .require_clip(clip_id)
            .unwrap()
            .1
            .entry_transition
    }

    fn exit_of(session: &EditSession, clip_id: ClipId) -> Option<Transition> {
        session
            .project()
            .require_clip(clip_id)
            .unwrap()
            .1
            .exit_transition
    }

    #[test]
    fn the_end_of_a_clip_at_a_cut_changes_the_next_clip_start() {
        let (mut session, _, [first, second, third]) = three_clips();
        set_edge_transition(
            &mut session,
            first,
            EdgeChoice::End,
            TransitionChanges::default(),
        )
        .unwrap();
        let fade = Transition {
            style: TransitionStyle::Fade,
            duration: NEW_TRANSITION_DURATION,
        };
        assert_eq!(entry_of(&session, second), Some(fade));
        assert_eq!(exit_of(&session, first), None);

        // Only the duration changes: the kind stays.
        set_edge_transition(
            &mut session,
            second,
            EdgeChoice::Start,
            TransitionChanges {
                duration_ticks: Some(TimeSpan::from_whole_seconds(1).ticks()),
                ..TransitionChanges::default()
            },
        )
        .unwrap();
        assert_eq!(
            entry_of(&session, second),
            Some(Transition {
                duration: TimeSpan::from_whole_seconds(1),
                ..fade
            })
        );

        // The last clip's end has nothing after it: its own exit.
        set_edge_transition(
            &mut session,
            third,
            EdgeChoice::End,
            TransitionChanges {
                kind: Some(TransitionKindChoice(TransitionKind::Zoom)),
                ..TransitionChanges::default()
            },
        )
        .unwrap();
        assert_eq!(
            exit_of(&session, third).map(|transition| transition.style),
            Some(TransitionStyle::Zoom {
                direction: ZoomDirection::In
            })
        );

        remove_edge_transition(&mut session, first, EdgeChoice::End).unwrap();
        assert_eq!(entry_of(&session, second), None);
        remove_edge_transition(&mut session, third, EdgeChoice::End).unwrap();
        assert_eq!(exit_of(&session, third), None);
    }

    /// `transitions.ts` lists the styles by category for both apps' front ends.
    #[test]
    fn the_front_ends_list_the_same_styles_and_directions() {
        let listed = include_str!("../../../../apps/desktop/src/lib/transitions/transitions.ts");
        let start = listed.find("const STYLES").expect("the list of styles");
        let end = start + listed[start..].find("\n};").expect("its end");
        let mut found = Vec::new();
        for line in listed[start..end].lines() {
            let Some((name, directions)) = line.trim().trim_end_matches(',').split_once(": ")
            else {
                continue;
            };
            let directions: &[&str] = match directions {
                "NO_DIRECTION" => &[],
                "FOUR_WAYS" => &["left", "right", "up", "down"],
                "IN_OR_OUT" => &["in", "out"],
                "TWO_AXES" => &["horizontal", "vertical"],
                _ => continue,
            };
            found.push((name.to_string(), directions.to_vec()));
        }
        found.sort();
        let mut expected: Vec<(String, Vec<&str>)> = TransitionKind::ALL
            .iter()
            .map(|&kind| {
                let name = serde_json::to_value(TransitionKindChoice(kind)).unwrap();
                let directions = kind.directions().iter().map(|one| one.name()).collect();
                (name.as_str().unwrap().to_string(), directions)
            })
            .collect();
        expected.sort();
        assert_eq!(found, expected);
    }

    #[test]
    fn every_style_is_named_in_camel_case_and_read_back() {
        for style in TransitionStyle::all() {
            let view = TransitionView::of(Transition {
                style,
                duration: NEW_TRANSITION_DURATION,
            });
            let changes: TransitionChanges = serde_json::from_value(serde_json::json!({
                "kind": view.kind,
                "direction": view.direction,
            }))
            .unwrap();
            assert_eq!(changes.applied_to(None).style, style);
        }
        let whip_pan = TransitionView::of(Transition {
            style: TransitionStyle::WhipPan {
                direction: SlideDirection::Up,
            },
            duration: NEW_TRANSITION_DURATION,
        });
        let json = serde_json::to_value(whip_pan).unwrap();
        assert_eq!(json["kind"], "whipPan");
        assert_eq!(json["direction"], "up");
        assert!(
            serde_json::from_value::<TransitionChanges>(serde_json::json!({ "kind": "whip_pan" }))
                .is_err()
        );
    }

    #[test]
    fn a_kind_change_keeps_a_direction_only_when_it_fits() {
        let slide_up = TransitionChanges {
            kind: Some(TransitionKindChoice(TransitionKind::Slide)),
            direction: Some(TransitionDirectionChoice(TransitionDirection::Up)),
            duration_ticks: None,
        }
        .applied_to(None);
        assert_eq!(
            slide_up.style,
            TransitionStyle::Slide {
                direction: SlideDirection::Up
            }
        );
        let zoom = TransitionChanges {
            kind: Some(TransitionKindChoice(TransitionKind::Zoom)),
            ..TransitionChanges::default()
        }
        .applied_to(Some(slide_up));
        assert_eq!(
            zoom.style,
            TransitionStyle::Zoom {
                direction: ZoomDirection::In
            }
        );
        assert_eq!(zoom.duration, NEW_TRANSITION_DURATION);
    }

    #[test]
    fn a_transition_is_copied_to_every_cut_and_removed_in_one_step_each() {
        let (mut session, track_id, [first, second, third]) = three_clips();
        set_edge_transition(
            &mut session,
            second,
            EdgeChoice::Start,
            TransitionChanges {
                kind: Some(TransitionKindChoice(TransitionKind::Slide)),
                ..TransitionChanges::default()
            },
        )
        .unwrap();
        let outcome = apply_transition_to_cuts(
            &mut session,
            TransitionSource::Edge {
                clip_id: second,
                edge: EdgeChoice::Start,
            },
            &TransitionScope::WholeTimeline,
        )
        .unwrap();
        // The second clip ends with its file: its last frame is held under the
        // third one's entry.
        assert_eq!(
            outcome.notices,
            vec![EditNotice::TransitionsApplied {
                cut_count: 2,
                held_frame_cut_count: 1,
                skipped_cut_count: 0,
            }]
        );
        assert_eq!(entry_of(&session, third), entry_of(&session, second));
        assert_eq!(entry_of(&session, first), None);

        remove_transitions(&mut session, &TransitionScope::Track { track_id }).unwrap();
        assert_eq!(entry_of(&session, second), None);
        assert_eq!(entry_of(&session, third), None);
        session.undo().unwrap();
        assert!(entry_of(&session, third).is_some());
        session.undo().unwrap();
        assert_eq!(entry_of(&session, third), None);
        assert!(entry_of(&session, second).is_some());
    }

    /// Blurs `clip_id`, analysed on the frames it shows (the first two seconds
    /// of the file at 25 fps), and returns the blur.
    fn blur_analysed_on_its_frames(
        session: &mut EditSession,
        clip_id: ClipId,
    ) -> kadr_core::ids::EffectId {
        use kadr_core::commands::AddEffect;
        use kadr_core::effect::{
            EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
            TrackingConfidence,
        };
        let sample_at = |frame_index: u64| RegionSample {
            source_time: FrameRate::FPS_25.timestamp_of_frame(frame_index),
            region: PixelRegion {
                left_in_pixels: 800.0,
                top_in_pixels: 300.0,
                width_in_pixels: 200.0,
                height_in_pixels: 250.0,
            },
            confidence: TrackingConfidence::Confident,
            origin: RegionSampleOrigin::Tracker,
        };
        let blur = TrackedBlur {
            region_samples: vec![sample_at(0), sample_at(49)].into(),
            ..TrackedBlur::with_default_style()
        };
        session
            .execute(AddEffect::new(clip_id, EffectKind::TrackedBlur(blur)))
            .unwrap()
            .first_effect_id()
            .unwrap()
    }

    #[test]
    fn a_transition_showing_frames_a_blur_never_analysed_says_so() {
        let (mut session, track_id, [first, ..]) = three_clips();
        let effect_id = blur_analysed_on_its_frames(&mut session, first);
        let blur_shows_frames_never_analysed = EditNotice::BlurFramesNeverAnalysedShown {
            blurs: vec![BlurOfClip {
                clip_id: first,
                effect_id,
            }],
        };
        // As the front end reads it (`EditNotice` in `types.ts`).
        assert_eq!(
            serde_json::to_value(&blur_shows_frames_never_analysed).unwrap(),
            serde_json::json!({
                "type": "blurFramesNeverAnalysedShown",
                "blurs": [{ "clipId": first.raw(), "effectId": effect_id.raw() }]
            })
        );

        // A fade into the second clip shows the first one past its cut, on
        // frames its blur never analysed.
        let fade_at_the_first_cut = |session: &mut EditSession| {
            set_edge_transition(
                session,
                first,
                EdgeChoice::End,
                TransitionChanges::default(),
            )
            .unwrap()
        };
        assert_eq!(
            fade_at_the_first_cut(&mut session).notices,
            vec![blur_shows_frames_never_analysed.clone()]
        );
        // The same fade again shows no more of them: nothing to say.
        assert_eq!(fade_at_the_first_cut(&mut session).notices, vec![]);

        // A longer one at every cut shows more, said with the cuts.
        let outcome = apply_transition_to_cuts(
            &mut session,
            TransitionSource::Chosen {
                kind: TransitionKindChoice(TransitionKind::Fade),
                direction: None,
                duration_ticks: TimeSpan::from_whole_seconds(1).ticks(),
            },
            &TransitionScope::WholeTimeline,
        )
        .unwrap();
        assert!(
            outcome.notices.contains(&blur_shows_frames_never_analysed),
            "{:?}",
            outcome.notices
        );

        // Removed, they show none.
        let outcome =
            remove_transitions(&mut session, &TransitionScope::Track { track_id }).unwrap();
        assert_eq!(outcome.notices, vec![]);
    }

    #[test]
    fn copying_from_an_edge_without_a_transition_is_refused() {
        let (mut session, _, [first, ..]) = three_clips();
        let error = apply_transition_to_cuts(
            &mut session,
            TransitionSource::Edge {
                clip_id: first,
                edge: EdgeChoice::Start,
            },
            &TransitionScope::WholeTimeline,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("no transition to copy"),
            "{error}"
        );
    }

    #[test]
    fn a_chosen_transition_goes_at_the_cuts_of_the_selected_clips() {
        let (mut session, _, [first, second, third]) = three_clips();
        let request: crate::editing::EditRequest = serde_json::from_value(serde_json::json!({
            "type": "applyTransitionToCuts",
            "source": { "type": "chosen", "kind": "slide", "direction": "down",
                        "durationTicks": TimeSpan::from_whole_seconds(1).ticks() },
            "scope": { "type": "clips", "clipIds": [first.raw()] }
        }))
        .unwrap();
        crate::editing::apply_edit_request(&mut session, &mut false, &request).unwrap();
        assert_eq!(
            entry_of(&session, second),
            Some(Transition {
                style: TransitionStyle::Slide {
                    direction: SlideDirection::Down
                },
                duration: TimeSpan::from_whole_seconds(1),
            })
        );
        assert_eq!(entry_of(&session, third), None);
    }
}

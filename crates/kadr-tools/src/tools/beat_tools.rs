//! Beat tools: a clip's beats found and kept as markers, read back on the
//! timeline to cut on the beat (decision record 0112).

use kadr_core::beat_markers::BeatMarker;
use kadr_core::clip::Clip;
use kadr_core::commands::SetBeatMarkers;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::beat_analysis::BeatAnalysisRequest;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::{seconds_of, timestamp_from_seconds};
use crate::toolbox::ToolCall;
use crate::tools::sound_tools::ensure_has_readable_sound;

/// The most beats listed in one answer.
const MOST_BEATS_LISTED: usize = 400;

/// The beat tools.
pub(crate) fn beat_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "detect_beats",
            "Find the beats of a clip",
            DETECT_BEATS_DESCRIPTION,
            ToolEffect::ChangesProject,
            detect_beats,
        ),
        declare_tool(
            "get_beats",
            "List the beats on the timeline",
            GET_BEATS_DESCRIPTION,
            ToolEffect::ReadsOnly,
            get_beats,
        ),
        declare_tool(
            "remove_beats",
            "Forget a clip's beats",
            REMOVE_BEATS_DESCRIPTION,
            ToolEffect::ChangesProject,
            remove_beats,
        ),
    ]
}

const DETECT_BEATS_DESCRIPTION: &str = "\
Finds the beats of a video or sound clip's sound (usually the music) and keeps them on the clip \
as beat markers, shown on the editor's timeline, where edges snap to them. Classic onset \
detection, no AI: the onsets' regularity gives a tempo (beats per minute), and the beats follow \
it through the strongest onsets; sound without a steady tempo (speech, free rhythm) gets its \
clearest onsets instead, and no tempo. The markers belong to the file's moments, so they stay on \
the same notes when the clip is moved, trimmed, split, sped up, reversed or given a speed curve \
(where the tempo changes, so none is given). One undo step; analysing again \
replaces them. Answers the beats as get_beats does: cut on them with split_clip, or place other \
clips' edges there. Example: {\"clip_id\": 7}";

/// Parameters of `detect_beats`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DetectBeatsParameters {
    /// The video or sound clip, from get_timeline. Example: 7.
    clip_id: u64,
}

const GET_BEATS_DESCRIPTION: &str = "\
Lists the beat markers found by detect_beats, as times on the timeline (where the clip plays \
them, with its current place and speed), for cutting on the beat. Without clip_id, the beats of \
every clip that has some. from_seconds and to_seconds keep a part of the timeline; \
min_strength (0 to 1) keeps the more marked beats only (the strongest beat of a clip is 1). At \
most 400 beats per answer: ask for the next part with from_seconds. Nothing is changed. \
Example: {\"clip_id\": 7, \"from_seconds\": 10, \"to_seconds\": 30}";

/// Parameters of `get_beats`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetBeatsParameters {
    /// The clip, from get_timeline. Every clip with beats when left out.
    clip_id: Option<u64>,
    /// Only beats at or after this time on the timeline, in seconds.
    from_seconds: Option<f64>,
    /// Only beats before this time on the timeline, in seconds.
    to_seconds: Option<f64>,
    /// Only beats at least this marked, from 0 to 1. Default 0 (every beat).
    min_strength: Option<f32>,
}

const REMOVE_BEATS_DESCRIPTION: &str = "\
Forgets a clip's beat markers (found by detect_beats): they leave the timeline. One undo step. \
Example: {\"clip_id\": 7}";

/// Parameters of `remove_beats`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveBeatsParameters {
    /// The clip, from get_timeline. Example: 7.
    clip_id: u64,
}

/// One beat, as Claude sees it.
#[derive(Debug, Serialize)]
struct BeatView {
    /// Where it plays on the timeline.
    timeline_seconds: f64,
    /// Where it is in the clip's file.
    source_seconds: f64,
    /// How marked it is, from 0 to 1.
    strength: f64,
}

/// The beats of one clip.
#[derive(Debug, Serialize)]
struct ClipBeatsView {
    clip_id: u64,
    /// The tempo as the clip plays it (its speed included), in beats per
    /// minute; left out when the sound has no steady tempo, and along a speed
    /// curve, where it changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    tempo_bpm: Option<f64>,
    /// Every beat of the clip's part of the file, whatever the filters.
    beat_count: usize,
    beats: Vec<BeatView>,
}

/// What `get_beats` and `detect_beats` answer.
#[derive(Debug, Serialize)]
struct BeatsView {
    clips: Vec<ClipBeatsView>,
    /// Set when more beats were left out after the 400 listed: ask again from
    /// this time.
    #[serde(skip_serializing_if = "Option::is_none")]
    more_from_seconds: Option<f64>,
}

/// The filters of `get_beats`.
#[derive(Debug, Clone, Copy)]
struct BeatFilter {
    from: Option<Timestamp>,
    to: Option<Timestamp>,
    min_strength: f32,
}

impl BeatFilter {
    const EVERY_BEAT: Self = Self {
        from: None,
        to: None,
        min_strength: 0.0,
    };

    fn keeps(&self, timeline_time: Timestamp, beat: &BeatMarker) -> bool {
        self.from.is_none_or(|from| timeline_time >= from)
            && self.to.is_none_or(|to| timeline_time < to)
            && beat.strength_fraction >= self.min_strength
    }
}

/// The beats of `clip` that it plays, with their timeline times, in order.
pub(crate) fn beats_played_by(clip: &Clip) -> Vec<(Timestamp, &BeatMarker)> {
    clip.beats_on_timeline()
}

/// The tempo of `clip`'s beats as it plays them, in beats per minute.
pub(crate) fn tempo_as_played(clip: &Clip) -> Option<f64> {
    let played = clip.beat_tempo_as_played()?;
    Some((played * 10.0).round() / 10.0)
}

fn beats_view(project: &Project, clip_ids: &[ClipId], filter: BeatFilter) -> BeatsView {
    let mut clips = Vec::new();
    let mut listed = 0;
    let mut more_from_seconds: Option<f64> = None;
    for &clip_id in clip_ids {
        let Some((_, clip)) = project.timeline().find_clip(clip_id) else {
            continue;
        };
        let played = beats_played_by(clip);
        let mut beats = Vec::new();
        for (timeline_time, beat) in &played {
            if !filter.keeps(*timeline_time, beat) {
                continue;
            }
            if listed == MOST_BEATS_LISTED {
                let seconds = seconds_of(*timeline_time);
                more_from_seconds = Some(more_from_seconds.map_or(seconds, |old| old.min(seconds)));
                break;
            }
            listed += 1;
            beats.push(BeatView {
                timeline_seconds: seconds_of(*timeline_time),
                source_seconds: seconds_of(beat.source_time),
                strength: (f64::from(beat.strength_fraction) * 100.0).round() / 100.0,
            });
        }
        clips.push(ClipBeatsView {
            clip_id: clip_id.raw(),
            tempo_bpm: tempo_as_played(clip),
            beat_count: played.len(),
            beats,
        });
    }
    BeatsView {
        clips,
        more_from_seconds,
    }
}

fn detect_beats(
    toolbox: &mut ToolCall<'_>,
    parameters: DetectBeatsParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let project = toolbox.require_project()?;
    let request = BeatAnalysisRequest::for_clip(project, clip_id)?;
    ensure_has_readable_sound(
        toolbox,
        project.require_media_asset(request.media_asset_id)?,
    )?;
    let markers = request.run(toolbox.backend())?;
    let tempo = markers.tempo_in_beats_per_minute;
    toolbox.change_project(
        &format!("Find the beats of clip {clip_id}"),
        |transaction| Ok(transaction.execute(SetBeatMarkers::new(clip_id, Some(markers)))?),
    )?;
    let project = toolbox.require_project()?;
    let view = beats_view(project, &[clip_id], BeatFilter::EVERY_BEAT);
    let clip_view = view.clips.first();
    let beat_count = clip_view.map_or(0, |clip| clip.beat_count);
    let message = match (tempo, clip_view.and_then(|clip| clip.tempo_bpm)) {
        (Some(_), Some(played)) => format!(
            "Found {beat_count} beat(s) in clip {clip_id}, at {played} beats per minute as it \
             plays. They show on the timeline; undo would remove them."
        ),
        (Some(file_tempo), None) => format!(
            "Found {beat_count} beat(s) in clip {clip_id}, at {:.1} beats per minute in its file; \
             along the clip's speed curve their tempo changes, and each beat is placed where the \
             curve plays it. They show on the timeline; undo would remove them.",
            f64::from(file_tempo)
        ),
        (None, _) => format!(
            "Clip {clip_id}'s sound has no steady tempo: its {beat_count} clearest onset(s) are \
             kept as beats. They show on the timeline; undo would remove them."
        ),
    };
    Ok(ToolOutput::message_with_details(message, &view))
}

fn get_beats(
    toolbox: &mut ToolCall<'_>,
    parameters: GetBeatsParameters,
) -> Result<ToolOutput, ToolError> {
    let project = toolbox.require_project()?;
    let min_strength = parameters.min_strength.unwrap_or(0.0);
    if !(0.0..=1.0).contains(&min_strength) {
        return Err(ToolError::new("min_strength must be from 0 to 1"));
    }
    let filter = BeatFilter {
        from: parameters
            .from_seconds
            .map(|seconds| timestamp_from_seconds("from_seconds", seconds))
            .transpose()?,
        to: parameters
            .to_seconds
            .map(|seconds| timestamp_from_seconds("to_seconds", seconds))
            .transpose()?,
        min_strength,
    };
    let clip_ids: Vec<ClipId> = match parameters.clip_id {
        Some(raw_id) => {
            let clip_id = ClipId::from_raw(raw_id);
            let (_, clip) = project.require_clip(clip_id)?;
            if clip.beat_markers.is_none() {
                return Err(ToolError::new(format!(
                    "clip {clip_id} has no beat markers yet: find them with detect_beats"
                )));
            }
            vec![clip_id]
        }
        None => {
            let mut clips: Vec<&Clip> = project
                .timeline()
                .all_clips()
                .map(|(_, clip)| clip)
                .filter(|clip| clip.beat_markers.is_some())
                .collect();
            clips.sort_by_key(|clip| (clip.timeline_start, clip.id));
            clips.into_iter().map(|clip| clip.id).collect()
        }
    };
    if clip_ids.is_empty() {
        return Ok(ToolOutput::text(
            "No clip has beat markers: find a clip's beats with detect_beats.",
        ));
    }
    let view = beats_view(project, &clip_ids, filter);
    let listed: usize = view.clips.iter().map(|clip| clip.beats.len()).sum();
    let mut message = format!("{listed} beat(s) listed.");
    if let Some(from) = view.more_from_seconds {
        message.push_str(&format!(
            " More follow: ask again with \"from_seconds\": {from}."
        ));
    }
    Ok(ToolOutput::message_with_details(message, &view))
}

fn remove_beats(
    toolbox: &mut ToolCall<'_>,
    parameters: RemoveBeatsParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    if clip.beat_markers.is_none() {
        return Ok(ToolOutput::text(format!(
            "Clip {clip_id} has no beat markers: nothing changed."
        )));
    }
    toolbox.change_project(
        &format!("Forget the beats of clip {clip_id}"),
        |transaction| Ok(transaction.execute(SetBeatMarkers::new(clip_id, None))?),
    )?;
    Ok(ToolOutput::text(format!(
        "Clip {clip_id}'s beat markers are gone. undo would bring them back."
    )))
}

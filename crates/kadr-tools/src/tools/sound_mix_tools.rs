//! Sound mixing tools: fades at a clip's edges, a video's sound extracted to an
//! audio track, every track muted at once, and loudness measured and
//! normalised (decision records 0085 to 0087).

use kadr_core::commands::{CreatedObjectsExt, ExtractClipSound, SetSoundFades, SetTracksMuted};
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::project::Project;
use kadr_core::sound_fades::{MAXIMUM_SOUND_FADE_DURATION, SoundFades};
use kadr_engine::loudness::{
    ClipLoudness, DEFAULT_TARGET_LOUDNESS_IN_LUFS, LoudnessCorrection,
    TARGET_LOUDNESS_RANGE_IN_LUFS, clips_with_sound, is_accepted_target,
    loudness_correction_commands, measure_clips_loudness, plan_loudness_corrections,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::{seconds_in, seconds_of, span_from_seconds};
use crate::toolbox::ToolCall;
use crate::tools::sound_tools::ensure_has_readable_sound;
use crate::tools::timeline_tools::{clip_details, missing_created_object};

/// The sound mixing tools.
pub(crate) fn sound_mix_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "set_sound_fades",
            "Fade a clip's sound in or out",
            SET_SOUND_FADES_DESCRIPTION,
            ToolEffect::ChangesProject,
            set_sound_fades,
        ),
        declare_tool(
            "extract_audio",
            "Extract a video's sound",
            EXTRACT_AUDIO_DESCRIPTION,
            ToolEffect::ChangesProject,
            extract_audio,
        ),
        declare_tool(
            "set_all_tracks_muted",
            "Mute or unmute all the sound",
            SET_ALL_TRACKS_MUTED_DESCRIPTION,
            ToolEffect::ChangesProject,
            set_all_tracks_muted,
        ),
        declare_tool(
            "measure_loudness",
            "Measure the loudness of clips",
            MEASURE_LOUDNESS_DESCRIPTION,
            ToolEffect::ReadsOnly,
            measure_loudness,
        ),
        declare_tool(
            "normalize_loudness",
            "Bring clips to a loudness target",
            NORMALIZE_LOUDNESS_DESCRIPTION,
            ToolEffect::ChangesProject,
            normalize_loudness,
        ),
    ]
}

// ----- set_sound_fades -----

const SET_SOUND_FADES_DESCRIPTION: &str = "\
Fades a clip's sound in from silence over its first seconds (fade_in_seconds) and out to silence \
over its last seconds (fade_out_seconds), from 0 (no fade) to 60. Only the fades given change. \
The fades stay at the clip's edges when it is trimmed; when it is split, the first part keeps \
the fade-in and the second the fade-out. They multiply the volume (set_clip_volume, \
set_keyframes), and are made for one click: prefer them to volume keyframes for fades. Videos \
with sound and sound clips only; get_clip shows them. One undo step. \
Example: {\"clip_id\": 6, \"fade_in_seconds\": 1, \"fade_out_seconds\": 2}";

/// Parameters of `set_sound_fades`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetSoundFadesParameters {
    /// The video or sound clip, from get_timeline. Example: 6.
    clip_id: u64,
    /// How long the sound takes to rise from silence at the clip's start, in seconds, from 0
    /// (no fade-in) to 60. Unchanged when left out.
    fade_in_seconds: Option<f64>,
    /// How long the sound takes to fall to silence at the clip's end, in seconds, from 0 (no
    /// fade-out) to 60. Unchanged when left out.
    fade_out_seconds: Option<f64>,
}

fn set_sound_fades(
    toolbox: &mut ToolCall<'_>,
    parameters: SetSoundFadesParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    if parameters.fade_in_seconds.is_none() && parameters.fade_out_seconds.is_none() {
        return Err(ToolError::new(
            "nothing to change: give fade_in_seconds, fade_out_seconds or both (0 removes a fade)",
        ));
    }
    let fade_duration = |name: &str, seconds: f64| {
        let duration = span_from_seconds(name, seconds)?;
        if duration > MAXIMUM_SOUND_FADE_DURATION {
            return Err(ToolError::new(format!(
                "{name} must be at most {} seconds",
                seconds_in(MAXIMUM_SOUND_FADE_DURATION)
            )));
        }
        Ok(duration)
    };
    let current = toolbox
        .require_project()?
        .require_clip(clip_id)?
        .1
        .sound_fades;
    let fades = SoundFades {
        fade_in: match parameters.fade_in_seconds {
            Some(seconds) => fade_duration("fade_in_seconds", seconds)?,
            None => current.fade_in,
        },
        fade_out: match parameters.fade_out_seconds {
            Some(seconds) => fade_duration("fade_out_seconds", seconds)?,
            None => current.fade_out,
        },
    };
    if fades == current {
        return Ok(ToolOutput::text(format!(
            "Clip {clip_id} already fades like that: nothing changed."
        )));
    }
    toolbox.change_project(
        &format!("Fade the sound of clip {clip_id}"),
        |transaction| Ok(transaction.execute(SetSoundFades::new(clip_id, fades))?),
    )?;
    let project = toolbox.require_project()?;
    let clip = project.require_clip(clip_id)?.1;
    let (fade_in, fade_out) = fades.fitted_to(clip.timeline_duration());
    let shortened = if (fade_in, fade_out) == (fades.fade_in, fades.fade_out) {
        String::new()
    } else {
        format!(
            " The clip lasts only {} s, so they play shortened to {} s and {} s.",
            seconds_in(clip.timeline_duration()),
            seconds_in(fade_in),
            seconds_in(fade_out)
        )
    };
    Ok(ToolOutput::message_with_details(
        format!(
            "The sound of clip {clip_id} now fades in over {} s and out over {} s.{shortened} undo \
             would change it back.",
            seconds_in(fades.fade_in),
            seconds_in(fades.fade_out)
        ),
        &clip_details(project, clip_id)?,
    ))
}

// ----- extract_audio -----

const EXTRACT_AUDIO_DESCRIPTION: &str = "\
Detaches the sound of a video clip (\"extract audio\"): a sound clip playing the same file, \
range and speed goes on an audio track at the same moment (the lowest audio track free there, \
or a new one), with the video's volume (keyframes included) and sound fades, and the video \
becomes silent (volume 0). Both stay in sync until one of them moves. The sound can then be \
moved, cut, faded, normalised or muted apart from the picture, for example to keep a speech \
under other shots. One undo step brings everything back. Example: {\"clip_id\": 4}";

/// Parameters of `extract_audio`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExtractAudioParameters {
    /// The video clip, on a video track, from get_timeline. Example: 4.
    clip_id: u64,
}

/// What `extract_audio` made.
#[derive(Debug, Serialize)]
struct ExtractedAudioView {
    /// The new sound clip.
    sound_clip_id: u64,
    /// The audio track it is on.
    track_id: u64,
    /// Whether that track was added for it.
    track_was_added: bool,
    /// The video clip, now silent.
    video_clip_id: u64,
    timeline_start_in_seconds: f64,
    timeline_end_in_seconds: f64,
}

fn extract_audio(
    toolbox: &mut ToolCall<'_>,
    parameters: ExtractAudioParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let created = toolbox.change_project(
        &format!("Extract the sound of clip {clip_id}"),
        |transaction| Ok(transaction.execute(ExtractClipSound::new(clip_id))?),
    )?;
    let sound_clip_id = created
        .first_clip_id()
        .ok_or_else(|| missing_created_object("sound clip"))?;
    let project = toolbox.require_project()?;
    let (track, sound_clip) = project.require_clip(sound_clip_id)?;
    let view = ExtractedAudioView {
        sound_clip_id: sound_clip_id.raw(),
        track_id: track.id.raw(),
        track_was_added: created.first_track_id().is_some(),
        video_clip_id: clip_id.raw(),
        timeline_start_in_seconds: seconds_of(sound_clip.timeline_start),
        timeline_end_in_seconds: seconds_of(sound_clip.timeline_end()),
    };
    let where_it_went = if view.track_was_added {
        format!("a new audio track {} (\"{}\")", track.id, track.name)
    } else {
        format!("audio track {} (\"{}\")", track.id, track.name)
    };
    Ok(ToolOutput::message_with_details(
        format!(
            "The sound of clip {clip_id} is now clip {sound_clip_id} on {where_it_went}, from {} s \
             to {} s; the video is silent (volume 0). undo would put the sound back in the video.",
            view.timeline_start_in_seconds, view.timeline_end_in_seconds
        ),
        &view,
    ))
}

// ----- set_all_tracks_muted -----

const SET_ALL_TRACKS_MUTED_DESCRIPTION: &str = "\
Mutes (\"muted\": true) or unmutes (false) every track that plays sound at once: the audio \
tracks and the video tracks holding a video with sound, like the editor's \"mute all\" button. \
The preview and the export are then silent (or heard again); clips keep their volumes. One \
undo step. To mute a single track, use set_track. Example: {\"muted\": true}";

/// Parameters of `set_all_tracks_muted`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetAllTracksMutedParameters {
    /// true mutes every track with sound, false unmutes them all.
    muted: bool,
}

/// What `set_all_tracks_muted` changed.
#[derive(Debug, Serialize)]
struct MutedTracksView {
    /// The tracks muted or unmuted by this call.
    changed_track_ids: Vec<u64>,
    /// Every track that plays sound.
    tracks_with_sound: Vec<u64>,
}

fn set_all_tracks_muted(
    toolbox: &mut ToolCall<'_>,
    parameters: SetAllTracksMutedParameters,
) -> Result<ToolOutput, ToolError> {
    let project = toolbox.require_project()?;
    let tracks_with_sound = project.track_ids_with_sound();
    let to_change = tracks_to_mute(project, &tracks_with_sound, parameters.muted);
    let state = if parameters.muted { "muted" } else { "unmuted" };
    let view = MutedTracksView {
        changed_track_ids: to_change.iter().map(|id| id.raw()).collect(),
        tracks_with_sound: tracks_with_sound.iter().map(|id| id.raw()).collect(),
    };
    if tracks_with_sound.is_empty() {
        return Ok(ToolOutput::text("No track plays sound: nothing changed."));
    }
    if to_change.is_empty() {
        return Ok(ToolOutput::message_with_details(
            format!("Every track with sound was already {state}: nothing changed."),
            &view,
        ));
    }
    let count = to_change.len();
    toolbox.change_project(&format!("All tracks {state}"), |transaction| {
        Ok(transaction.execute(SetTracksMuted::new(to_change, parameters.muted))?)
    })?;
    Ok(ToolOutput::message_with_details(
        format!(
            "{count} track(s) {state}: every track with sound is {state} now. undo would change them back."
        ),
        &view,
    ))
}

/// The tracks among `track_ids` whose mute is not `muted` yet.
fn tracks_to_mute(project: &Project, track_ids: &[TrackId], muted: bool) -> Vec<TrackId> {
    track_ids
        .iter()
        .copied()
        .filter(|&track_id| {
            project
                .timeline()
                .track(track_id)
                .is_some_and(|track| track.is_muted != muted)
        })
        .collect()
}

// ----- measure_loudness and normalize_loudness -----

const MEASURE_LOUDNESS_DESCRIPTION: &str = "\
Measures how loud clips sound, as integrated loudness in LUFS (EBU R128, the measure YouTube, \
Spotify, TikTok and broadcasters use), with each clip's volume and sound fades but not its \
track's mute. Without clip_ids, every clip with sound (clips at volume 0 everywhere, such as a \
video whose sound was extracted, are left out). Nothing is changed. Common targets: −14 LUFS \
online, −16 for podcasts, −23 for broadcast; to change a clip's level to one, use \
normalize_loudness. Example: {\"clip_ids\": [4, 6]} or {}";

/// Parameters of `measure_loudness`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MeasureLoudnessParameters {
    /// The video or sound clips to measure, from get_timeline. Every clip with sound when left
    /// out. Example: [4, 6].
    clip_ids: Option<Vec<u64>>,
}

const NORMALIZE_LOUDNESS_DESCRIPTION: &str = "\
Sets the volume of clips so that each one sounds as loud as a target, in LUFS (EBU R128; \
target_lufs from −40 to −5, default −14, the level of most online platforms), measured as \
measure_loudness does, in one undo step. Without clip_ids, every clip with sound, each brought \
to the target on its own (so speech, music and effects end up at the same loudness: lower the \
music afterwards with set_clip_volume if it should sit under the speech). An animated volume is \
scaled as a whole, keeping its shape. The volume stops at 4 (400 %), so a very quiet clip may \
stay below the target: the answer says so. Silent clips are left as they are. \
Example: {\"target_lufs\": -14} or {\"clip_ids\": [4], \"target_lufs\": -16}";

/// Parameters of `normalize_loudness`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NormalizeLoudnessParameters {
    /// The video or sound clips to bring to the target, from get_timeline. Every clip with sound
    /// when left out. Example: [4].
    clip_ids: Option<Vec<u64>>,
    /// The loudness to reach, in LUFS, from −40 to −5. Default −14.
    target_lufs: Option<f64>,
}

/// One clip's loudness, as reported to Claude.
#[derive(Debug, Serialize)]
struct ClipLoudnessView {
    clip_id: u64,
    /// Integrated loudness in LUFS; null when the clip is silent (or under 0.4 s).
    #[serde(skip_serializing_if = "Option::is_none")]
    loudness_lufs: Option<f64>,
    /// After normalize_loudness: what the volume was multiplied by.
    #[serde(skip_serializing_if = "Option::is_none")]
    volume_factor: Option<f64>,
    /// After normalize_loudness: the loudness now.
    #[serde(skip_serializing_if = "Option::is_none")]
    loudness_after_lufs: Option<f64>,
    /// After normalize_loudness: the volume reached 4 (400 %) before the target.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    limited_by_maximum_volume: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    silent: bool,
}

/// Loudness figures are shown to a tenth of a LU, like loudness meters do.
fn rounded_to_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

impl ClipLoudnessView {
    fn of_measure(measure: &ClipLoudness) -> Self {
        Self {
            clip_id: measure.clip_id.raw(),
            loudness_lufs: measure.integrated_loudness_in_lufs.map(rounded_to_tenth),
            volume_factor: None,
            loudness_after_lufs: None,
            limited_by_maximum_volume: false,
            silent: measure.integrated_loudness_in_lufs.is_none(),
        }
    }

    fn of_correction(correction: &LoudnessCorrection) -> Self {
        let is_measured = correction.measured_loudness_in_lufs.is_some();
        Self {
            clip_id: correction.clip_id.raw(),
            loudness_lufs: correction.measured_loudness_in_lufs.map(rounded_to_tenth),
            volume_factor: is_measured
                .then(|| (f64::from(correction.volume_factor) * 1_000.0).round() / 1_000.0),
            loudness_after_lufs: correction.corrected_loudness_in_lufs.map(rounded_to_tenth),
            limited_by_maximum_volume: correction.is_limited_by_maximum_volume,
            silent: !is_measured,
        }
    }
}

/// The clips asked for, or every clip with sound; each checked to exist, have
/// sound and a file Claude may read.
fn clips_to_measure(
    toolbox: &ToolCall<'_>,
    clip_ids: Option<Vec<u64>>,
) -> Result<Vec<ClipId>, ToolError> {
    let project = toolbox.require_project()?;
    let clip_ids = match clip_ids {
        Some(raw_ids) if raw_ids.is_empty() => {
            return Err(ToolError::new(
                "clip_ids is empty: name clips, or leave clip_ids out for every clip with sound",
            ));
        }
        Some(raw_ids) => raw_ids.into_iter().map(ClipId::from_raw).collect(),
        None => clips_with_sound(project),
    };
    for &clip_id in &clip_ids {
        let (_, clip) = project.require_clip(clip_id)?;
        if let Some(media_asset_id) = clip.media_asset_id() {
            ensure_has_readable_sound(toolbox, project.require_media_asset(media_asset_id)?)
                .map_err(|error| error.in_context(format!("clip {clip_id}")))?;
        }
    }
    Ok(clip_ids)
}

fn measure(toolbox: &ToolCall<'_>, clip_ids: &[ClipId]) -> Result<Vec<ClipLoudness>, ToolError> {
    let project = toolbox.require_project()?;
    measure_clips_loudness(project, toolbox.backend(), clip_ids, |_| true).map_err(ToolError::from)
}

fn measure_loudness(
    toolbox: &mut ToolCall<'_>,
    parameters: MeasureLoudnessParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_ids = clips_to_measure(toolbox, parameters.clip_ids)?;
    if clip_ids.is_empty() {
        return Ok(ToolOutput::text("No clip plays sound: nothing to measure."));
    }
    let measures = measure(toolbox, &clip_ids)?;
    let views: Vec<ClipLoudnessView> = measures.iter().map(ClipLoudnessView::of_measure).collect();
    let lines: Vec<String> = measures
        .iter()
        .map(|measure| match measure.integrated_loudness_in_lufs {
            Some(loudness) => format!(
                "clip {}: {} LUFS",
                measure.clip_id,
                rounded_to_tenth(loudness)
            ),
            None => format!("clip {}: silent", measure.clip_id),
        })
        .collect();
    Ok(ToolOutput::message_with_details(
        format!(
            "Integrated loudness (EBU R128), with each clip's volume and fades: {}. Online \
             platforms aim at −14 LUFS: normalize_loudness brings clips there.",
            lines.join("; ")
        ),
        &views,
    ))
}

fn normalize_loudness(
    toolbox: &mut ToolCall<'_>,
    parameters: NormalizeLoudnessParameters,
) -> Result<ToolOutput, ToolError> {
    let target = parameters
        .target_lufs
        .unwrap_or(DEFAULT_TARGET_LOUDNESS_IN_LUFS);
    if !is_accepted_target(target) {
        let (quietest, loudest) = TARGET_LOUDNESS_RANGE_IN_LUFS;
        return Err(ToolError::new(format!(
            "target_lufs must be from {quietest} to {loudest} (−14 for online platforms, −16 for \
             podcasts, −23 for broadcast)"
        )));
    }
    let clip_ids = clips_to_measure(toolbox, parameters.clip_ids)?;
    if clip_ids.is_empty() {
        return Ok(ToolOutput::text(
            "No clip plays sound: nothing to normalise.",
        ));
    }
    let measures = measure(toolbox, &clip_ids)?;
    let corrections = plan_loudness_corrections(toolbox.require_project()?, &measures, target);
    let commands = loudness_correction_commands(&corrections);
    let changed_count = commands.len();
    if changed_count > 0 {
        toolbox.change_project(
            &format!("Normalise the loudness of {changed_count} clip(s) to {target} LUFS"),
            |transaction| {
                for command in commands {
                    transaction.execute_boxed(command)?;
                }
                Ok(())
            },
        )?;
    }
    let views: Vec<ClipLoudnessView> = corrections
        .iter()
        .map(ClipLoudnessView::of_correction)
        .collect();
    let limited: Vec<String> = corrections
        .iter()
        .filter(|correction| correction.is_limited_by_maximum_volume)
        .map(|correction| {
            format!(
                "clip {} ({} LUFS)",
                correction.clip_id,
                correction
                    .corrected_loudness_in_lufs
                    .map_or(f64::NAN, rounded_to_tenth)
            )
        })
        .collect();
    let silent_count = corrections
        .iter()
        .filter(|correction| correction.measured_loudness_in_lufs.is_none())
        .count();
    let mut message = format!(
        "{changed_count} of {} clip(s) changed volume to reach {target} LUFS.",
        corrections.len()
    );
    if !limited.is_empty() {
        message.push_str(&format!(
            " Too quiet to get there even at the highest volume (400 %): {}.",
            limited.join(", ")
        ));
    }
    if silent_count > 0 {
        message.push_str(&format!(
            " {silent_count} silent clip(s) left as they were."
        ));
    }
    if changed_count > 0 {
        message.push_str(" One undo brings the volumes back.");
    }
    Ok(ToolOutput::message_with_details(message, &views))
}

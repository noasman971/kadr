//! Clip operation tools (phase 8m): copy a clip, make it show another media,
//! and hold one of its pictures (a freeze frame). Mirroring is a setting of
//! `set_transform`, and removing a clip while closing the gap is
//! `remove_clip`'s `close_gap`.

use kadr_core::commands::{
    CreatedObject, CreatedObjectsExt, DuplicateClip, FreezeFrame, MediaReplacement,
    ReplaceClipMedia,
};
use kadr_core::ids::{ClipId, MediaAssetId};
use kadr_core::time::Timestamp;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::{
    half_frame, positive_span_from_seconds, seconds_in, seconds_of, timestamp_from_seconds,
};
use crate::toolbox::ToolCall;
use crate::tools::timeline_tools::{clip_details, missing_created_object};

/// The clip operation tools.
pub(crate) fn clip_operation_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "duplicate_clip",
            "Copy a clip",
            DUPLICATE_CLIP_DESCRIPTION,
            ToolEffect::ChangesProject,
            duplicate_clip,
        ),
        declare_tool(
            "replace_clip_media",
            "Show another media in a clip",
            REPLACE_CLIP_MEDIA_DESCRIPTION,
            ToolEffect::ChangesProject,
            replace_clip_media,
        ),
        declare_tool(
            "freeze_frame",
            "Hold a video's picture for a while",
            FREEZE_FRAME_DESCRIPTION,
            ToolEffect::ChangesProject,
            freeze_frame,
        ),
    ]
}

// ----- duplicate_clip -----

const DUPLICATE_CLIP_DESCRIPTION: &str = "\
Copies a clip with everything it has: placement, crop, flips, opacity, volume, keyframes, speed, \
colour, LUT, blurs and stabilisation (with their analyses: nothing to analyse again), \
transitions, and a text's words and style. The copy goes on the same track, right after the \
original when that place is free, otherwise at the first moment after it where it fits; nothing \
else moves. Returns the copy's clip_id (move it with move_clip). One undo removes it. \
Example: {\"clip_id\": 4}";

/// Parameters of `duplicate_clip`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DuplicateClipParameters {
    /// The clip to copy, from get_timeline. Example: 4.
    clip_id: u64,
}

fn duplicate_clip(
    toolbox: &mut ToolCall<'_>,
    parameters: DuplicateClipParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let original_end = toolbox
        .require_project()?
        .require_clip(clip_id)?
        .1
        .timeline_end();
    let copy_id = toolbox.change_project(&format!("Duplicate clip {clip_id}"), |transaction| {
        let created = transaction.execute(DuplicateClip::new(clip_id))?;
        Ok(created
            .first_clip_id()
            .ok_or_else(|| missing_created_object("copy"))?)
    })?;
    let project = toolbox.require_project()?;
    let copy_start = project.require_clip(copy_id)?.1.timeline_start;
    // Decision record 0095: say which placement rule applied.
    let placement = if copy_start == original_end {
        "right after the original"
    } else {
        "at the first free place after the original (the place right after it was taken)"
    };
    let view = clip_details(project, copy_id)?;
    Ok(ToolOutput::message_with_details(
        format!(
            "Clip {copy_id} is a copy of clip {clip_id}, from {} s to {} s on track {}, {placement}.",
            view.summary.timeline_start_in_seconds,
            view.summary.timeline_end_in_seconds,
            view.track_id
        ),
        &view,
    ))
}

// ----- replace_clip_media -----

const REPLACE_CLIP_MEDIA_DESCRIPTION: &str = "\
Makes a clip show another imported media (see list_media) in its place. It keeps its start, its \
settings (placement, crop, flips, opacity, volume, keyframes, speed, colour, LUT) and its \
transitions, and shows the new media from its beginning (or from source_start_in_seconds, in the \
new file's time) for as long as before. If the new media ends sooner, the clip gets shorter: \
its end moves earlier and nothing else moves. Its tracked blurs and stabilisation are removed, \
because they were measured on the old pictures: blur the faces again with blur_region, and \
check with get_frame. A clip on a video track takes anything with a picture, a clip on an audio \
track anything with sound. A freeze frame cannot be replaced: freeze the new video instead. \
One undo brings everything back. \
Example: {\"clip_id\": 6, \"media_id\": 3, \"source_start_in_seconds\": 12.0}";

/// Parameters of `replace_clip_media`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReplaceClipMediaParameters {
    /// The clip, from get_timeline. Example: 6.
    clip_id: u64,
    /// The imported media to show instead, from list_media. Example: 3.
    media_id: u64,
    /// Where to start reading the new file, in seconds from its start. Default 0.
    source_start_in_seconds: Option<f64>,
}

fn replace_clip_media(
    toolbox: &mut ToolCall<'_>,
    parameters: ReplaceClipMediaParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let media_id = MediaAssetId::from_raw(parameters.media_id);
    let source_start = parameters
        .source_start_in_seconds
        .map(|seconds| timestamp_from_seconds("source_start_in_seconds", seconds))
        .transpose()?
        .unwrap_or(Timestamp::ZERO);
    // Worked out first, to tell Claude what the change removes.
    let replacement =
        MediaReplacement::plan(toolbox.require_project()?, clip_id, media_id, source_start)?;
    toolbox.change_project(
        &format!("Replace the media of clip {clip_id}"),
        |transaction| {
            transaction
                .execute(ReplaceClipMedia::new(clip_id, media_id).from_source_time(source_start))?;
            Ok(())
        },
    )?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    let mut message = format!(
        "Clip {clip_id} now shows {} from {} s to {} s of the file, from {} s to {} s on the \
         timeline.",
        view.summary.shows,
        view.summary.source_start_in_seconds.unwrap_or_default(),
        view.summary.source_end_in_seconds.unwrap_or_default(),
        view.summary.timeline_start_in_seconds,
        view.summary.timeline_end_in_seconds
    );
    if let Some(previous_length) = replacement.shortened_from {
        message.push_str(&format!(
            " The new media is shorter: the clip lasts {} s instead of {} s.",
            seconds_in(replacement.new_version.timeline_duration()),
            seconds_in(previous_length)
        ));
    }
    if !replacement.removed_effects.is_empty() {
        let removed: Vec<String> = replacement
            .removed_effects
            .iter()
            .map(|effect| format!("{} (effect {})", effect.kind.display_name(), effect.id))
            .collect();
        message.push_str(&format!(
            " Removed, because they followed the old pictures or need a picture: {}. Blur \
             faces again with blur_region and stabilise again with stabilize_clip if needed.",
            removed.join(", ")
        ));
    }
    Ok(ToolOutput::message_with_details(message, &view))
}

// ----- freeze_frame -----

const FREEZE_FRAME_DESCRIPTION: &str = "\
Holds the picture a video clip shows at a moment of the timeline for a while, like a freeze \
frame in CapCut. time_in_seconds is inside the clip, or its end to hold its last picture. The \
clip is cut there and a new clip holding that picture (kind \"freeze_frame\") is inserted for \
duration_in_seconds; the rest of the clip and every later clip of the same track move later by \
that duration. Other tracks do not move, except subtitle tracks, whose cues move along (a cue \
on screen at that moment stays longer). The freeze frame keeps the clip's placement, crop, \
flips, colour, blurs and stabilisation as they were at that moment (keyframed values are held), \
and has no sound. Returns the freeze frame's clip_id and the rest's. Change its length with \
trim_clip. One undo brings everything back. \
Example: {\"clip_id\": 4, \"time_in_seconds\": 7.5, \"duration_in_seconds\": 2}";

/// Parameters of `freeze_frame`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FreezeFrameParameters {
    /// The video clip, from get_timeline. Example: 4.
    clip_id: u64,
    /// The moment of the timeline whose picture is held, in seconds: inside the clip, or its
    /// end for its last picture. Example: 7.5.
    time_in_seconds: f64,
    /// How long the picture is held, in seconds. Example: 2.
    duration_in_seconds: f64,
}

fn freeze_frame(
    toolbox: &mut ToolCall<'_>,
    parameters: FreezeFrameParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let requested_time = timestamp_from_seconds("time_in_seconds", parameters.time_in_seconds)?;
    let duration =
        positive_span_from_seconds("duration_in_seconds", parameters.duration_in_seconds)?;
    let project = toolbox.require_project()?;
    let (_, clip) = project.require_clip(clip_id)?;
    // A time copied from a view may miss the clip's edge by a rounding error.
    let tolerance = half_frame(project.settings().frame_rate);
    let at = [clip.timeline_start, clip.timeline_end()]
        .into_iter()
        .find(|edge| {
            requested_time
                .span_since(*edge)
                .or_else(|| edge.span_since(requested_time))
                .is_some_and(|gap| gap <= tolerance)
        })
        .unwrap_or(requested_time);
    let label = format!("Freeze the picture of clip {clip_id} at {at}");
    let created = toolbox.change_project(&label, |transaction| {
        Ok(transaction.execute(FreezeFrame::new(clip_id, at, duration))?)
    })?;
    let created_clips: Vec<ClipId> = created
        .iter()
        .filter_map(|object| match object {
            CreatedObject::Clip(created_clip_id) => Some(*created_clip_id),
            _ => None,
        })
        .collect();
    let Some(&still_id) = created_clips.first() else {
        return Err(missing_created_object("freeze frame").into());
    };
    let project = toolbox.require_project()?;
    let still = clip_details(project, still_id)?;
    let mut message = format!(
        "Clip {still_id} holds the picture of clip {clip_id} at {} s from {} s to {} s on the \
         timeline.",
        seconds_of(at),
        still.summary.timeline_start_in_seconds,
        still.summary.timeline_end_in_seconds
    );
    let mut details = vec![still];
    if let Some(&rest_id) = created_clips.get(1) {
        let rest = clip_details(project, rest_id)?;
        message.push_str(&format!(
            " The rest of the clip is clip {rest_id}, from {} s.",
            rest.summary.timeline_start_in_seconds
        ));
        details.push(rest);
    }
    message.push_str(&format!(
        " Later clips of the track moved {} s later.",
        seconds_in(duration)
    ));
    Ok(ToolOutput::message_with_details(message, &details))
}

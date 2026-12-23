//! Every tool, grouped by subject. Each submodule declares its tools with their
//! descriptions and parameter types, next to the code that runs them.

pub(crate) mod beat_tools;
pub(crate) mod blur_tools;
mod clip_operation_tools;
mod clip_property_tools;
mod common;
mod compositing_tools;
mod content_tools;
mod export_requests;
mod export_tools;
mod keyframe_tools;
mod media_tools;
mod picture_tools;
pub(crate) mod project_tools;
pub(crate) mod sound_effect_tools;
mod sound_mix_tools;
mod sound_tools;
pub(crate) mod speech_tools;
pub(crate) mod stabilization_tools;
mod subtitle_tools;
mod text_animation_parameters;
mod text_style_parameters;
mod text_style_tools;
mod timeline_tools;
mod transition_tools;

use crate::catalog::ToolEntry;

/// Every tool, in the order they are listed to Claude: project, media, timeline,
/// clip operations, clip properties, keyframes, content, compositing, transitions,
/// subtitles, speech, pictures, blur, stabilisation, sound, sound effects, beats,
/// export.
pub(crate) fn all_tools() -> Vec<ToolEntry> {
    let mut tools = project_tools::project_tools();
    tools.extend(media_tools::media_tools());
    tools.extend(timeline_tools::timeline_tools());
    tools.extend(clip_operation_tools::clip_operation_tools());
    tools.extend(clip_property_tools::clip_property_tools());
    tools.extend(keyframe_tools::keyframe_tools());
    tools.extend(content_tools::content_tools());
    tools.extend(compositing_tools::compositing_tools());
    tools.extend(text_style_tools::text_style_tools());
    tools.extend(transition_tools::transition_tools());
    tools.extend(subtitle_tools::subtitle_tools());
    tools.extend(speech_tools::speech_tools());
    tools.extend(picture_tools::picture_tools());
    tools.extend(blur_tools::blur_tools());
    tools.extend(stabilization_tools::stabilization_tools());
    tools.extend(sound_tools::sound_tools());
    tools.extend(sound_mix_tools::sound_mix_tools());
    tools.extend(sound_effect_tools::sound_effect_tools());
    tools.extend(beat_tools::beat_tools());
    tools.extend(export_tools::export_tools());
    tools
}

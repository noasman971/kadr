//! Mixing the sound of the whole timeline.
//!
//! Every audible clip (on a track that is not muted) has its sound made from
//! its [`ClipSoundRecipe`](crate::clip_sound::ClipSoundRecipe) (its range
//! decoded, retimed as it plays: backwards, along a speed curve or like a tape,
//! at exactly the clip's length, then its sound effects), then added into one
//! stereo buffer at the clip's position with the clip's volume (animated if it
//! has keyframes) and its sound fades. The preview's mixer
//! ([`crate::timeline_sound::TimelineSoundMixer`]) uses the same recipes and gain.

use kadr_core::clip::Clip;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_media::audio_buffer::{sample_index_at, span_of_sample_count};
use kadr_media::{AudioBuffer, MediaBackend};

use super::{ExportCancellation, ExportError};
use crate::clip_sound::clip_sound_recipe;

/// The mixed sound of the whole timeline, at the project's sample rate.
pub(crate) fn mix_timeline_sound(
    project: &Project,
    backend: &dyn MediaBackend,
    cancellation: &ExportCancellation,
) -> Result<AudioBuffer, ExportError> {
    let sample_rate = project.settings().audio_sample_rate_in_hertz;
    let timeline_end = Timestamp::ZERO + project.timeline().duration();
    let mut mix = AudioBuffer::silence(sample_rate, sample_index_at(timeline_end, sample_rate));

    let audible_tracks = project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| !track.is_muted);
    for track in audible_tracks {
        for clip in track.clips() {
            if cancellation.is_cancelled() {
                return Err(ExportError::Cancelled);
            }
            if let Some(recipe) = clip_sound_recipe(project, clip, sample_rate) {
                let first_sample = sample_index_at(clip.timeline_start, sample_rate);
                let clip_sound = recipe.render(backend)?;
                mix_clip_sound(&mut mix, &clip_sound, first_sample, clip);
            }
        }
    }
    mix.clamp_to_full_scale();
    Ok(mix)
}

/// Adds the clip's sound into the mix with its (possibly animated) volume.
fn mix_clip_sound(
    mix: &mut AudioBuffer,
    clip_sound: &AudioBuffer,
    first_sample: usize,
    clip: &Clip,
) {
    let sample_rate = mix.sample_rate_in_hertz();
    mix.mix_in(clip_sound, first_sample, clip_gain(clip, sample_rate));
}

/// The clip's gain at each of its samples (sample 0 is the clip's start): its
/// volume, animated or not, times its sound fades.
pub(crate) fn clip_gain(clip: &Clip, sample_rate: u32) -> impl Fn(usize) -> f32 + '_ {
    let volume = &clip.volume_multiplier;
    let is_animated = volume.is_animated();
    let constant_volume = volume.constant_value;
    let fades = clip.sound_fades.gain_curve(clip.timeline_duration());
    let has_fades = !fades.is_flat();
    let sample_rate_in_hertz = f64::from(sample_rate);
    move |sample_index| {
        let volume_gain = if is_animated {
            volume.value_at(span_of_sample_count(sample_index, sample_rate))
        } else {
            constant_volume
        };
        if has_fades {
            volume_gain * fades.gain_at_seconds(sample_index as f64 / sample_rate_in_hertz)
        } else {
            volume_gain
        }
    }
}

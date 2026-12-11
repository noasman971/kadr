//! Mixing the sound of the whole timeline.
//!
//! Every audible clip (on a track that is not muted) has its range of sound
//! decoded at its playback speed, at exactly the clip's length, then added into
//! one stereo buffer at the clip's position with the clip's volume (animated
//! if it has keyframes) and its sound fades. The preview's mixer
//! ([`crate::timeline_sound::TimelineSoundMixer`]) uses the same gain.
//!
//! A clip played backwards has its sound decoded forwards, then reversed; a
//! clip silenced when reversed has none. A clip following a speed curve has its
//! range decoded at normal speed, then retimed along the curve's exact
//! mapping, keeping its pitch, with the shared WSOLA of
//! [`kadr_media::time_stretch`], on every platform (decision record 0115).

use kadr_core::clip::{Clip, ClipContent, MediaSegment, PlaybackSpeed};
use kadr_core::project::Project;
use kadr_core::time::{TICKS_PER_SECOND, Timestamp};
use kadr_media::audio_buffer::{STEREO_CHANNEL_COUNT, sample_index_at, span_of_sample_count};
use kadr_media::time_stretch::stretch_stereo_along;
use kadr_media::{AudioBuffer, AudioSegmentRequest, MediaBackend, MediaError};

use super::{ExportCancellation, ExportError};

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
            if let Some(request) = sound_request_for(project, clip, sample_rate) {
                let first_sample = sample_index_at(clip.timeline_start, sample_rate);
                let clip_sound = request.decode(backend)?;
                mix_clip_sound(&mut mix, &clip_sound, first_sample, clip);
            }
        }
    }
    mix.clamp_to_full_scale();
    Ok(mix)
}

/// What to decode for a clip's sound, and how to turn it into the clip's.
/// Equal requests give equal sounds (the playback mixer keeps sounds by it).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClipSoundRequest {
    /// What the backend decodes.
    decoding: AudioSegmentRequest,
    /// How the decoded sound is turned into the clip's, or `None` when it is
    /// the clip's already (forwards, at one speed).
    retiming: Option<SoundRetiming>,
}

/// How a clip's decoded sound is retimed: the clip's range, which way and how
/// fast it plays, and the exact length of the result.
#[derive(Debug, Clone, PartialEq)]
struct SoundRetiming {
    segment: MediaSegment,
    output_samples_per_channel: usize,
}

impl ClipSoundRequest {
    /// The length of the clip's sound, in samples per channel.
    pub(crate) fn output_samples_per_channel(&self) -> usize {
        self.retiming
            .as_ref()
            .map_or(self.decoding.output_samples_per_channel, |retiming| {
                retiming.output_samples_per_channel
            })
    }

    /// Decodes the clip's sound.
    ///
    /// # Errors
    ///
    /// When the file's sound cannot be decoded.
    pub(crate) fn decode(&self, backend: &dyn MediaBackend) -> Result<AudioBuffer, MediaError> {
        let decoded = backend.decode_audio_segment(&self.decoding)?;
        let Some(retiming) = &self.retiming else {
            return Ok(decoded);
        };
        let sample_rate = self.decoding.output_sample_rate_in_hertz;
        let mut samples = decoded.interleaved_samples().to_vec();
        if retiming.segment.direction.is_reversed() {
            reverse_stereo_frames(&mut samples);
        }
        if !retiming.segment.has_constant_speed() {
            samples = stretch_stereo_along(
                &samples,
                sample_rate,
                retiming.output_samples_per_channel,
                |output_frame| {
                    decoded_frame_played_at(&retiming.segment, output_frame, sample_rate)
                },
            );
        }
        let mut sound = AudioBuffer::from_interleaved_stereo(sample_rate, samples);
        sound.resize(retiming.output_samples_per_channel);
        Ok(sound)
    }
}

/// Where, in the sound decoded at normal speed from the start of the range
/// (reversed first when played backwards), the clip plays at its sample
/// `output_frame`: the file played so far, in samples.
fn decoded_frame_played_at(segment: &MediaSegment, output_frame: usize, sample_rate: u32) -> f64 {
    let time_in_clip =
        output_frame as i128 * i128::from(TICKS_PER_SECOND) / i128::from(sample_rate.max(1));
    let played_ticks = segment.played_offset_continued_at(time_in_clip);
    played_ticks as f64 * f64::from(sample_rate) / TICKS_PER_SECOND as f64
}

/// Reverses the order of interleaved stereo frames, keeping each frame's
/// left and right samples in place.
fn reverse_stereo_frames(samples: &mut [f32]) {
    let (frames, _) = samples.as_chunks_mut::<STEREO_CHANNEL_COUNT>();
    frames.reverse();
}

/// What to decode for this clip, or `None` if the clip has no sound (or plays
/// backwards silenced).
pub(crate) fn sound_request_for(
    project: &Project,
    clip: &Clip,
    sample_rate: u32,
) -> Option<ClipSoundRequest> {
    let ClipContent::Media(segment) = &clip.content else {
        return None;
    };
    if !segment.direction.plays_sound() {
        return None;
    }
    let media_asset = project.media_asset(segment.media_asset_id)?;
    if !media_asset.description.has_audio() {
        return None;
    }
    // Start and end positions are rounded the same way for every clip, so two
    // clips placed end to end leave no gap and no overlap between their sounds.
    let first_sample = sample_index_at(clip.timeline_start, sample_rate);
    let end_sample = sample_index_at(clip.timeline_end(), sample_rate);
    let output_samples_per_channel = end_sample.saturating_sub(first_sample);
    let mut decoding = AudioSegmentRequest {
        file_path: media_asset.description.file_path.clone(),
        source_start: segment.source_start,
        source_end: segment.source_end,
        speed: segment.speed,
        output_sample_rate_in_hertz: sample_rate,
        output_samples_per_channel,
    };
    if !segment.has_constant_speed() {
        // Decoded at normal speed, then retimed along the curve.
        decoding.speed = PlaybackSpeed::NORMAL;
        decoding.output_samples_per_channel =
            sample_index_at(Timestamp::ZERO + segment.source_span(), sample_rate);
    }
    let retiming =
        (segment.direction.is_reversed() || !segment.has_constant_speed()).then(|| SoundRetiming {
            segment: segment.clone(),
            output_samples_per_channel,
        });
    Some(ClipSoundRequest { decoding, retiming })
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

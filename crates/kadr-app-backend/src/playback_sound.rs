//! The open project's sound while it plays (decision records 0022 and 0049).
//!
//! A front end plays the edit with the sound as its clock: it asks for the
//! timeline's sound a second at a time, a little ahead, and plays each piece
//! at an exact moment. Both apps answer those requests here, with the engine's
//! [`TimelineSoundMixer`], which mixes any range exactly as the export does
//! (each clip's decoding, speed and sound effects, its volume and fades) and
//! keeps recently decoded clips, so playing again does not decode again.

use std::sync::Mutex;

use kadr_core::project::Project;
use kadr_engine::timeline_sound::TimelineSoundMixer;
use kadr_media::MediaBackend;

use crate::binary_messages::encode_sound;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::lock_shared;

/// The most samples per channel one request is answered with: thirty seconds
/// at 48 kHz. Playback asks for a second at a time.
pub const LONGEST_SOUND_REQUEST_IN_SAMPLES: u32 = 48_000 * 30;

/// Mixes ranges of the open project's sound, keeping decoded clips between
/// requests. Shared by the requests of one app, which take turns.
#[derive(Default)]
pub struct PlaybackSound {
    mixer: Mutex<TimelineSoundMixer>,
}

impl PlaybackSound {
    /// A mixer with nothing decoded yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// `sample_count` samples per channel of `project`'s mixed sound from
    /// sample `first_sample` (at the project's sample rate, counted from the
    /// start of the timeline), encoded as the front ends read it
    /// ([`crate::binary_messages`]: interleaved stereo `f32`). Past the end of
    /// the timeline it is silence. At most
    /// [`LONGEST_SOUND_REQUEST_IN_SAMPLES`] are answered.
    ///
    /// Blocks while the clips heard for the first time are decoded: call it
    /// from a blocking task.
    ///
    /// # Errors
    ///
    /// When the sound of a clip in the range cannot be decoded.
    pub fn mix_range(
        &self,
        project: &Project,
        backend: &dyn MediaBackend,
        first_sample: u64,
        sample_count: u32,
    ) -> CommandResult<Vec<u8>> {
        let first_sample = usize::try_from(first_sample).map_err(CommandError::internal)?;
        let sample_count = sample_count.min(LONGEST_SOUND_REQUEST_IN_SAMPLES) as usize;
        let sound = lock_shared(&self.mixer)
            .mix_range(project, backend, first_sample, sample_count)
            .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error))?;
        Ok(encode_sound(&sound))
    }
}

//! The waveforms the timelines draw on sound clips: each file's is computed
//! once, then kept while the app runs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kadr_core::media_asset::MediaAssetDescription;
use kadr_engine::MediaBackend;
use kadr_engine::media_overview::compute_waveform_peaks;

use crate::binary_messages::encode_waveform;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::lock_shared;

/// Waveforms describe each second with this many peaks: one per 10 ms.
const WAVEFORM_PEAKS_PER_SECOND: u32 = 100;

/// The encoded waveforms made so far, by file.
#[derive(Debug, Default)]
pub struct Waveforms {
    encoded_by_file: Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>,
    /// Held while a waveform is made: reading several whole files at once would
    /// take the processor from the preview, and a file asked twice is read once.
    making: Mutex<()>,
}

impl Waveforms {
    /// The waveform of the file `description` describes, as
    /// [`encode_waveform`] writes it. Reads the whole sound the first time:
    /// call it from a blocking task.
    ///
    /// # Errors
    ///
    /// When the file has no sound or cannot be read.
    pub fn encoded_waveform_of(
        &self,
        backend: &dyn MediaBackend,
        description: &MediaAssetDescription,
    ) -> CommandResult<Arc<Vec<u8>>> {
        if let Some(encoded) = self.kept(description) {
            return Ok(encoded);
        }
        let _one_at_a_time = lock_shared(&self.making);
        if let Some(encoded) = self.kept(description) {
            return Ok(encoded);
        }
        let waveform = compute_waveform_peaks(backend, description, WAVEFORM_PEAKS_PER_SECOND)
            .map_err(|error| {
                CommandError::new(ErrorCode::PreviewFailed, error)
                    .about_file(&description.file_path)
            })?;
        let encoded = Arc::new(encode_waveform(&waveform));
        lock_shared(&self.encoded_by_file)
            .insert(description.file_path.clone(), Arc::clone(&encoded));
        Ok(encoded)
    }

    fn kept(&self, description: &MediaAssetDescription) -> Option<Arc<Vec<u8>>> {
        lock_shared(&self.encoded_by_file)
            .get(&description.file_path)
            .cloned()
    }
}

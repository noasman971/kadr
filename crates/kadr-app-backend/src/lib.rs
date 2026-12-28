//! # kadr-app-backend — the back end Kadr's apps share
//!
//! The desktop app (`kadr-desktop`) and the mobile app (`kadr-mobile`) both
//! **own the project** in their Rust back end and answer their front ends with
//! project views; the front ends send user gestures back as edit requests
//! (decision records 0022 and 0047). This crate is that editing layer, written
//! once for both:
//!
//! - [`open_project`]: the project being edited, saved after every change;
//! - [`project_writer`]: the thread that writes it to its file, just after each
//!   change (decision record 0076);
//! - [`known_files`]: which of its files are on the disk, for the view to say
//!   those missing without waiting for a disk that sleeps;
//! - [`editing`]: the edit requests and the rules each one follows, one undo
//!   step per gesture;
//! - [`project_view`]: the description of the project a front end draws (the
//!   desktop's `src/lib/api/types.ts` mirrors it, and the mobile front end
//!   imports that file), with [`sound_view`] for a clip's sound effects and
//!   beats;
//! - [`blur_overlay`]: what the preview draws on top of a blurred clip, and
//!   [`title_overlay`] where a title's box is;
//! - [`text_library`]: the templates, letterings, animations and fonts a title
//!   tool offers, with their moving tiles, and the looks the user saved;
//! - [`ready_looks`]: Kadr's own looks on the clip's own frame, to choose from
//!   (decision record 0158);
//! - [`tracking_job`] and [`blur_results`]: following a box drawn on the
//!   preview in the background, for a new tracked blur or the correction of
//!   one, and adding the result to the project it started on;
//! - [`stabilization_job`] and [`stabilization_results`]: measuring the
//!   camera's motion through a clip in the background, to steady it, and
//!   adding the result to the project it started on;
//! - [`export_job`]: the export running in the background;
//! - [`copy_estimate`]: what an export would copy without encoding it again, said
//!   before it starts (decision record 0160);
//! - [`loudness_jobs`]: measuring how loud clips sound in the background, and
//!   bringing them to a loudness target (decision record 0086);
//! - [`silence_search`]: looking for a clip's silences in the background,
//!   before they are cut out (decision record 0051);
//! - [`beat_jobs`]: finding a clip's beats in the background and keeping
//!   them as markers (decision record 0112);
//! - [`playback_sound`]: the timeline's sound while it plays, mixed as the
//!   export mixes it;
//! - [`binary_messages`]: the byte layouts of pictures and sound sent to the
//!   front ends;
//! - [`media_workers`]: the threads owning decoders (the preview, the
//!   thumbnails);
//! - [`trial_edit`]: the project as an edit not made yet would leave it, for
//!   the preview to follow a finger;
//! - [`waveforms`]: the waveforms drawn on sound clips, each made once;
//! - [`command_error`]: failures, as the front ends receive them;
//! - `speech_jobs` (with the `speech` feature): automatic subtitles in the
//!   background, each app choosing where its speech models live;
//! - `sound_search` and `sound_files` (with the `sound-search` feature): music
//!   and sound effects looked for on the internet, listened to, fetched and
//!   added to the project with the credit they ask for (decision record 0156);
//! - `video_sounds` (with it): the sound of a YouTube video whose link was given,
//!   read by yt-dlp on a computer and by the app itself on a phone, turned into
//!   MP3 and added the same way (decision records 0161 and 0162).
//!
//! It depends on the engine only, without a media backend of its own: each app
//! picks its platform's (FFmpeg on a computer, MediaCodec on Android). The
//! `speech` feature adds the automatic subtitles (both apps turn it on since
//! decision 0125), the `sound-search` feature the search for sounds, the `claude`
//! feature the undo history shared with Claude's tools (the desktop only).
//! Interface work (windows, dialogs, Tauri commands) stays in the apps.

pub mod beat_jobs;
pub mod binary_messages;
pub mod blur_overlay;
pub mod blur_results;
pub mod command_error;
pub mod copy_estimate;
pub mod editing;
pub mod export_job;
#[cfg(test)]
mod generated_projects;
pub mod known_files;
pub mod loudness_jobs;
pub mod media_workers;
pub mod open_project;
pub mod playback_sound;
pub mod project_view;
#[cfg(test)]
mod project_view_reference;
pub mod project_writer;
pub mod ready_looks;
pub mod silence_search;
#[cfg(feature = "sound-search")]
pub mod sound_files;
#[cfg(feature = "sound-search")]
pub mod sound_search;
pub mod sound_view;
#[cfg(feature = "speech")]
pub mod speech_jobs;
pub mod stabilization_job;
pub mod stabilization_results;
pub mod text_library;
pub mod title_overlay;
pub mod tracking_job;
pub mod trial_edit;
#[cfg(feature = "sound-search")]
pub mod video_sounds;
pub mod waveforms;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks a mutex shared with blocking tasks, taking it over if a task panicked.
pub fn lock_shared<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

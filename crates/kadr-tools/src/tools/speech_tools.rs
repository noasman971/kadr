//! Speech tools: subtitles made from what is said, on this computer
//! (decision record 0057).
//!
//! `transcribe_speech` starts a background task (`transcription_tasks.rs`) and
//! answers at once. When it ends, the toolbox adds the cues to the project as
//! one undo step, like tracking analyses. The recognition model is downloaded
//! only when Claude passes `allow_model_download`, after asking the user.

use kadr_core::ids::TrackId;
use kadr_core::time::TimeRange;
use kadr_core::timeline::TrackKind;
use kadr_engine::automatic_subtitles::{
    MODEL_SOURCE_DESCRIPTION, SpeechModel, SpeechModelStore, TranscriptDestination,
    TranscriptionRequest, TranscriptionStage, default_maximum_characters_per_cue,
    is_known_language, transcribed_range_of,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::{seconds_of, timestamp_from_seconds};
use crate::toolbox::ToolCall;
use crate::tools::picture_tools::ensure_project_media_readable;
use crate::transcription_tasks::{
    FinishedTranscription, TranscriptionTaskRequest, TranscriptionTaskStage,
    TranscriptionTaskState, TranscriptionTaskStatus, TranscriptionTasks,
};

/// The speech tools.
pub(crate) fn speech_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "transcribe_speech",
            "Make subtitles from the speech",
            TRANSCRIBE_SPEECH_DESCRIPTION,
            ToolEffect::ChangesProject,
            transcribe_speech,
        ),
        declare_tool(
            TRANSCRIPTION_STATUS_TOOL_NAME,
            "Follow a transcription",
            GET_TRANSCRIPTION_STATUS_DESCRIPTION,
            ToolEffect::ReadsOnly,
            get_transcription_status,
        ),
        declare_tool(
            "cancel_transcription",
            "Cancel a transcription",
            CANCEL_TRANSCRIPTION_DESCRIPTION,
            ToolEffect::ChangesProject,
            cancel_transcription,
        ),
    ]
}

/// The name of the status tool, whose answers need no background notice.
pub(crate) const TRANSCRIPTION_STATUS_TOOL_NAME: &str = "get_transcription_status";

/// The shortest and longest cue a caller may ask for, in characters.
const CHARACTERS_PER_CUE_RANGE: (u32, u32) = (10, 200);

// ----- transcribe_speech -----

const TRANSCRIBE_SPEECH_DESCRIPTION: &str = "\
Makes subtitles from what is said in the project: Kadr mixes the timeline's sound (as the export \
hears it) and recognises the speech ON THIS COMPUTER with whisper.cpp. Nothing is sent anywhere.

The recognition model is downloaded once, from huggingface.co (ggerganov/whisper.cpp): \
\"fast\" 60 MB, \"balanced\" 190 MB (default), \"accurate\" 574 MB. If it is not on the computer \
yet, this tool refuses and says so: ASK THE USER whether to download it (say the size and the \
source), then call again with allow_model_download: true.

It runs in the background: this tool answers at once with a task_id (\"speech-1\"). Call \
get_transcription_status with it every 10 s or so; a minute of speech takes about 5 s (fast), \
15 s (balanced) or 45 s (accurate). When it ends, the cues are added to the project in one undo \
step: on a new subtitle track (default), or replacing the cues of track_id over the range. Then \
check them with list_subtitles, fix words with edit_subtitles and the look with \
set_subtitle_style.

Until it ends, leave the sound where it is, or no cue is added and the task fails. Do not move, \
cut, trim, add or remove a clip with sound (a sound file, or a video with sound) on a track that \
is not muted, nor change its speed: move_clip, split_clip, trim_clip, set_clip_speed, add_clip, \
remove_clip, remove_track, remove_silences, and undo or redo of such changes. The user's changes \
in the app count too, and so does muting or unmuting a track that holds such clips. Do not open \
or create a project either (open_project, even of the same file, or create_project). Volumes, \
pictures, effects, titles and subtitles may change meanwhile, except the track given as \
track_id: do not remove it (the task would fail), and leave its cues over the range alone, as \
they are replaced when the task ends, edits made meanwhile included.

Give language when it is known (\"fr\", \"en\"…): it is surer than detecting it.

Example: {\"language\": \"fr\"}";

/// The recognition model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ModelParameter {
    /// 60 MB, quickest, rough.
    Fast,
    /// 190 MB, good French and English.
    Balanced,
    /// 574 MB, best, about three times slower than balanced.
    Accurate,
}

impl ModelParameter {
    fn model(self) -> SpeechModel {
        match self {
            Self::Fast => SpeechModel::Fast,
            Self::Balanced => SpeechModel::Balanced,
            Self::Accurate => SpeechModel::Accurate,
        }
    }
}

/// Parameters of `transcribe_speech`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TranscribeSpeechParameters {
    /// The spoken language, as a two-letter code: "fr", "en", "es", "de"… Omit it to detect
    /// the language from the sound.
    language: Option<String>,
    /// "fast", "balanced" (default) or "accurate".
    model: Option<ModelParameter>,
    /// Where to start on the timeline, in seconds. Default 0.
    start_time_in_seconds: Option<f64>,
    /// Where to stop on the timeline, in seconds. Default: the end of the timeline.
    end_time_in_seconds: Option<f64>,
    /// A subtitle track (from get_timeline or list_subtitles) whose cues over the range are
    /// replaced by the new ones. Omit it to make a new subtitle track.
    track_id: Option<u64>,
    /// The longest a cue may be, in characters (10 to 200), cut between words. Default 84
    /// (two lines) on landscape canvases, 42 on vertical ones.
    maximum_characters_per_cue: Option<u32>,
    /// true once the user agreed to download the model from huggingface.co. Needed only when
    /// the model is not on this computer yet.
    allow_model_download: Option<bool>,
}

/// The answer of `transcribe_speech`.
#[derive(Debug, Serialize)]
struct TranscriptionStartedView {
    task_id: String,
    model: &'static str,
    language: String,
    start_time_in_seconds: f64,
    end_time_in_seconds: f64,
    replaces_cues_of_track_id: Option<u64>,
    downloads_model_first_in_megabytes: Option<u64>,
}

fn transcribe_speech(
    toolbox: &mut ToolCall<'_>,
    parameters: TranscribeSpeechParameters,
) -> Result<ToolOutput, ToolError> {
    let project = toolbox.require_project()?;
    ensure_project_media_readable(toolbox, project)?;
    let model = parameters
        .model
        .map_or(SpeechModel::DEFAULT, ModelParameter::model);
    let language = parameters
        .language
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(str::to_ascii_lowercase);
    if let Some(code) = &language
        && (code == "auto" || !is_known_language(code))
    {
        return Err(ToolError::new(format!(
            "\"{code}\" is not a language code the speech model knows: give a two-letter code \
             such as \"fr\", \"en\" or \"es\", or omit language to detect it"
        )));
    }
    let range = requested_range(&parameters)?;
    let range =
        transcribed_range_of(project, range).map_err(|error| ToolError::new(error.to_string()))?;
    let maximum_characters_per_cue = match parameters.maximum_characters_per_cue {
        Some(count) => {
            let (lowest, highest) = CHARACTERS_PER_CUE_RANGE;
            if !(lowest..=highest).contains(&count) {
                return Err(ToolError::new(format!(
                    "maximum_characters_per_cue must be from {lowest} to {highest}"
                )));
            }
            count
        }
        None => default_maximum_characters_per_cue(project),
    };
    let destination = match parameters.track_id {
        None => TranscriptDestination::NewTrack {
            track_name: None,
            style: None,
        },
        Some(raw_track_id) => {
            let track_id = TrackId::from_raw(raw_track_id);
            let track = project.require_track(track_id)?;
            if track.kind != TrackKind::Subtitle {
                return Err(ToolError::new(format!(
                    "track {track_id} is not a subtitle track; give a subtitle track's id \
                     (list_subtitles) or omit track_id to make a new one"
                )));
            }
            TranscriptDestination::ReplaceOnTrack(track_id)
        }
    };
    let model_store =
        SpeechModelStore::for_this_computer().map_err(|error| ToolError::new(error.to_string()))?;
    let needs_download = model_store.downloaded_path(model).is_none();
    if needs_download && parameters.allow_model_download != Some(true) {
        return Err(ToolError::new(format!(
            "the \"{model}\" speech model is not on this computer yet. Ask the user whether Kadr \
             may download it: {} MB, once, from {MODEL_SOURCE_DESCRIPTION}; speech is then \
             recognised on the computer and nothing is sent. If they agree, call \
             transcribe_speech again with allow_model_download: true (or choose \"fast\", 60 MB)",
            model.size_in_megabytes()
        )));
    }
    let session = toolbox.require_project_session()?;
    let project_opening = session.opening_identity();
    let project_file = session.file_path().to_path_buf();
    let snapshot = project.clone();
    let backend = toolbox.shared_backend();
    let task_id = toolbox.transcription_tasks_mut().start(
        TranscriptionTaskRequest {
            project: snapshot,
            project_opening,
            project_file,
            model_store,
            model,
            transcription: TranscriptionRequest {
                model_path: Default::default(),
                language: language.clone(),
                range: Some(range),
                maximum_characters_per_cue: Some(maximum_characters_per_cue),
            },
            destination: destination.clone(),
        },
        backend,
    )?;
    let view = TranscriptionStartedView {
        task_id: task_id.clone(),
        model: model.name(),
        language: language.clone().unwrap_or_else(|| "detected".to_string()),
        start_time_in_seconds: seconds_of(range.start()),
        end_time_in_seconds: seconds_of(range.end()),
        replaces_cues_of_track_id: match destination {
            TranscriptDestination::ReplaceOnTrack(track_id) => Some(track_id.raw()),
            TranscriptDestination::NewTrack { .. } => None,
        },
        downloads_model_first_in_megabytes: needs_download.then(|| model.size_in_megabytes()),
    };
    let download_note = if needs_download {
        format!(
            " The model ({} MB) is downloaded first.",
            model.size_in_megabytes()
        )
    } else {
        String::new()
    };
    Ok(ToolOutput::message_with_details(
        format!(
            "Started {task_id}: transcribing {:.1}–{:.1} s of the timeline on this computer with \
             the {model} model.{download_note} Call get_transcription_status with this task_id \
             every 10 s or so; the cues are added to the project when it ends (one undo step).",
            view.start_time_in_seconds, view.end_time_in_seconds
        ),
        &view,
    ))
}

/// The range the parameters name, if any.
fn requested_range(
    parameters: &TranscribeSpeechParameters,
) -> Result<Option<TimeRange>, ToolError> {
    if parameters.start_time_in_seconds.is_none() && parameters.end_time_in_seconds.is_none() {
        return Ok(None);
    }
    let start = timestamp_from_seconds(
        "start_time_in_seconds",
        parameters.start_time_in_seconds.unwrap_or(0.0),
    )?;
    let end = match parameters.end_time_in_seconds {
        Some(seconds) => timestamp_from_seconds("end_time_in_seconds", seconds)?,
        None => kadr_core::time::Timestamp::from_ticks(u64::MAX / 2),
    };
    TimeRange::new(start, end)
        .map(Some)
        .ok_or_else(|| ToolError::new("end_time_in_seconds must be after start_time_in_seconds"))
}

// ----- get_transcription_status -----

const GET_TRANSCRIPTION_STATUS_DESCRIPTION: &str = "\
Says where transcriptions started by transcribe_speech stand: running (with what it is doing and \
the percentage), added (the subtitle track and how many cues), failed (why) or cancelled. \
Without task_id, every transcription since Kadr started.

Example: {\"task_id\": \"speech-1\"}";

/// Parameters of `get_transcription_status`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetTranscriptionStatusParameters {
    /// The task, from transcribe_speech. Omit it for every task.
    task_id: Option<String>,
}

/// One task, for Claude.
#[derive(Debug, Serialize)]
struct TranscriptionTaskView {
    task_id: String,
    model: &'static str,
    /// "running", "added", "failed" or "cancelled".
    state: &'static str,
    /// While running: "downloading_model", "loading_model", "mixing_sound" or
    /// "recognising_speech".
    #[serde(skip_serializing_if = "Option::is_none")]
    stage: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    percent_done: Option<u32>,
    elapsed_in_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    track_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cue_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

fn task_view(status: &TranscriptionTaskStatus) -> TranscriptionTaskView {
    let mut view = TranscriptionTaskView {
        task_id: status.task_id.clone(),
        model: status.model.name(),
        state: "running",
        stage: None,
        percent_done: None,
        elapsed_in_seconds: (status.elapsed.as_secs_f64() * 10.0).round() / 10.0,
        track_id: None,
        cue_count: None,
        language: None,
        reason: None,
    };
    match &status.state {
        TranscriptionTaskState::Running { stage, fraction } => {
            view.stage = Some(stage_name(*stage));
            view.percent_done = Some((fraction.clamp(0.0, 1.0) * 100.0).round() as u32);
        }
        // Added at the start of the next call: as good as added for Claude.
        TranscriptionTaskState::Transcribed { transcript, .. } => {
            view.stage = Some("adding_cues");
            view.cue_count = Some(transcript.cues.len());
            view.language = Some(transcript.language.clone());
        }
        TranscriptionTaskState::Applied {
            track_id,
            cue_count,
            language,
            ..
        } => {
            view.state = "added";
            view.track_id = track_id.map(TrackId::raw);
            view.cue_count = Some(*cue_count);
            view.language = Some(language.clone());
        }
        TranscriptionTaskState::Failed { reason } => {
            view.state = "failed";
            view.reason = Some(reason.clone());
        }
        TranscriptionTaskState::Cancelled => view.state = "cancelled",
    }
    view
}

fn stage_name(stage: TranscriptionTaskStage) -> &'static str {
    match stage {
        TranscriptionTaskStage::DownloadingModel => "downloading_model",
        TranscriptionTaskStage::Transcribing(TranscriptionStage::LoadingModel) => "loading_model",
        TranscriptionTaskStage::Transcribing(TranscriptionStage::MixingSound) => "mixing_sound",
        TranscriptionTaskStage::Transcribing(TranscriptionStage::RecognisingSpeech) => {
            "recognising_speech"
        }
    }
}

fn task_message(view: &TranscriptionTaskView) -> String {
    match view.state {
        "added" => match (view.track_id, view.cue_count) {
            (Some(track_id), Some(cue_count)) => format!(
                "{} finished: {cue_count} cue(s) are on subtitle track {track_id}. Check them with \
                 list_subtitles (track_id {track_id}) and fix words with edit_subtitles.",
                view.task_id
            ),
            _ => format!(
                "{} finished: no speech was found; nothing changed.",
                view.task_id
            ),
        },
        "failed" => format!(
            "{} failed: {}",
            view.task_id,
            view.reason.as_deref().unwrap_or("unknown reason")
        ),
        "cancelled" => format!("{} was cancelled; nothing changed.", view.task_id),
        _ => format!(
            "{} is {} ({} %). Ask again in about 10 s.",
            view.task_id,
            view.stage.unwrap_or("running").replace('_', " "),
            view.percent_done.unwrap_or(0)
        ),
    }
}

fn get_transcription_status(
    toolbox: &mut ToolCall<'_>,
    parameters: GetTranscriptionStatusParameters,
) -> Result<ToolOutput, ToolError> {
    match &parameters.task_id {
        Some(task_id) => {
            let view = task_view(&toolbox.transcription_tasks().status(task_id)?);
            Ok(ToolOutput::message_with_details(task_message(&view), &view))
        }
        None => {
            let views: Vec<TranscriptionTaskView> = toolbox
                .transcription_tasks()
                .all_statuses()
                .iter()
                .map(task_view)
                .collect();
            let message = match views.len() {
                0 => "No transcription was started since Kadr started. Start one with \
                      transcribe_speech."
                    .to_string(),
                count => format!("{count} transcription(s) since Kadr started."),
            };
            Ok(ToolOutput::message_with_details(message, &views))
        }
    }
}

// ----- cancel_transcription -----

const CANCEL_TRANSCRIPTION_DESCRIPTION: &str = "\
Stops a running transcription (and its model download, whose part received is kept: the next \
download of that model continues it); nothing is added to the project. A transcription already \
added is not undone: use undo for that.

Example: {\"task_id\": \"speech-1\"}";

/// Parameters of `cancel_transcription`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CancelTranscriptionParameters {
    /// The task, from transcribe_speech.
    task_id: String,
}

fn cancel_transcription(
    toolbox: &mut ToolCall<'_>,
    parameters: CancelTranscriptionParameters,
) -> Result<ToolOutput, ToolError> {
    let status = toolbox.transcription_tasks().cancel(&parameters.task_id)?;
    let message = match status.state {
        TranscriptionTaskState::Applied {
            track_id: Some(track_id),
            ..
        } => format!(
            "{} had already finished: its cues are on subtitle track {track_id}. Use undo if \
             they are not wanted.",
            status.task_id
        ),
        TranscriptionTaskState::Failed { reason } => {
            format!("{} had already failed: {reason}", status.task_id)
        }
        _ => format!(
            "{} is cancelled; nothing is added to the project.",
            status.task_id
        ),
    };
    Ok(ToolOutput::text(message))
}

// ----- Adding finished transcriptions to the project -----

/// Stops the transcriptions whose cues were not added yet, and names each, as
/// `speech-1 (a transcription of "trip.kadr")`
/// ([`crate::KadrToolbox::stop_unfinished_analyses`]).
pub(crate) fn stop_unfinished_transcriptions(tasks: &TranscriptionTasks) -> Vec<String> {
    tasks
        .stop_unfinished()
        .into_iter()
        .map(|stopped| {
            format!(
                "{} (a transcription of \"{}\")",
                stopped.task_id,
                stopped.project_file.display()
            )
        })
        .collect()
}

/// Adds every finished transcription to the open project, each as one undo
/// step, and returns a sentence about each for Claude.
pub(crate) fn add_finished_transcriptions_to_project(toolbox: &mut ToolCall<'_>) -> Vec<String> {
    let finished = toolbox.transcription_tasks().finished_transcriptions();
    finished
        .into_iter()
        .map(|transcription| {
            let (outcome, notice) = match add_finished_transcription(toolbox, &transcription) {
                Ok(track_id) => {
                    let cue_count = transcription.transcript.cues.len();
                    let notice = match track_id {
                        Some(track_id) => format!(
                            "{} finished: {cue_count} subtitle cue(s) are on track {track_id} \
                             (see get_transcription_status, list_subtitles).",
                            transcription.task_id
                        ),
                        None => format!(
                            "{} finished: no speech was found; nothing changed.",
                            transcription.task_id
                        ),
                    };
                    (
                        TranscriptionTaskState::Applied {
                            track_id,
                            cue_count: if track_id.is_some() { cue_count } else { 0 },
                            language: transcription.transcript.language.clone(),
                            duration: transcription.duration,
                        },
                        notice,
                    )
                }
                Err(error) => {
                    let reason = format!(
                        "the transcription finished but its cues could not be added to the \
                         project: {error}"
                    );
                    let notice = format!("{} failed: {reason}.", transcription.task_id);
                    (TranscriptionTaskState::Failed { reason }, notice)
                }
            };
            toolbox
                .transcription_tasks()
                .record_outcome(transcription.task_number, outcome);
            notice
        })
        .collect()
}

fn add_finished_transcription(
    toolbox: &mut ToolCall<'_>,
    transcription: &FinishedTranscription,
) -> Result<Option<TrackId>, ToolError> {
    let session = toolbox.require_project_session()?;
    // A renamed project, or one saved under another name, is the same project;
    // one opened again is another opening, whose ids may name other tracks.
    if session.opening_identity() != transcription.project_opening {
        return Err(ToolError::new(format!(
            "the project \"{}\" was closed or opened again before the transcription ended. \
             Call transcribe_speech again on the project open now",
            transcription.project_file.display()
        )));
    }
    let transcript = &transcription.transcript;
    if transcript.cues.is_empty() {
        return Ok(None);
    }
    // The cues are times of the copy transcribed: a ripple delete or a silence
    // removal since then would put every cue after it on other words.
    transcription
        .sound_layout
        .check_unchanged_in(toolbox.require_project()?)
        .map_err(|error| ToolError::new(error.to_string()))?;
    let label = format!(
        "Add {} subtitle cue(s) transcribed from the speech",
        transcript.cues.len()
    );
    let added = toolbox.change_project(&label, |transaction| {
        Ok(kadr_engine::automatic_subtitles::add_transcript_to_project(
            transaction,
            transcript,
            &transcription.destination,
        )?)
    })?;
    Ok(added.map(|added| added.track_id))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use kadr_core::subtitle::TimedSubtitleCue;
    use kadr_core::time::{TimeRange, Timestamp};
    use kadr_engine::FfmpegBackend;
    use kadr_engine::automatic_subtitles::{SoundLayout, Transcript};
    use kadr_engine::project_files::load_project_file;
    use serde_json::{Value, json};

    use crate::{AllowedFolders, KadrToolbox, ToolOutput};

    /// The JSON details of a successful answer.
    fn details_of(output: &ToolOutput) -> Value {
        let text = output.all_text();
        assert!(!output.is_error, "{text}");
        let (_, json_text) = text.split_once("\n\n").unwrap();
        serde_json::from_str(json_text).unwrap()
    }

    /// A toolbox on a project file with 11 s of speech two seconds in, and that
    /// clip's id.
    fn toolbox_with_speech(folder: &Path) -> (KadrToolbox, PathBuf, u64) {
        let speech = folder.join("jfk.ogg");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/speech/jfk.ogg"),
            &speech,
        )
        .unwrap();
        let mut toolbox = KadrToolbox::new(
            AllowedFolders::new([folder.to_path_buf()]),
            Arc::new(FfmpegBackend::new().unwrap()),
        );
        details_of(&toolbox.call_tool(
            "create_project",
            json!({ "file_path": folder.join("edit.kadr") }),
        ));
        // The path as the session holds it: on CI the temporary folder has a
        // short name (`RUNNER~1`), which the session stores in its long form.
        let project_file = toolbox.file_mode_project_file().unwrap().to_path_buf();
        let imported = toolbox.call_tool("import_media", json!({ "file_paths": [speech] }));
        let media_id = details_of(&imported)[0]["media_id"].as_u64().unwrap();
        let added = toolbox.call_tool(
            "add_clip",
            json!({ "media_id": media_id, "start_time_in_seconds": 2.0 }),
        );
        let clip_id = details_of(&added)["clip_id"].as_u64().unwrap();
        (toolbox, project_file, clip_id)
    }

    /// What a transcription of that project could find.
    fn transcript() -> Transcript {
        Transcript {
            cues: vec![TimedSubtitleCue {
                start: Timestamp::from_milliseconds(2_400),
                end: Timestamp::from_milliseconds(4_000),
                text: "And so, my fellow Americans".to_string(),
            }],
            language: "en".to_string(),
            range: TimeRange::new(Timestamp::ZERO, Timestamp::from_whole_seconds(13)).unwrap(),
        }
    }

    fn subtitle_track_count(project_file: &Path) -> usize {
        load_project_file(project_file)
            .unwrap()
            .timeline()
            .subtitle_tracks()
            .count()
    }

    /// What a transcription starting now on the project open in `toolbox`
    /// records: the opening, its file and where its sound is.
    struct StartedTranscription {
        opening: u64,
        project_file: PathBuf,
        heard: SoundLayout,
    }

    impl StartedTranscription {
        fn of_the_open_project(toolbox: &KadrToolbox) -> Self {
            let project_file = toolbox.file_mode_project_file().unwrap().to_path_buf();
            Self {
                opening: toolbox.file_mode_opening_identity().unwrap(),
                heard: SoundLayout::of(&load_project_file(&project_file).unwrap()),
                project_file,
            }
        }

        /// Ends it with `transcript()`, to be added at the next call; returns
        /// its identifier.
        fn end(self, toolbox: &mut KadrToolbox) -> String {
            toolbox
                .transcription_tasks_for_tests()
                .add_transcribed_for_tests(
                    self.opening,
                    self.project_file,
                    self.heard,
                    transcript(),
                )
        }
    }

    #[test]
    fn cues_are_added_when_the_sound_did_not_move() {
        let folder = tempfile::tempdir().unwrap();
        let (mut toolbox, project_file, _) = toolbox_with_speech(folder.path());
        let task_id = StartedTranscription::of_the_open_project(&toolbox).end(&mut toolbox);

        let status = toolbox.call_tool("get_transcription_status", json!({ "task_id": task_id }));
        let status = details_of(&status);
        assert_eq!(status["state"], "added", "{status}");
        assert_eq!(status["cue_count"], 1);
        assert_eq!(subtitle_track_count(&project_file), 1);
    }

    #[test]
    fn cues_are_refused_when_the_speech_moved_during_the_transcription() {
        let folder = tempfile::tempdir().unwrap();
        let (mut toolbox, project_file, clip_id) = toolbox_with_speech(folder.path());
        let started = StartedTranscription::of_the_open_project(&toolbox);
        // Claude moves the speech a second earlier while it is transcribed.
        let moved = toolbox.call_tool(
            "move_clip",
            json!({ "clip_id": clip_id, "start_time_in_seconds": 1.0 }),
        );
        assert!(!moved.is_error, "{}", moved.all_text());
        let task_id = started.end(&mut toolbox);

        let status = toolbox.call_tool("get_transcription_status", json!({ "task_id": task_id }));
        let status = details_of(&status);
        assert_eq!(status["state"], "failed", "{status}");
        let reason = status["reason"].as_str().unwrap();
        assert!(reason.contains("timeline changed"), "{reason}");
        assert!(reason.contains("transcribe again"), "{reason}");
        assert_eq!(subtitle_track_count(&project_file), 0, "nothing was added");
    }

    #[test]
    fn cues_are_added_to_a_project_saved_under_another_name_meanwhile() {
        let folder = tempfile::tempdir().unwrap();
        let (mut toolbox, _, _) = toolbox_with_speech(folder.path());
        let started = StartedTranscription::of_the_open_project(&toolbox);
        // "Save as" while the speech is transcribed: the same project, in
        // another file.
        let renamed = folder.path().join("renamed.kadr");
        let saved = toolbox.call_tool("save_project", json!({ "file_path": renamed }));
        assert!(!saved.is_error, "{}", saved.all_text());
        let task_id = started.end(&mut toolbox);

        let status = toolbox.call_tool("get_transcription_status", json!({ "task_id": task_id }));
        let status = details_of(&status);
        assert_eq!(status["state"], "added", "{status}");
        assert_eq!(subtitle_track_count(&renamed), 1);
    }

    #[test]
    fn cues_are_refused_by_a_project_opened_again_meanwhile() {
        let folder = tempfile::tempdir().unwrap();
        let (mut toolbox, project_file, _) = toolbox_with_speech(folder.path());
        let started = StartedTranscription::of_the_open_project(&toolbox);
        // The file opened again is another opening: its tracks are not those
        // the transcription was asked for, even when its sound is the same.
        let reopened = toolbox.call_tool("open_project", json!({ "file_path": project_file }));
        assert!(!reopened.is_error, "{}", reopened.all_text());
        let task_id = started.end(&mut toolbox);

        let status = toolbox.call_tool("get_transcription_status", json!({ "task_id": task_id }));
        let status = details_of(&status);
        assert_eq!(status["state"], "failed", "{status}");
        let reason = status["reason"].as_str().unwrap();
        assert!(reason.contains("opened again"), "{reason}");
        assert!(reason.contains("transcribe_speech again"), "{reason}");
        assert_eq!(subtitle_track_count(&project_file), 0, "nothing was added");
    }

    #[test]
    fn transcriptions_stopped_when_calls_go_to_the_app_are_named_and_never_added() {
        let folder = tempfile::tempdir().unwrap();
        let (mut toolbox, project_file, _) = toolbox_with_speech(folder.path());
        // speech-1 has ended and waits to be added; speech-2 still recognises.
        let finished = StartedTranscription::of_the_open_project(&toolbox).end(&mut toolbox);
        let started = StartedTranscription::of_the_open_project(&toolbox);
        let (running, stop_requested) = toolbox
            .transcription_tasks_for_tests()
            .add_running_for_tests(started.opening, started.project_file, started.heard);
        assert!(toolbox.has_finished_background_work());

        // Calls go to the app, which may have this project open.
        let stopped = toolbox.stop_unfinished_analyses();
        let named = |task_id: &str| {
            format!(
                "{task_id} (a transcription of \"{}\")",
                project_file.display()
            )
        };
        assert_eq!(stopped, [named(&finished), named(&running)]);
        assert!(
            stop_requested.load(std::sync::atomic::Ordering::SeqCst),
            "the running one goes on recognising"
        );
        assert!(!toolbox.has_finished_background_work());
        toolbox.apply_finished_background_work();
        assert_eq!(subtitle_track_count(&project_file), 0, "cues were added");
        for task_id in [finished, running] {
            let status =
                toolbox.call_tool("get_transcription_status", json!({ "task_id": task_id }));
            assert_eq!(details_of(&status)["state"], "cancelled");
        }
        // Nothing is left to stop.
        assert!(toolbox.stop_unfinished_analyses().is_empty());
    }

    #[test]
    fn a_transcription_of_a_project_opened_again_is_to_be_cancelled_rather_than_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        let (mut toolbox, project_file, _) = toolbox_with_speech(folder.path());
        let started = StartedTranscription::of_the_open_project(&toolbox);
        let (running, _) = toolbox
            .transcription_tasks_for_tests()
            .add_running_for_tests(started.opening, started.project_file, started.heard);
        // Refused before any model is looked for or downloaded.
        let again = json!({ "model": "fast", "allow_model_download": true });

        // On the same opening, it is worth waiting for.
        let refused = toolbox.call_tool("transcribe_speech", again.clone());
        assert!(refused.is_error);
        let reason = refused.all_text();
        assert!(
            reason.contains(&format!("{running} is still transcribing")),
            "{reason}"
        );
        assert!(reason.contains("wait for it"), "{reason}");

        // Opened again, its cues can never be added: cancel it.
        let reopened = toolbox.call_tool("open_project", json!({ "file_path": project_file }));
        assert!(!reopened.is_error, "{}", reopened.all_text());
        let refused = toolbox.call_tool("transcribe_speech", again);
        assert!(refused.is_error);
        let reason = refused.all_text();
        assert!(reason.contains("closed or opened again"), "{reason}");
        assert!(reason.contains("never be added"), "{reason}");
        assert!(reason.contains("cancel it"), "{reason}");
        assert!(!reason.contains("wait for it"), "{reason}");
    }
}

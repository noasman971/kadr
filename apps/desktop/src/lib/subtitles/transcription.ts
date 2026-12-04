// Helpers of the automatic-subtitles dialog (decision record 0057).

import type { SpeechModelName, SpeechModelView, TrackView, TranscriptionStage } from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

/** `"auto"` lets the model detect the language. */
export const DETECTED_LANGUAGE = "auto";

/**
 * Languages offered first, by their ISO 639-1 code; the model knows about a
 * hundred, which Claude's tool accepts.
 */
export const TRANSCRIPTION_LANGUAGES = [
  "fr",
  "en",
  "es",
  "de",
  "it",
  "pt",
  "nl",
  "ar",
  "ru",
  "zh",
  "ja",
  "ko",
  "tr",
  "pl",
] as const;

/** The sentence shown for each stage of a transcription. */
const STAGE_MESSAGES: Record<TranscriptionStage, MessageKey> = {
  downloadingModel: "transcription.stage.downloadingModel",
  loadingModel: "transcription.stage.loadingModel",
  mixingSound: "transcription.stage.mixingSound",
  recognisingSpeech: "transcription.stage.recognisingSpeech",
};

/** The message key of a stage. */
export function stageMessageKey(stage: TranscriptionStage): MessageKey {
  return STAGE_MESSAGES[stage];
}

/** The model's label key (`"fast"` → `transcription.model.fast`). */
export function modelLabelKey(name: SpeechModelName): MessageKey {
  return `transcription.model.${name}`;
}

/** The model called `name`, if listed. */
export function findModel(models: SpeechModelView[], name: SpeechModelName): SpeechModelView | undefined {
  return models.find((model) => model.name === name);
}

/** The subtitle tracks whose cues a transcription can replace, top first. */
export function replaceableSubtitleTracks(tracks: TrackView[]): TrackView[] {
  return tracks.filter((track) => track.kind === "subtitle");
}

/** Whether the timeline has a clip that may carry speech (video or sound). */
export function timelineHasSound(tracks: TrackView[]): boolean {
  return tracks.some(
    (track) =>
      !track.isMuted &&
      track.clips.some((clip) => clip.kind === "video" || clip.kind === "audio"),
  );
}

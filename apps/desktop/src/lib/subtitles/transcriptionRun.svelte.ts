// What the automatic-subtitles dialog runs (decision record 0057): a
// transcription of the project shown, then its cues added as one undo step.
// The dialog belongs to that project: when the window leaves it (Claude opened
// another one), the transcription stops, a late answer is ignored, and the
// dialog closes.

import { backend } from "../api/backend";
import type { TranscriptionProgress, TranscriptionSettings } from "../api/types";
import { editor } from "../state/editor.svelte";
import { describeError, isSupersededError } from "../state/errors";

/** Where the dialog stands. */
export type TranscriptionPhase = "choosing" | "running" | "failed";

/** The transcriptions of one automatic-subtitles dialog, one at a time. */
export class TranscriptionRun {
  phase = $state<TranscriptionPhase>("choosing");
  progress = $state<TranscriptionProgress | null>(null);
  /** Why the last attempt failed, in a sentence, and the engine's own words. */
  failure = $state("");
  failureDetails = $state("");
  /** Increases with every start or stop, so a late answer is ignored. */
  private runNumber = 0;
  private readonly stopListening: () => void;

  /**
   * `onProjectLeft` runs when the window leaves the project shown: the
   * transcription is stopped first (the back end stops it too).
   */
  constructor(onProjectLeft: () => void) {
    this.stopListening = editor.onProjectLeft(() => {
      this.stop();
      onProjectLeft();
    });
  }

  /**
   * Transcribes the project shown with `settings`, then adds the cues on a new
   * track (`trackId` `null`) or in place of those of `trackId` over the range.
   * Both requests name that project's opening: the back end refuses them
   * (`projectChanged`) once another project is open, even before the window
   * hears of it. Resolves to `true` once the cues are added; a failure is
   * shown, a stop or a newer transcription is not.
   */
  async transcribe(settings: TranscriptionSettings, trackId: number | null): Promise<boolean> {
    const thisRun = ++this.runNumber;
    this.phase = "running";
    this.progress = null;
    try {
      const transcript = await backend.transcribeSpeech(settings, editor.shownOpeningIdentity(), (update) => {
        if (thisRun === this.runNumber) {
          this.progress = update;
        }
      });
      if (thisRun !== this.runNumber) {
        return false;
      }
      const createdClipIds = await editor.addTranscribedSubtitles({
        cues: transcript.cues,
        language: transcript.language,
        range: transcript.range,
        trackId,
        soundLayout: transcript.soundLayout,
        openingIdentity: transcript.openingIdentity,
      });
      if (createdClipIds.length > 0) {
        editor.selectedClipIds = createdClipIds;
      }
      return true;
    } catch (error) {
      if (thisRun === this.runNumber && !isSupersededError(error)) {
        this.showFailure(error);
      }
      return false;
    }
  }

  /** Stops the running transcription, if any; the settings can be chosen again. */
  stop(): void {
    this.runNumber += 1;
    void backend.stopTranscription().catch(() => undefined);
    this.phase = "choosing";
    this.progress = null;
  }

  showFailure(error: unknown): void {
    const described = describeError(error);
    this.failure = described.message;
    this.failureDetails = described.details ?? "";
    this.phase = "failed";
  }

  /** The dialog closes: the transcription stops, and the project is no longer followed. */
  dispose(): void {
    this.stopListening();
    this.runNumber += 1;
    void backend.stopTranscription().catch(() => undefined);
  }
}

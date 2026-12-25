// Keeps the phone's screen on while Kadr works without a touch: playing,
// exporting, copying, opening, downloading or preparing files, analysing, measuring. A screen turning
// off would stop the page's animation frames, and what it waits for with them.
// The rest of the time the phone turns its screen off as usual. Android's side
// is `PhoneScreen.kt`; on a computer nothing happens.

import type { EditorSession } from "./editorSession.svelte";
import type { TrialSession } from "./trialSession.svelte";

/** What `MainActivity.kt` gives the page. */
export interface PhoneScreen {
  keepOn(isKeptOn: boolean): void;
}

declare global {
  interface Window {
    KadrScreen?: PhoneScreen;
  }
}

/** What the editor's state says, as far as the screen is concerned. */
export type EditorActivity = Pick<EditorSession, "isPlaying" | "loading"> & {
  exportState: Pick<EditorSession["exportState"], "phase">;
  transcription: Pick<EditorSession["transcription"], "phase">;
  blur: { state: Pick<EditorSession["blur"]["state"], "phase"> };
  picture: Pick<EditorSession["picture"], "steadying">;
  preparedVideos: Pick<EditorSession["preparedVideos"], "percent">;
  soundFinder: Pick<EditorSession["soundFinder"], "isDownloading">;
  settings: {
    loudness: Pick<EditorSession["settings"]["loudness"], "phase">;
    analyses: {
      silences: Pick<EditorSession["settings"]["analyses"]["silences"], "phase">;
      beats: Pick<EditorSession["settings"]["analyses"]["beats"], "phase">;
    };
  };
};

/** The *Measure* screen's part of it. */
export type TrialActivity = Pick<TrialSession, "isPlaying" | "isMeasuring">;

/** Whether something runs that a screen turning off would stop or hide. */
export function needsScreenOn(editor: EditorActivity, trial: TrialActivity): boolean {
  return (
    editor.isPlaying ||
    editor.loading !== null ||
    editor.exportState.phase === "running" ||
    editor.exportState.phase === "saving" ||
    editor.transcription.phase === "running" ||
    editor.blur.state.phase === "tracking" ||
    editor.picture.steadying !== null ||
    editor.preparedVideos.percent !== null ||
    editor.soundFinder.isDownloading ||
    editor.settings.loudness.phase === "measuring" ||
    editor.settings.analyses.silences.phase === "searching" ||
    editor.settings.analyses.beats.phase === "detecting" ||
    trial.isPlaying ||
    trial.isMeasuring
  );
}

/** Tells the phone each time the answer changes, for as long as the page lives; the answer stops it. */
export function followScreenNeed(editor: EditorActivity, trial: TrialActivity): () => void {
  return $effect.root(() => {
    const isNeeded = $derived(needsScreenOn(editor, trial));
    $effect(() => {
      window.KadrScreen?.keepOn(isNeeded);
    });
  });
}

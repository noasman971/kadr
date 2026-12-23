// The phone's back button and gesture (decision record 0147): they undo the
// last step into the app, one at a time: the open sheet closes, then the
// selection goes, then the project. What can be left puts a step here while it
// is there; `MainActivity.kt` asks the page first, and leaves the app when no
// step is left.

/** Leaves what put the step here. */
export type BackStep = () => void;

/**
 * What lies over what on the screen, the lowest first. The top one is left
 * first, whatever the order the steps came in: Svelte mounts a sheet before
 * the screen under it runs the effect that saw the selection change.
 */
const LEVELS = ["project", "selection", "fullScreen", "panel", "sheet"] as const;

export type BackLevel = (typeof LEVELS)[number];

/** The steps into the app, the top one last. */
const steps: Array<{ goBack: BackStep; height: number }> = [];

declare global {
  interface Window {
    /** Called by `MainActivity.kt`: goes back one step, and answers whether there was one. */
    kadrGoBack?: () => boolean;
  }
}

/**
 * Adds a step to go back from, over those of its `level` already there; the
 * function returned takes it away. A panel in place of the tools needs no level.
 */
export function addBackStep(goBack: BackStep, level: BackLevel = "panel"): () => void {
  const step = { goBack, height: LEVELS.indexOf(level) };
  const above = steps.findIndex((other) => other.height > step.height);
  steps.splice(above < 0 ? steps.length : above, 0, step);
  return () => {
    const place = steps.indexOf(step);
    if (place >= 0) {
      steps.splice(place, 1);
    }
  };
}

/** Goes back from the top step; answers `false` when there is none, and the app can be left. */
export function goBackOneStep(): boolean {
  const top = steps[steps.length - 1];
  if (!top) {
    return false;
  }
  top.goBack();
  return true;
}

/** Lets the phone's back button reach the steps. */
export function listenToTheBackButton(): void {
  window.kadrGoBack = goBackOneStep;
}

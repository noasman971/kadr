// The phone's back button and gesture (decision record 0147): they undo the
// last step into the app, one at a time: the open sheet closes, then the
// selection goes, then the project. What can be left puts a step here while it
// is there; `MainActivity.kt` asks the page first, and leaves the app when no
// step is left.

/** Leaves what put the step here. */
export type BackStep = () => void;

/** The steps into the app, the last one last. */
const steps: BackStep[] = [];

declare global {
  interface Window {
    /** Called by `MainActivity.kt`: goes back one step, and answers whether there was one. */
    kadrGoBack?: () => boolean;
  }
}

/** Adds a step to go back from; the function returned takes it away. */
export function addBackStep(step: BackStep): () => void {
  steps.push(step);
  return () => {
    const place = steps.lastIndexOf(step);
    if (place >= 0) {
      steps.splice(place, 1);
    }
  };
}

/** Goes back from the last step; answers `false` when there is none, and the app can be left. */
export function goBackOneStep(): boolean {
  const last = steps[steps.length - 1];
  if (!last) {
    return false;
  }
  last();
  return true;
}

/** Lets the phone's back button reach the steps. */
export function listenToTheBackButton(): void {
  window.kadrGoBack = goBackOneStep;
}

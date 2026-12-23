// What the preview tries out (decision record 0147): a frame shows one edit
// only, on the project as it is. Several can be waiting: the ones a finger
// left, being made, and the one under a finger now. They wait long when files
// are being added. Pure functions, tested without a screen.

import type { EditRequest } from "$desktop/api/types";

/**
 * The edit a frame shows of `trials`, in the order they were tried out; `null`
 * without any. It is the first one, which the others were made after, with
 * what the next ones change of the same kind: a title sent larger, then dragged
 * smaller, shows smaller, and one given words, then moved, shows its words
 * until the project has them.
 */
export function shownTrialOf(trials: readonly EditRequest[]): EditRequest | null {
  const [first, ...later] = trials;
  return first ? later.reduce((shown, next) => bothOf(shown, next) ?? shown, first) : null;
}

/**
 * One edit that does `earlier`, then `later`, when both change settings of the
 * same kind on the same thing; `null` otherwise. A setting both change takes
 * the later value.
 */
function bothOf(earlier: EditRequest, later: EditRequest): EditRequest | null {
  if (!("changes" in earlier) || !("changes" in later) || targetOf(earlier) !== targetOf(later)) {
    return null;
  }
  if (earlier.type === "setClipValues" && later.type === "setClipValues") {
    const kept = earlier.changes.filter(({ value }) => !later.changes.some((change) => change.value === value));
    return { ...later, changes: [...kept, ...later.changes] };
  }
  return { ...later, changes: { ...earlier.changes, ...later.changes } } as EditRequest;
}

/** What `request` changes the settings of: its kind, clip, track and effect, whatever the values and the moment. */
function targetOf(request: EditRequest): string {
  return JSON.stringify({ ...request, changes: null, timeTicks: null });
}

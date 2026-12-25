// What a click on one of the library's moving tiles does (docs/ux.md,
// "Transitions as moving tiles"): which cut a transition goes to, and when the
// tiles stop moving. Everything goes through the edits the inspector sends, one
// undo step each.

import type { ClipView, TransitionKind } from "../api/types";
import { findClip } from "../timeline/clipIndex";
import { cutToChange, cutsOfView, stretchOfTransition, type Cut } from "../transitions/cuts";
import { editor } from "./editor.svelte";
import { playback } from "./playback.svelte";
import { ClipTransitionEdits } from "./transitionEdits";

class LibraryTiles {
  /** False while the window is hidden (minimised, or behind another in full screen). */
  private isWindowShown = $state(true);
  /** Counts the transitions chosen: only the last one is played. */
  private choicesMade = 0;
  /** Where the playhead last stood still. */
  private standingTicks = 0;

  /** Whether the tiles hold still: the processor is the preview's while the project plays. */
  readonly areAtRest = $derived(playback.isPlaying || playback.isStarting || !this.isWindowShown);

  /** The one clip selected, if there is just one. */
  private readonly selectedClip = $derived.by((): ClipView | null => {
    const [clipId, ...others] = editor.selectedClipIds;
    return editor.view && clipId !== undefined && others.length === 0 ? (findClip(editor.view, clipId) ?? null) : null;
  });

  private readonly cuts = $derived(editor.view ? cutsOfView(editor.view) : []);

  /** The cut a transition goes to; `null` without two clips side by side. */
  readonly cut: Cut | null = $derived.by(() => {
    // While it plays, the playhead goes past other cuts: the tiles keep theirs.
    if (!playback.isPlaying && !playback.isStarting) {
      this.standingTicks = editor.playheadTicks;
    }
    return cutToChange(this.cuts, this.selectedClip, this.standingTicks);
  });

  /** Whether the cut's transition can go to other cuts of its track. */
  readonly canApplyToEveryCut = $derived.by(() => {
    const cut = this.cut;
    return cut?.transition != null && this.cuts.some((other) => other !== cut && other.after.trackId === cut.after.trackId);
  });

  /** Follows whether the window is shown, until the function it answers is called. */
  followWindow(): () => void {
    const follow = (): void => {
      this.isWindowShown = document.visibilityState !== "hidden";
    };
    follow();
    document.addEventListener("visibilitychange", follow);
    return () => document.removeEventListener("visibilitychange", follow);
  }

  /**
   * Gives the cut a transition of `kind` and plays it on the preview, then
   * stands in its middle. The length it has stays; a new one takes the usual
   * one. A click on the one already there plays it again.
   */
  async chooseTransition(kind: TransitionKind): Promise<void> {
    const cut = this.cut;
    if (!cut) {
      return;
    }
    const openingIdentity = editor.shownOpeningIdentity();
    const clipId = cut.after.id;
    this.choicesMade += 1;
    const choice = this.choicesMade;
    playback.pause();
    if (cut.transition?.kind !== kind) {
      await new ClipTransitionEdits(editor, openingIdentity, clipId).chooseKind("start", kind);
    }
    const view = editor.view;
    const clip = editor.clipOfOpening(openingIdentity, clipId);
    // Refused (explained by a notice), or another one was chosen since.
    if (!view || clip?.transitions.entry?.kind !== kind || choice !== this.choicesMade) {
      return;
    }
    const { playFromTicks, playToTicks, middleTicks } = stretchOfTransition(view, clip, "start", editor.frameRate);
    await playback.playStretch({ startTicks: playFromTicks, endTicks: playToTicks, restTicks: middleTicks });
  }
}

export const libraryTiles = new LibraryTiles();

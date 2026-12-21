// The edits of the inspector's Transitions section for one clip (docs/desktop-app.md,
// "Transitions"). Changes name only what changes; the back end reads the rest
// from the project, like the other inspector sections.
//
// Like every inspector section, they go to the clip the section was created
// on, in the project it was created on: a field sends its value as the
// inspector closes (WebView2 blurs a typed number while removing it), maybe
// after Claude opened another project where the same id names another clip.
// That clip is not this one, so nothing is sent then.
//
// The editor is given, not imported: the phone's transition tool uses the
// same edits with its own editor (decision record 0151).

import type { ClipEdgeName, ClipView, TransitionKind, TransitionScope, TransitionView } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";
import type { ClipEditor } from "./clipEditor";

/** Where *Apply to every cut* and *Remove all transitions* act, from a clip. */
export type ClipTransitionScope = "wholeTimeline" | "track";

export class ClipTransitionEdits {
  /** The edits of clip `clipId` of the project opened as `openingIdentity`, sent through `editor`. */
  constructor(
    private readonly editor: ClipEditor,
    private readonly openingIdentity: number | null,
    private readonly clipId: number,
  ) {}

  /** Changes `changes` of the transition at `edge` (a new one is a half-second fade). */
  async set(edge: ClipEdgeName, changes: Partial<TransitionView>): Promise<void> {
    if (this.clip()) {
      await this.editor.edit({ type: "setEdgeTransition", clipId: this.clipId, edge, changes }, this.openingIdentity);
    }
  }

  /** Gives `edge` a transition of `kind`, keeping its direction and duration when they fit, or none. */
  async chooseKind(edge: ClipEdgeName, kind: TransitionKind | "none"): Promise<void> {
    if (kind !== "none") {
      await this.set(edge, { kind });
    } else if (this.clip()) {
      await this.editor.edit({ type: "removeEdgeTransition", clipId: this.clipId, edge }, this.openingIdentity);
    }
  }

  async setDuration(edge: ClipEdgeName, seconds: number): Promise<void> {
    await this.set(edge, { durationTicks: Math.round(seconds * TICKS_PER_SECOND) });
  }

  /** Copies the transition at `edge`, as the back end has it, to every cut of `scope`. */
  async applyToEveryCut(edge: ClipEdgeName, scope: ClipTransitionScope): Promise<void> {
    const clip = this.clip();
    if (clip) {
      await this.editor.edit(
        {
          type: "applyTransitionToCuts",
          source: { type: "edge", clipId: this.clipId, edge },
          scope: transitionScopeOf(clip, scope),
        },
        this.openingIdentity,
      );
    }
  }

  /** Removes every transition of `scope`. */
  async removeAll(scope: ClipTransitionScope): Promise<void> {
    const clip = this.clip();
    if (clip) {
      await this.editor.edit({ type: "removeTransitions", scope: transitionScopeOf(clip, scope) }, this.openingIdentity);
    }
  }

  /** The clip as its project has it now; `undefined` once it is gone, or another project is shown. */
  private clip(): ClipView | undefined {
    return this.editor.clipOfOpening(this.openingIdentity, this.clipId);
  }
}

function transitionScopeOf(clip: ClipView, scope: ClipTransitionScope): TransitionScope {
  return scope === "track" ? { type: "track", trackId: clip.trackId } : { type: "wholeTimeline" };
}

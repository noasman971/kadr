// The edits of the title inspector's Animation part for one title
// (docs/transitions-and-text-animations.md, "Text animations"). Changes name
// only what changes; the back end reads the rest from the project, like the
// other inspector sections.
//
// Like every inspector section, they go to the title the section was created
// on, in the project it was created on: a field sends its value as the
// inspector closes (WebView2 blurs a typed number while removing it), maybe
// after Claude opened another project where the same id names another clip.
// That clip is not this one, so nothing is sent then.
//
// The editor is given, not imported: the phone's title tool uses the same
// edits with its own editor (decision record 0150), and imports this file
// without the desktop's state.

import type {
  ClipEdgeName,
  ClipView,
  EditRequest,
  TextAnimationKind,
  TextAnimationView,
  TextSlideDirection,
} from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";

/** What the edits need of an editor: the desktop's (`editor.svelte.ts`), or the phone's. */
export interface ClipEditor {
  /** Sends `request` for the project opened as `openingIdentity`. */
  edit(request: EditRequest, openingIdentity: number | null): Promise<unknown>;
  /** Clip `clipId` of the project shown, when it is the one opened as `openingIdentity`. */
  clipOfOpening(openingIdentity: number | null, clipId: number): ClipView | undefined;
}

/** Every kind, in the order the inspector offers them. */
export const TEXT_ANIMATION_KINDS: TextAnimationKind[] = ["fade", "slide", "pop", "typeOn", "wordByWord"];
/** The directions of a slide, the default first. */
export const TEXT_SLIDE_DIRECTIONS: TextSlideDirection[] = ["up", "down", "left", "right"];

export class TextAnimationEdits {
  /** The edits of title `clipId` of the project opened as `openingIdentity`, sent through `editor`. */
  constructor(
    private readonly editor: ClipEditor,
    private readonly openingIdentity: number | null,
    private readonly clipId: number,
  ) {}

  /** Changes `changes` of the animation at `edge` (a new one is a 0.8 s fade). */
  async set(edge: ClipEdgeName, changes: Partial<TextAnimationView>): Promise<void> {
    if (this.title()) {
      await this.editor.edit({ type: "setTextAnimation", clipId: this.clipId, edge, changes }, this.openingIdentity);
    }
  }

  /** Gives `edge` an animation of `kind`, keeping its duration (and a slide's direction), or none. */
  async chooseKind(edge: ClipEdgeName, kind: TextAnimationKind | "none"): Promise<void> {
    if (kind !== "none") {
      await this.set(edge, { kind });
    } else if (this.title()) {
      await this.editor.edit({ type: "removeTextAnimation", clipId: this.clipId, edge }, this.openingIdentity);
    }
  }

  async setDirection(edge: ClipEdgeName, direction: TextSlideDirection): Promise<void> {
    await this.set(edge, { direction });
  }

  async setDuration(edge: ClipEdgeName, seconds: number): Promise<void> {
    await this.set(edge, { durationTicks: Math.round(seconds * TICKS_PER_SECOND) });
  }

  /** The title as its project has it now; `undefined` once it is gone, or another project is shown. */
  private title(): ClipView | undefined {
    const clip = this.editor.clipOfOpening(this.openingIdentity, this.clipId);
    return clip?.textAnimations ? clip : undefined;
  }
}

/** Whether a title of `durationTicks` is shorter than its two animations, which are then drawn shortened. */
export function animationsAreShortened(clip: ClipView): boolean {
  const animations = clip.textAnimations;
  if (!animations) {
    return false;
  }
  const total = (animations.entry?.durationTicks ?? 0) + (animations.exit?.durationTicks ?? 0);
  return total > clip.durationTicks;
}

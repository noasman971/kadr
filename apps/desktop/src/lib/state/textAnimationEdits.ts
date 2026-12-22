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
  TextAnimationKind,
  TextAnimationView,
  TextLoopKind,
  TextLoopView,
  TextSlideDirection,
} from "../api/types";
import type { MessageKey } from "../i18n/messages.en";
import { TICKS_PER_SECOND } from "../time/ticks";
import type { ClipEditor } from "./clipEditor";

export type { ClipEditor } from "./clipEditor";

/** The kinds, by what moves: the whole title, its lines, its words or its letters. */
export const TEXT_ANIMATION_GROUPS: Array<{ label: MessageKey; kinds: TextAnimationKind[] }> = [
  {
    label: "textAnimation.group.whole",
    kinds: [
      "fade",
      "slide",
      "pop",
      "zoomIn",
      "zoomOut",
      "blurIn",
      "glowIn",
      "wipe",
      "swing",
      "spinIn",
      "stamp",
      "neonFlicker",
    ],
  },
  { label: "textAnimation.group.lines", kinds: ["lineReveal"] },
  { label: "textAnimation.group.words", kinds: ["wordByWord", "wordPop", "elasticSlide"] },
  {
    label: "textAnimation.group.letters",
    kinds: [
      "typeOn",
      "cursorTyping",
      "riseByLetter",
      "dropByLetter",
      "waveIn",
      "bounceByLetter",
      "blurByLetter",
      "rotateIn",
      "flip",
      "randomLetters",
      "stretch",
      "trackingExpand",
    ],
  },
];
/** Every kind, in the order they are offered. */
export const TEXT_ANIMATION_KINDS: TextAnimationKind[] = TEXT_ANIMATION_GROUPS.flatMap((group) => group.kinds);
/** Every loop, in the order they are offered. */
export const TEXT_LOOP_KINDS: TextLoopKind[] = [
  "pulse",
  "float",
  "swing",
  "wave",
  "bounce",
  "shake",
  "blink",
  "neonFlicker",
  "glowPulse",
  "rainbow",
  "jelly",
  "slowZoom",
];
/** The shortest and longest time a loop takes, in seconds (`text_animation.rs`). */
export const SHORTEST_LOOP_SECONDS = 0.2;
export const LONGEST_LOOP_SECONDS = 60;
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

  /** Makes the title do `kind` while it stays, at that kind's own speed, or stand still. */
  async chooseLoopKind(kind: TextLoopKind | "none"): Promise<void> {
    if (kind !== "none") {
      await this.setLoop({ kind });
    } else if (this.title()) {
      await this.editor.edit({ type: "removeTextLoop", clipId: this.clipId }, this.openingIdentity);
    }
  }

  /** How long the loop takes once: smaller is faster. */
  async setLoopPeriod(seconds: number): Promise<void> {
    await this.setLoop({ periodTicks: Math.round(seconds * TICKS_PER_SECOND) });
  }

  private async setLoop(changes: Partial<TextLoopView>): Promise<void> {
    if (this.title()) {
      await this.editor.edit({ type: "setTextLoop", clipId: this.clipId, changes }, this.openingIdentity);
    }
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

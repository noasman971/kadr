// What a click on one of the library's moving tiles does (docs/ux.md,
// "Transitions as moving tiles" and "Texts as moving tiles"): which cut a
// transition goes to, whether a text is added or the selected title changed,
// and when the tiles stop moving. Everything goes through the edits the
// inspector sends, one undo step each.

import type { ClipView, EditRequest, TransitionKind } from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { snapToFrame } from "../time/ticks";
import { findClip } from "../timeline/clipIndex";
import { wholeWordsMoment } from "../titles/titleMotion";
import { cutToChange, cutsOfView, stretchOfTransition, type Cut } from "../transitions/cuts";
import { editor } from "./editor.svelte";
import { playback } from "./playback.svelte";
import { ClipTransitionEdits } from "./transitionEdits";

/** A tile of the Text tab: a whole template, or an effect of the letters. */
export interface TextChoice {
  kind: "template" | "effect";
  id: string;
}

class LibraryTiles {
  /** False while the window is hidden (minimised, or behind another in full screen). */
  private isWindowShown = $state(true);
  /** Counts the transitions chosen: only the last one is played. */
  private choicesMade = 0;
  /** The place of the cut last given a transition here. */
  private triedCutTicks = $state(0);
  /** Whether a text was asked for, and its answer has not come yet. */
  private isAddingText = false;

  /** Whether the tiles hold still: the processor is the preview's while the project plays. */
  readonly areAtRest = $derived(playback.isPlaying || playback.isStarting || !this.isWindowShown);

  /** The one clip selected, if there is just one. */
  private readonly selectedClip = $derived.by((): ClipView | null => {
    const [clipId, ...others] = editor.selectedClipIds;
    return editor.view && clipId !== undefined && others.length === 0 ? (findClip(editor.view, clipId) ?? null) : null;
  });

  private readonly cuts = $derived(editor.view ? cutsOfView(editor.view) : []);

  /**
   * The cut a transition goes to; `null` without two clips side by side. A
   * transition just chosen moves the playhead, maybe nearer to another track's
   * cut: until the person moves it, the next one tried goes to the same cut.
   */
  readonly cut: Cut | null = $derived(
    cutToChange(this.cuts, this.selectedClip, playback.isShowingStretch ? this.triedCutTicks : editor.playheadTicks),
  );

  /** Whether the cut's transition can go to other cuts of its track. */
  readonly canApplyToEveryCut = $derived.by(() => {
    const cut = this.cut;
    return cut?.transition != null && this.cuts.some((other) => other !== cut && other.after.trackId === cut.after.trackId);
  });

  /** The title a text tile changes: the one selected. `null`: a click adds a text. */
  readonly title = $derived(this.selectedClip?.text ? this.selectedClip : null);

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
    this.triedCutTicks = clip.startTicks;
    await playback.playStretch({ startTicks: playFromTicks, endTicks: playToTicks, restTicks: middleTicks });
  }

  /**
   * Gives the selected title the look of a tile, its words kept; without one,
   * adds a text at the playhead, its field ready to type. A click made before
   * that text came adds no second one over it.
   */
  async chooseText(choice: TextChoice): Promise<void> {
    if (this.isAddingText) {
      return;
    }
    const title = this.title;
    const openingIdentity = editor.shownOpeningIdentity();
    playback.pause();
    if (title) {
      await editor.edit(requestChanging(title.id, choice), openingIdentity);
      this.standOnWholeWords(openingIdentity, title.id);
      return;
    }
    const startTicks = snapToFrame(editor.playheadTicks, editor.frameRate);
    this.isAddingText = true;
    const [clipId] = await editor
      .edit(requestAdding(startTicks, choice), openingIdentity)
      .finally(() => (this.isAddingText = false));
    if (clipId !== undefined) {
      editor.selectedClipIds = [clipId];
      editor.clipToFocusForText = clipId;
      this.standOnWholeWords(openingIdentity, clipId);
    }
  }

  /** The preview shows all of a title's words: many appear little by little from its first frame. */
  private standOnWholeWords(openingIdentity: number | null, clipId: number): void {
    const title = editor.clipOfOpening(openingIdentity, clipId);
    if (title) {
      editor.seek(wholeWordsMoment(title, editor.playheadTicks, editor.frameRate));
    }
  }
}

function requestChanging(clipId: number, { kind, id }: TextChoice): EditRequest {
  return kind === "template"
    ? { type: "applyTextTemplate", clipId, templateId: id }
    : { type: "applyTextEffect", clipId, effectId: id };
}

function requestAdding(startTicks: number, { kind, id }: TextChoice): EditRequest {
  const text = t("title.subtitleText");
  return kind === "template"
    ? { type: "addTextTemplate", startTicks, text, templateId: id }
    : { type: "addTextEffect", startTicks, text, effectId: id };
}

export const libraryTiles = new LibraryTiles();

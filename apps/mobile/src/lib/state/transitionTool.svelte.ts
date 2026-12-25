// The mobile transition tool (phase 9o, decision record 0151): a tap on a cut
// of the touch timeline, or *Transition* with a clip selected, opens a sheet
// for one edge of one clip: a cut's own transition (the entry of the clip
// after it, decision record 0058), or the start or end of a clip with no
// neighbour there. Its kind, direction and duration change with the phone's own
// requests (decision record 0154): they never hold a picture, so the duration
// stops at the last one that exists. Each change is shown at once: the preview
// plays the transition, then rests in its middle.
//
// The sheet keeps the clip and the opening it was opened on: every request
// names them, never the selection or the view of the moment.

import type {
  ClipEdgeName,
  ClipView,
  EditNotice,
  EditRequest,
  ProjectView,
  TrackView,
  TransitionDirection,
  TransitionKind,
  TransitionView,
} from "$desktop/api/types";
import { cutsOf, stretchOfTransition } from "$desktop/transitions/cuts";
import { transitionAtEdge } from "$desktop/transitions/transitions";

import { clipOfView } from "../editing/cutMarks";
import { frameRateOf } from "../editing/mainTrack";
import { durationStepsOf } from "../editing/transitionDurations";
import { translate } from "../i18n/translate";

/** What the tool needs of the editor. */
export interface TransitionToolHost {
  readonly view: ProjectView | null;
  notice: string | null;
  seek(ticks: number): void;
  pause(): void;
  /** Sends an edit; answers what the back end notes about it, `null` when it was refused. */
  editForNotices(request: EditRequest, openingIdentity: number | null): Promise<EditNotice[] | null>;
  /** Plays from one moment to another, once; answers whether nothing stopped it. */
  playStretch(startTicks: number, endTicks: number): Promise<boolean>;
}

/** The clip edge the sheet shows. */
export interface TransitionSheetTarget {
  clipId: number;
  edge: ClipEdgeName;
}

export class TransitionTool {
  /** The edge the open sheet works on; `null` while it is closed. */
  target = $state<TransitionSheetTarget | null>(null);
  /** Whether the sheet goes from the clip's start to its end: when opened for a clip, not on a cut. */
  offersEdges = $state(false);

  private openingIdentity: number | null = null;
  /** Counts the changes asked: only the last one is shown on the preview. */
  private changesAsked = 0;

  constructor(private readonly host: TransitionToolHost) {}

  /** The sheet's clip, while it is in the opening the sheet was opened on. */
  get clip(): ClipView | null {
    const view = this.host.view;
    const target = this.target;
    if (!view || !target || view.openingIdentity !== this.openingIdentity) {
      return null;
    }
    return clipOfView(view, target.clipId) ?? null;
  }

  /** The transition the sheet's edge shows, wherever the project stores it. */
  get transition(): TransitionView | null {
    const view = this.host.view;
    const clip = this.clip;
    return view && clip && this.target ? transitionAtEdge(view, clip, this.target.edge) : null;
  }

  /** The durations the sheet's edge can have, in ticks: none when the clips are too short for a transition. */
  get durationSteps(): number[] {
    const longest = this.clip?.transitions.longestTransitionTicks;
    return longest && this.target ? durationStepsOf(longest[this.target.edge]) : [];
  }

  /**
   * Whether *Apply to every cut* has something to do: another cut to give the
   * sheet's transition to or, on *None*, a transition to remove somewhere.
   */
  get canApplyToEveryCut(): boolean {
    const track = this.track;
    const cuts = track ? cutsOf(track) : [];
    return this.transition ? cuts.length > (this.isAtCut ? 1 : 0) : cuts.some((cut) => cut.transition !== null);
  }

  private get track(): TrackView | null {
    const clip = this.clip;
    return this.host.view?.tracks.find((track) => track.id === clip?.trackId) ?? null;
  }

  private get isAtCut(): boolean {
    const transitions = this.clip?.transitions;
    return (this.target?.edge === "start" ? transitions?.previousClipId : transitions?.nextClipId) != null;
  }

  /** Opens the sheet on the cut whose first clip is `clipBeforeId`. */
  openAtCut(clipBeforeId: number): void {
    this.openOn({ clipId: clipBeforeId, edge: "end" }, false);
  }

  /**
   * Opens the sheet on clip `clipId`: on the cut after it when it has one, on
   * its start otherwise.
   */
  openForClip(clipId: number): void {
    const clip = this.host.view ? clipOfView(this.host.view, clipId) : undefined;
    if (clip) {
      this.openOn({ clipId, edge: clip.transitions.nextClipId !== null ? "end" : "start" }, true);
    }
  }

  /** Shows the sheet's clip's other edge. */
  chooseEdge(edge: ClipEdgeName): void {
    if (this.target && this.target.edge !== edge) {
      this.changesAsked += 1;
      this.target = { clipId: this.target.clipId, edge };
      this.restOnPreview();
    }
  }

  close(): void {
    this.changesAsked += 1;
    this.target = null;
  }

  /** Gives the edge a transition of `kind`, its duration kept when it fits, or none. */
  async chooseKind(kind: TransitionKind | "none"): Promise<void> {
    if (kind === "none") {
      if (this.transition) {
        await this.change((target) => ({ type: "removeTransitionAtCut", ...target }));
      }
    } else if (this.clip && this.durationSteps.length === 0) {
      this.host.notice = translate("transition.noRoom");
    } else {
      await this.set({ kind });
    }
  }

  async setDirection(direction: TransitionDirection): Promise<void> {
    await this.set({ direction });
  }

  async setDuration(durationTicks: number): Promise<void> {
    await this.set({ durationTicks });
  }

  /**
   * Puts the sheet's transition at every cut of the clip's track, or removes
   * them all when it has none (one undo step), and says what became of them.
   */
  async applyToEveryCut(): Promise<void> {
    const target = this.target;
    const track = this.track;
    if (!target || !track || !this.canApplyToEveryCut) {
      return;
    }
    const isRemoval = this.transition === null;
    this.changesAsked += 1;
    const change = this.changesAsked;
    this.host.pause();
    const notices = await this.host.editForNotices(
      isRemoval
        ? { type: "removeTransitionsAtEveryCut", trackId: track.id }
        : { type: "applyTransitionAtEveryCut", trackId: track.id, source: { type: "edge", ...target } },
      this.openingIdentity,
    );
    if (!notices) {
      return;
    }
    this.host.notice = isRemoval ? translate("transition.allRemoved") : wordsOfApplied(notices);
    if (change === this.changesAsked) {
      this.restOnPreview();
    }
  }

  /** The project was left (closed, or another opened). */
  forget(): void {
    this.close();
    this.openingIdentity = null;
  }

  /** A new view: the sheet closes when its clip is gone (deleted, or another opening shown). */
  viewChanged(): void {
    if (this.target && this.clip === null) {
      this.close();
    }
  }

  private openOn(target: TransitionSheetTarget, offersEdges: boolean): void {
    const view = this.host.view;
    if (!view) {
      return;
    }
    this.host.pause();
    this.changesAsked += 1;
    this.openingIdentity = view.openingIdentity;
    this.offersEdges = offersEdges;
    this.target = target;
    this.restOnPreview();
  }

  private async set(changes: Partial<TransitionView>): Promise<void> {
    await this.change((target) => ({ type: "setTransitionAtCut", ...target, changes }));
  }

  /** Sends a change of the sheet's edge, then plays it: only the last one, when several were asked. */
  private async change(requestFor: (target: TransitionSheetTarget) => EditRequest): Promise<void> {
    const target = this.target;
    if (!target || !this.clip) {
      return;
    }
    this.changesAsked += 1;
    const change = this.changesAsked;
    this.host.pause();
    const notices = await this.host.editForNotices(requestFor({ ...target }), this.openingIdentity);
    if (notices && change === this.changesAsked) {
      await this.playOnPreview(change);
    }
  }

  /** Plays the edge's transition from a little before it to a little after, then rests in its middle. */
  private async playOnPreview(change: number): Promise<void> {
    const stretch = this.stretch;
    if (stretch && this.transition) {
      const isPlayed = await this.host.playStretch(stretch.playFromTicks, stretch.playToTicks);
      if (!isPlayed || change !== this.changesAsked) {
        return;
      }
    }
    this.restOnPreview();
  }

  /** The playhead goes to the middle of the transition the sheet shows, or onto the edge. */
  private restOnPreview(): void {
    const stretch = this.stretch;
    if (stretch) {
      this.host.seek(stretch.middleTicks);
    }
  }

  private get stretch() {
    const view = this.host.view;
    const clip = this.clip;
    return view && clip && this.target ? stretchOfTransition(view, clip, this.target.edge, frameRateOf(view)) : null;
  }
}

/** What *Apply to every cut* did, in the back end's own counts. */
function wordsOfApplied(notices: EditNotice[]): string | null {
  const applied = notices.find((notice) => notice.type === "transitionsApplied");
  if (!applied) {
    return null;
  }
  const { cutCount, heldFrameCutCount, skippedCutCount } = applied;
  const sentences = [translate(cutCount === 1 ? "transition.oneApplied" : "transition.applied", { count: cutCount })];
  if (heldFrameCutCount > 0) {
    sentences.push(translate(heldFrameCutCount === 1 ? "transition.oneHeld" : "transition.held", { count: heldFrameCutCount }));
  }
  if (skippedCutCount > 0) {
    sentences.push(translate(skippedCutCount === 1 ? "transition.oneSkipped" : "transition.skipped", { count: skippedCutCount }));
  }
  return sentences.join(" ");
}

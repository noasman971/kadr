// The mobile transition tool (phase 9o, decision record 0151): a tap on a cut
// of the touch timeline, or *Transition* with a clip selected, opens a sheet
// for one edge of one clip: a cut's own transition (the entry of the clip
// after it, decision record 0058), or the start or end of a clip with no
// neighbour there. Its kind, direction and duration change with the
// desktop's edits (`$desktop/state/transitionEdits.ts`); *Apply to every cut*
// copies it to every cut of the clip's track, as one undo step.
//
// The sheet keeps the clip and the opening it was opened on: every request
// names them, never the selection or the view of the moment.

import type {
  ClipEdgeName,
  ClipView,
  EditRequest,
  ProjectView,
  TransitionDirection,
  TransitionKind,
  TransitionView,
} from "$desktop/api/types";
import { ClipTransitionEdits } from "$desktop/state/transitionEdits";
import { transitionAtEdge } from "$desktop/transitions/transitions";

import { clipOfView, cutsOf, momentShowingEntry } from "../editing/cutMarks";
import { frameRateOf } from "../editing/mainTrack";
import { translate } from "../i18n/translate";

/** What the tool needs of the editor. */
export interface TransitionToolHost {
  readonly view: ProjectView | null;
  notice: string | null;
  seek(ticks: number): void;
  pause(): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
}

/** The clip edge the sheet shows. */
export interface TransitionSheetTarget {
  clipId: number;
  edge: ClipEdgeName;
}

/** How short and how long the sheet's slider makes a transition, in seconds. */
export const SHORTEST_TRANSITION_SECONDS = 0.1;
export const LONGEST_TRANSITION_SECONDS = 3;

export class TransitionTool {
  /** The edge the open sheet works on; `null` while it is closed. */
  target = $state<TransitionSheetTarget | null>(null);

  private openingIdentity: number | null = null;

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

  /** The clip whose entry the sheet's edge is: the clip after a cut, the clip itself at its start. */
  get clipWithEntry(): ClipView | null {
    const view = this.host.view;
    const clip = this.clip;
    if (!view || !clip || !this.target) {
      return null;
    }
    if (this.target.edge === "start") {
      return clip;
    }
    const nextId = clip.transitions.nextClipId;
    return nextId === null ? null : (clipOfView(view, nextId) ?? null);
  }

  /** Opens the sheet on the cut whose first clip is `clipBeforeId`. */
  openAtCut(clipBeforeId: number): void {
    this.openOn({ clipId: clipBeforeId, edge: "end" });
  }

  /**
   * Opens the sheet on clip `clipId`: on the cut after it when it has one, on
   * its start otherwise.
   */
  openForClip(clipId: number): void {
    const clip = this.host.view ? clipOfView(this.host.view, clipId) : undefined;
    if (clip) {
      this.openOn({ clipId, edge: clip.transitions.nextClipId !== null ? "end" : "start" });
    }
  }

  /** Shows the sheet's clip's other edge. */
  chooseEdge(edge: ClipEdgeName): void {
    if (this.target && this.target.edge !== edge) {
      this.target = { clipId: this.target.clipId, edge };
      this.showOnPreview();
    }
  }

  close(): void {
    this.target = null;
  }

  async chooseKind(kind: TransitionKind | "none"): Promise<void> {
    const target = this.target;
    const edits = this.edits();
    if (target && edits) {
      await edits.chooseKind(target.edge, kind);
      this.showOnPreview();
    }
  }

  async setDirection(direction: TransitionDirection): Promise<void> {
    const target = this.target;
    const edits = this.edits();
    if (target && edits) {
      await edits.set(target.edge, { direction });
      this.showOnPreview();
    }
  }

  async setDuration(seconds: number): Promise<void> {
    const target = this.target;
    const edits = this.edits();
    if (target && edits) {
      await edits.setDuration(target.edge, seconds);
      this.showOnPreview();
    }
  }

  /** Puts the sheet's transition at every cut of the clip's track (one undo step). */
  async applyToEveryCut(): Promise<void> {
    const target = this.target;
    const edits = this.edits();
    const clip = this.clip;
    if (!target || !edits || !clip || !this.transition) {
      return;
    }
    await edits.applyToEveryCut(target.edge, "track");
    const track = this.host.view?.tracks.find((candidate) => candidate.id === clip.trackId);
    const count = track ? cutsOf(track).length : 0;
    this.host.notice = translate("transition.applied", { count });
  }

  /** The project was left (closed, or another opened). */
  forget(): void {
    this.target = null;
    this.openingIdentity = null;
  }

  /** A new view: the sheet closes when its clip is gone (deleted, or another opening shown). */
  viewChanged(): void {
    if (this.target && this.clip === null) {
      this.target = null;
    }
  }

  private openOn(target: TransitionSheetTarget): void {
    const view = this.host.view;
    if (!view) {
      return;
    }
    this.host.pause();
    this.openingIdentity = view.openingIdentity;
    this.target = target;
    this.showOnPreview();
  }

  /** The playhead goes halfway through the entry the sheet shows, or onto the cut. */
  private showOnPreview(): void {
    const view = this.host.view;
    const clip = this.clipWithEntry;
    if (view && clip) {
      this.host.seek(momentShowingEntry(clip, frameRateOf(view)));
    } else if (view && this.clip && this.target?.edge === "end") {
      this.host.seek(Math.max(this.clip.startTicks, this.clip.startTicks + this.clip.durationTicks - 1));
    }
  }

  /** The desktop's edits of the sheet's clip, through this editor. */
  private edits(): ClipTransitionEdits | null {
    const target = this.target;
    if (!target || !this.clip) {
      return null;
    }
    return new ClipTransitionEdits(
      {
        edit: (request, openingIdentity) => this.host.edit(request, openingIdentity),
        clipOfOpening: (openingIdentity, clipId) => {
          const view = this.host.view;
          return view && view.openingIdentity === openingIdentity ? clipOfView(view, clipId) : undefined;
        },
      },
      this.openingIdentity,
      target.clipId,
    );
  }
}

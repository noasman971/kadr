// The mobile blur tool (phase 9j, decision record 0140): a clip's blurs in a
// sheet, a box drawn on the preview with a finger, then followed through the
// clip by the back end's analysis (`blur_commands.rs`). The same steps correct
// a blur: its box at the playhead is moved where the face really is, and
// followed again from there, or kept on that frame only (*Place here*).
//
//   closed ── open ──► sheet ── New blur / Correct here ──► drawing ── Follow ──► tracking
//     ▲  (no blur yet: straight to drawing)                   │ Cancel             │ finished: sheet
//     └──────────────── close ◄── sheet ◄─────────────────────┘                    │ failed, stopped:
//                                                                                 ▼ drawing
//
// The tool keeps the clip and the opening it was opened on: every request
// names them, never the selection or the view of the moment (Claude is not on
// the phone, but a project opened meanwhile has clips of the same ids).

import type {
  BlurSettings,
  BlurShapeChoice,
  BlurStyleChoice,
  ClipOverlay,
  ClipView,
  EditRequest,
  ProjectView,
  SourceRegion,
  TrackedBlurView,
  TrackingEvent,
} from "$desktop/api/types";
import { findClip } from "$desktop/blur/blurTarget";
import { nextUnsureMoment } from "$desktop/blur/unsureMoments";
import { snapToFrame } from "$desktop/time/ticks";

import * as backend from "../api/editorBackend";
import { canFollow } from "../blur/blurGestures";
import { momentComingOnto } from "../editing/clipMoments";
import { frameRateOf } from "../editing/mainTrack";
import { describeEditorFailure, translate } from "../i18n/translate";

/** What the tool needs of the editor. */
export interface BlurToolHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  notice: string | null;
  failure: string | null;
  seek(ticks: number): void;
  pause(): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
  /** Shows the view an analysis answered with, as an edit's. */
  acceptAnalysisView(view: ProjectView): void;
}

export type BlurToolState =
  | { phase: "closed" }
  | { phase: "sheet" }
  | { phase: "drawing"; correctedEffectId: number | null }
  | { phase: "tracking"; correctedEffectId: number | null; analysedFrameCount: number; totalFrameCount: number };

/** The strength a style starts with when the user switches to it (the desktop's). */
export const DEFAULT_STRENGTH: Record<BlurStyleChoice, number> = { blur: 30, pixels: 24, mask: 30 };

/** The strengths the back end accepts (`validation.rs`): square sizes from 2, radii from 1. */
export function strengthLimitsOf(style: BlurStyleChoice): { minimum: number; maximum: number } {
  return style === "pixels" ? { minimum: 2, maximum: 512 } : { minimum: 1, maximum: 500 };
}

/** What the editor says when an analysis ends with `count` moments to check. */
function trackingNotice(isCorrection: boolean, count: number): string {
  if (isCorrection) {
    if (count === 0) return translate("blur.corrected");
    return count === 1 ? translate("blur.correctedOneToCheck") : translate("blur.correctedToCheck", { count });
  }
  if (count === 0) return translate("blur.added");
  return count === 1 ? translate("blur.addedOneToCheck") : translate("blur.addedToCheck", { count });
}

export class BlurTool {
  state = $state<BlurToolState>({ phase: "closed" });
  /** The clip the tool works on, from when it opened. */
  clipId = $state<number | null>(null);
  /** Where the clip is on the canvas at the playhead, and its blurs' boxes; `null` off the clip. */
  overlay = $state<ClipOverlay | null>(null);
  /** The box being drawn, in the source video's pixels. */
  region = $state<SourceRegion | null>(null);
  /** The shape of a new blur. */
  shape = $state<BlurShapeChoice>("ellipse");

  private openingIdentity: number | null = null;
  /** Bumped by every overlay asked: older answers are dropped. */
  private overlayNumber = 0;
  /** Bumped by every analysis started, and when the project is left: older events are ignored. */
  private analysisNumber = 0;

  constructor(private readonly host: BlurToolHost) {}

  /** The clip, while it is in the opening the tool was opened on. */
  get clip(): ClipView | null {
    const view = this.host.view;
    if (!view || this.clipId === null || view.openingIdentity !== this.openingIdentity) {
      return null;
    }
    return findClip(view, this.clipId) ?? null;
  }

  get blurs(): TrackedBlurView[] {
    return this.clip?.trackedBlurs ?? [];
  }

  /** Whether the drawn box can be followed now: on the clip and large enough. */
  get isReadyToFollow(): boolean {
    return this.state.phase === "drawing" && canFollow(this.region, this.overlay);
  }

  /** Whether the preview takes fingers: only while a box is drawn. */
  get isDrawing(): boolean {
    return this.state.phase === "drawing";
  }

  /**
   * Opens the tool on video clip `clipId`, with the playhead brought into it:
   * its blurs' sheet, or straight to drawing when it has none.
   */
  open(clipId: number): void {
    const view = this.host.view;
    const clip = view ? findClip(view, clipId) : undefined;
    if (!view || !clip || clip.kind !== "video") {
      return;
    }
    this.host.pause();
    this.clipId = clipId;
    this.openingIdentity = view.openingIdentity;
    const moment = momentComingOnto(clip, this.host.playheadTicks, frameRateOf(view));
    if (moment !== null) {
      this.host.seek(moment);
    }
    if (clip.trackedBlurs.length === 0) {
      void this.startDrawing(null);
    } else {
      this.state = { phase: "sheet" };
      void this.refreshOverlay();
    }
  }

  /** Leaves the tool (not while an analysis runs: *Stop* first). */
  close(): void {
    if (this.state.phase === "tracking") {
      return;
    }
    this.state = { phase: "closed" };
    this.region = null;
    this.overlay = null;
    this.clipId = null;
  }

  /** Back to the sheet from drawing (or closed, when the clip has no blur to list). */
  cancelDrawing(): void {
    if (this.state.phase !== "drawing") {
      return;
    }
    this.region = null;
    if (this.blurs.length === 0) {
      this.close();
    } else {
      this.state = { phase: "sheet" };
    }
  }

  /**
   * Draws a box for a new blur (`null`) or to correct blur
   * `correctedEffectId`, starting from its box at the playhead (once the
   * overlay there has come, unless a finger drew meanwhile).
   */
  async startDrawing(correctedEffectId: number | null): Promise<void> {
    this.host.pause();
    this.state = { phase: "drawing", correctedEffectId };
    this.region = null;
    await this.refreshOverlay();
    const state = this.state;
    if (correctedEffectId === null || this.region !== null || state.phase !== "drawing" || state.correctedEffectId !== correctedEffectId) {
      return;
    }
    const box = this.overlay?.blurBoxes.find((candidate) => candidate.effectId === correctedEffectId);
    this.region = box ? { ...box.region } : null;
  }

  setRegion(region: SourceRegion | null): void {
    if (this.state.phase === "drawing") {
      this.region = region;
    }
  }

  /** Asks again where the clip is at the playhead (the playhead moved, or the project changed). */
  async refreshOverlay(): Promise<void> {
    const clipId = this.clipId;
    if (clipId === null || this.state.phase === "closed") {
      return;
    }
    const number = ++this.overlayNumber;
    try {
      const overlay = await backend.getClipOverlay(clipId, this.host.playheadTicks);
      if (number === this.overlayNumber && clipId === this.clipId) {
        this.overlay = overlay;
      }
    } catch {
      if (number === this.overlayNumber) {
        this.overlay = null;
      }
    }
  }

  /** Follows the drawn box through the clip from the frame at the playhead. */
  async follow(): Promise<void> {
    const state = this.state;
    const { clipId, region, overlay } = this;
    const view = this.host.view;
    if (state.phase !== "drawing" || clipId === null || !view || !canFollow(region, overlay)) {
      return;
    }
    const correctedEffectId = state.correctedEffectId;
    const timeTicks = snapToFrame(this.host.playheadTicks, frameRateOf(view));
    const number = ++this.analysisNumber;
    this.state = { phase: "tracking", correctedEffectId, analysedFrameCount: 0, totalFrameCount: 0 };
    try {
      await backend.startRegionTracking(
        clipId,
        timeTicks,
        region,
        this.shape,
        correctedEffectId,
        this.openingIdentity,
        (event) => this.followTracking(event, number),
      );
    } catch (error) {
      if (number === this.analysisNumber) {
        this.host.failure = describeEditorFailure(error);
        this.state = { phase: "drawing", correctedEffectId };
      }
    }
  }

  /**
   * Place here: the corrected blur keeps the box on the frame at the playhead
   * only, with no new analysis (decision record 0130). One undo step.
   */
  async placeHere(): Promise<void> {
    const state = this.state;
    const { clipId, region, overlay } = this;
    const view = this.host.view;
    if (state.phase !== "drawing" || state.correctedEffectId === null || clipId === null || !view || !canFollow(region, overlay)) {
      return;
    }
    const timeTicks = snapToFrame(this.host.playheadTicks, frameRateOf(view));
    const effectId = state.correctedEffectId;
    this.state = { phase: "sheet" };
    this.region = null;
    await this.host.edit({ type: "placeBlurBox", clipId, effectId, timeTicks, region }, this.openingIdentity);
    void this.refreshOverlay();
  }

  /** Stops the analysis; nothing is added (the back end answers *cancelled*). */
  async stop(): Promise<void> {
    if (this.state.phase === "tracking") {
      await backend.cancelRegionTracking();
    }
  }

  /** The project was left (closed, or another opened): the back end stopped its analysis. */
  forget(): void {
    this.analysisNumber += 1;
    this.overlayNumber += 1;
    this.state = { phase: "closed" };
    this.region = null;
    this.overlay = null;
    this.clipId = null;
    this.openingIdentity = null;
  }

  /** A new view: the tool closes when its clip is gone (deleted, or another opening shown). */
  viewChanged(): void {
    if (this.state.phase !== "closed" && this.state.phase !== "tracking" && this.clip === null) {
      this.close();
    }
  }

  setEnabled(effectId: number, isEnabled: boolean): Promise<void> {
    return this.change((clipId) => ({ type: "setBlurEnabled", clipId, effectId, isEnabled }));
  }

  /** A new style starts at its own strength, as on the computer. */
  setStyle(blur: TrackedBlurView, style: BlurStyleChoice): Promise<void> {
    if (style === blur.settings.style) {
      return Promise.resolve();
    }
    return this.changeSettings(blur.effectId, { style, strength: DEFAULT_STRENGTH[style] });
  }

  setStrength(blur: TrackedBlurView, strength: number): Promise<void> {
    const { minimum, maximum } = strengthLimitsOf(blur.settings.style);
    const kept = Math.min(Math.max(Math.round(strength), minimum), maximum);
    return kept === blur.settings.strength ? Promise.resolve() : this.changeSettings(blur.effectId, { strength: kept });
  }

  setShape(blur: TrackedBlurView, shape: BlurShapeChoice): Promise<void> {
    return shape === blur.settings.shape ? Promise.resolve() : this.changeSettings(blur.effectId, { shape });
  }

  async remove(effectId: number): Promise<void> {
    await this.change((clipId) => ({ type: "removeBlur", clipId, effectId }));
    if (this.blurs.length === 0) {
      this.close();
    }
  }

  /** Moves the playhead to the clip's next moment to check (round to the first after the last). */
  lookAtNextMomentToCheck(): void {
    const view = this.host.view;
    const clipId = this.clipId;
    if (!view || clipId === null) {
      return;
    }
    const moment = nextUnsureMoment(view, this.host.playheadTicks, clipId);
    if (moment) {
      this.host.seek(moment.middleTicks);
      void this.refreshOverlay();
    }
  }

  // Only what changes: the view may be behind an earlier change not answered yet.
  private changeSettings(effectId: number, changes: Partial<BlurSettings>): Promise<void> {
    return this.change((clipId) => ({ type: "setBlurSettings", clipId, effectId, changes }));
  }

  private async change(request: (clipId: number) => EditRequest): Promise<void> {
    if (this.clipId !== null) {
      await this.host.edit(request(this.clipId), this.openingIdentity);
    }
  }

  private followTracking(event: TrackingEvent, number: number): void {
    const state = this.state;
    if (number !== this.analysisNumber || state.phase !== "tracking") {
      return;
    }
    switch (event.type) {
      case "progress":
        this.state = { ...state, analysedFrameCount: event.analysedFrameCount, totalFrameCount: event.totalFrameCount };
        return;
      case "finished": {
        this.host.acceptAnalysisView(event.view);
        const count = event.uncertainRangeCount + event.lostRangeCount;
        this.host.notice = trackingNotice(event.isCorrection, count);
        this.region = null;
        this.state = { phase: "sheet" };
        void this.refreshOverlay();
        return;
      }
      case "failed":
        this.host.failure = describeEditorFailure({ code: event.code, details: event.details });
        this.state = { phase: "drawing", correctedEffectId: state.correctedEffectId };
        return;
      case "cancelled":
        this.host.notice = translate("blur.stopped");
        this.state = { phase: "drawing", correctedEffectId: state.correctedEffectId };
        return;
    }
  }
}

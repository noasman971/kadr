// The blur tool (docs/ux.md, "Blurring a face"): drawing a box on the preview,
// adjusting it, then following it through the clip in the background. The same
// states correct an existing blur: its box at the playhead is dragged where the
// face really is, and the tracking starts again from there.
//
//   off ── start ──► drawing ── box drawn ──► adjusting ── confirm ──► tracking
//    ▲                  │  Escape                 │  Escape               │ finished,
//    └──────────────────┴─────────────────────────┘                       │ failed or
//    ▲                                                                    │ cancelled
//    └────────────────────────────────────────────────────────────────────┘
//
// The box is kept in the source video's pixels, where tracked blurs live; the
// preview draws it through the clip's mapping (`blur/sourceMapping.ts`).

import { backend } from "../api/backend";
import type { BlurShapeChoice, ClipOverlay, SourceRegion, TrackingEvent } from "../api/types";
import { blurTargetClip } from "../blur/blurTarget";
import { isLargeEnough, movedRegion } from "../blur/sourceMapping";
import { t } from "../i18n/i18n.svelte";
import { snapToFrame } from "../time/ticks";
import { editor } from "./editor.svelte";
import { describeError } from "./errors";
import { inspectorTab } from "./inspectorTab.svelte";
import { playback } from "./playback.svelte";
import { toasts } from "./toasts.svelte";

export type BlurToolPhase = "off" | "drawing" | "adjusting" | "tracking";

export interface TrackingProgressView {
  analysedFrameCount: number;
  totalFrameCount: number;
  elapsedSeconds: number;
}

/** Notices about the analysis replace each other. */
const TRACKING_TOAST_GROUP = "tracking";

class BlurTool {
  phase = $state<BlurToolPhase>("off");
  /** The clip being blurred. */
  clipId = $state<number | null>(null);
  /** The blur being corrected, or `null` for a new blur. */
  correctedEffectId = $state<number | null>(null);
  /** The box, in the source video's pixels, over the frame under the playhead. */
  region = $state<SourceRegion | null>(null);
  shape = $state<BlurShapeChoice>("ellipse");
  /**
   * Where the picture of the clip whose boxes the preview shows is, under the
   * playhead (fetched by the preview): the tool's clip while the tool is on.
   */
  overlay = $state<ClipOverlay | null>(null);
  progress = $state<TrackingProgressView>({ analysedFrameCount: 0, totalFrameCount: 0, elapsedSeconds: 0 });

  readonly isActive = $derived(this.phase === "drawing" || this.phase === "adjusting");

  /**
   * Numbers the analyses started here. When the window leaves the project, the
   * back end stops its analysis: what that analysis still sends is ignored, or
   * its clip id, box and result would land on the next project.
   */
  private analysisNumber = 0;

  constructor() {
    editor.onProjectLeft(() => this.leaveProject());
  }

  readonly isRegionLargeEnough = $derived(
    this.region !== null && this.overlay !== null && isLargeEnough(this.region, this.overlay.minimumRegionSide),
  );

  readonly percentDone = $derived(
    this.progress.totalFrameCount > 0
      ? Math.min(100, Math.floor((100 * this.progress.analysedFrameCount) / this.progress.totalFrameCount))
      : 0,
  );

  /** Seconds left, from the pace so far; `null` until there is a pace to go by. */
  readonly secondsLeft = $derived.by(() => {
    const { analysedFrameCount, totalFrameCount, elapsedSeconds } = this.progress;
    if (analysedFrameCount < 10 || elapsedSeconds <= 0) {
      return null;
    }
    return ((totalFrameCount - analysedFrameCount) * elapsedSeconds) / analysedFrameCount;
  });

  /** Why the tool cannot start now, as a sentence; `null` when it can. */
  unavailableReason(): string | null {
    const view = editor.view;
    if (this.phase === "tracking") {
      return t("blur.busy");
    }
    if (!view || !blurTargetClip(view, editor.selectedClipIds, editor.playheadTicks)) {
      return t("blur.noVideoHere");
    }
    return null;
  }

  /** Starts drawing on the clip under the playhead (the selected one if it shows). */
  start(): void {
    const view = editor.view;
    if (this.phase === "tracking" || !view) {
      return;
    }
    const clip = blurTargetClip(view, editor.selectedClipIds, editor.playheadTicks);
    if (!clip) {
      toasts.show({ tone: "info", message: t("blur.noVideoHere") });
      return;
    }
    playback.pause();
    this.clipId = clip.id;
    this.correctedEffectId = null;
    editor.selectedClipIds = [clip.id];
    // The inspector shows the clip's blurs, where the analysis will appear.
    inspectorTab.choose("blur");
    this.region = null;
    // The preview fetches the overlay when the clip it shows boxes for changes.
    // Starting on the selected clip whose blurs it already shows changes
    // nothing there, so that clip's overlay is kept: dropping it would leave
    // every box "too small" until the playhead moves.
    if (this.overlay?.clipId !== clip.id) {
      this.overlay = null;
    }
    this.phase = "drawing";
  }

  /** Starts correcting blur `effectId` of clip `clipId` from its box `region` at the playhead. */
  startCorrection(clipId: number, effectId: number, region: SourceRegion, shape: BlurShapeChoice): void {
    if (this.phase === "tracking") {
      return;
    }
    playback.pause();
    this.clipId = clipId;
    this.correctedEffectId = effectId;
    this.shape = shape;
    editor.selectedClipIds = [clipId];
    this.region = region;
    this.phase = "adjusting";
  }

  /** Moves the box by (dx, dy) source pixels (arrow keys). */
  nudge(dx: number, dy: number): void {
    const { region, overlay } = this;
    if (this.phase !== "adjusting" || !region || !overlay) {
      return;
    }
    this.region = movedRegion(region, { x: dx, y: dy }, overlay.visibleSource);
  }

  /** Leaves the tool without changing anything (not while tracking: see `cancelTracking`). */
  cancel(): void {
    if (this.isActive) {
      this.finish();
    }
  }

  /** The box was drawn or changed. */
  setRegion(region: SourceRegion): void {
    this.region = region;
    if (this.phase === "drawing") {
      this.phase = "adjusting";
    }
  }

  /**
   * Blur and follow: starts the analysis of the box, in the project shown (the
   * tool closes when the window leaves it). The request names that project:
   * one Claude opened while it waited is refused, its clip of the same id
   * being another clip.
   */
  async confirm(): Promise<void> {
    const { clipId, region } = this;
    if (this.phase !== "adjusting" || clipId === null || region === null || !this.isRegionLargeEnough) {
      return;
    }
    const openingIdentity = editor.shownOpeningIdentity();
    const timeTicks = snapToFrame(editor.playheadTicks, editor.frameRate);
    this.progress = { analysedFrameCount: 0, totalFrameCount: 0, elapsedSeconds: 0 };
    this.phase = "tracking";
    this.analysisNumber += 1;
    const analysisNumber = this.analysisNumber;
    const isCurrent = () => analysisNumber === this.analysisNumber;
    try {
      await backend.startRegionTracking(
        clipId,
        timeTicks,
        region,
        this.shape,
        this.correctedEffectId,
        openingIdentity,
        (event) => {
          if (isCurrent()) {
            this.handleEvent(event);
          }
        },
      );
    } catch (error) {
      if (isCurrent()) {
        // Refused before anything ran (box too small, outside the picture…): fix the box.
        this.phase = "adjusting";
        editor.showError(error);
      }
    }
  }

  /**
   * Place here: the corrected blur keeps the box on the frame under the
   * playhead only, with no new analysis (decision record 0130). One undo step.
   */
  async placeHere(): Promise<void> {
    const { clipId, region, correctedEffectId } = this;
    if (this.phase !== "adjusting" || clipId === null || region === null || correctedEffectId === null || !this.isRegionLargeEnough) {
      return;
    }
    const openingIdentity = editor.shownOpeningIdentity();
    const timeTicks = snapToFrame(editor.playheadTicks, editor.frameRate);
    this.finish();
    await editor.edit({ type: "placeBlurBox", clipId, effectId: correctedEffectId, timeTicks, region }, openingIdentity);
  }

  /** Stops the analysis; nothing is added. */
  cancelTracking(): void {
    if (this.phase === "tracking") {
      void backend.cancelRegionTracking();
    }
  }

  private handleEvent(event: TrackingEvent): void {
    switch (event.type) {
      case "progress":
        this.progress = event;
        return;
      case "finished": {
        editor.acceptView(event.view);
        editor.selectedClipIds = [event.clipId];
        this.finish();
        const rangeCount = event.uncertainRangeCount + event.lostRangeCount;
        const message = event.isCorrection
          ? rangeCount === 0
            ? t("blur.corrected")
            : t("blur.correctedWithRanges", { count: rangeCount })
          : rangeCount === 0
            ? t("blur.done")
            : t("blur.doneWithRanges", { count: rangeCount });
        toasts.show({
          tone: "success",
          group: TRACKING_TOAST_GROUP,
          message,
          action: editor.undoActionFor(event.view),
        });
        return;
      }
      case "failed": {
        const described = describeError({ code: event.code, details: event.details, fileName: null });
        // The box can be fixed and tried again, unless the clip is gone.
        this.phase = this.region && editor.view ? "adjusting" : "off";
        toasts.show({ tone: "error", group: TRACKING_TOAST_GROUP, message: described.message, details: described.details });
        return;
      }
      case "cancelled":
        this.finish();
        toasts.show({ tone: "info", group: TRACKING_TOAST_GROUP, message: t("blur.cancelled") });
        return;
    }
  }

  private finish(): void {
    this.phase = "off";
    this.region = null;
    this.correctedEffectId = null;
  }

  /** The window leaves the project (the back end stops its analysis): the tool closes. */
  private leaveProject(): void {
    this.analysisNumber += 1;
    this.finish();
    this.clipId = null;
    this.overlay = null;
  }
}

export const blurTool = new BlurTool();

// Steadying a shaky clip (docs/ux.md, "Steadying a shaky clip"): the camera's
// motion is measured in the background, one clip at a time, while editing goes
// on. When it ends, the back end has added the stabilisation to the project
// (one undo step) and sends the new view.
//
// Changing the smoothing, hiding or removing a stabilisation are ordinary edit
// requests (`editor.edit`, through `ClipStabilizationEdits`), instant: they need
// no new analysis.

import { backend } from "../api/backend";
import type { StabilizationEvent, StabilizationView } from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { editor } from "./editor.svelte";
import { describeError } from "./errors";
import { toasts } from "./toasts.svelte";

/** Notices about the analysis replace each other. */
const STABILIZATION_TOAST_GROUP = "stabilization";

/** Frames analysed per second on a 1080p video, for the estimate shown before starting. */
const ESTIMATED_FRAMES_ANALYSED_PER_SECOND = 80;

/** About how many seconds analysing `frameCount` frames takes, at least 1. */
export function estimatedAnalysisSeconds(frameCount: number): number {
  return Math.max(1, Math.ceil(frameCount / ESTIMATED_FRAMES_ANALYSED_PER_SECOND));
}

interface StabilizationProgress {
  analysedFrameCount: number;
  totalFrameCount: number;
  elapsedSeconds: number;
}

class Stabilization {
  /** The clip being analysed, or `null` when none is. */
  clipId = $state<number | null>(null);
  progress = $state<StabilizationProgress>({ analysedFrameCount: 0, totalFrameCount: 0, elapsedSeconds: 0 });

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

  /**
   * Numbers the analyses started here. When the window leaves the project, the
   * back end stops its analysis: what that analysis still sends is ignored, or
   * its progress and Stop button would show on the next project's clip of the
   * same id, and its end would be announced over that project.
   */
  private analysisNumber = 0;

  constructor() {
    editor.onProjectLeft(() => this.leaveProject());
  }

  /**
   * Starts measuring the camera's motion through clip `clipId` (again, if it is
   * stabilised), of the project shown. The request names that project: one
   * Claude opened while it waited is refused, its clip of the same id being
   * another clip.
   */
  async start(clipId: number): Promise<void> {
    if (this.clipId !== null) {
      return;
    }
    const openingIdentity = editor.shownOpeningIdentity();
    this.clipId = clipId;
    this.progress = { analysedFrameCount: 0, totalFrameCount: 0, elapsedSeconds: 0 };
    this.analysisNumber += 1;
    const analysisNumber = this.analysisNumber;
    const isCurrent = () => analysisNumber === this.analysisNumber;
    try {
      await backend.startClipStabilization(clipId, openingIdentity, (event) => {
        if (isCurrent()) {
          this.handleEvent(event);
        }
      });
    } catch (error) {
      if (isCurrent()) {
        this.clipId = null;
        editor.showError(error);
      }
    }
  }

  /** Stops the analysis; nothing is added. */
  stop(): void {
    if (this.clipId !== null) {
      void backend.cancelClipStabilization();
    }
  }

  handleEvent(event: StabilizationEvent): void {
    switch (event.type) {
      case "progress":
        this.progress = event;
        return;
      case "finished": {
        this.clipId = null;
        editor.acceptView(event.view);
        const zoomInPercent = Math.round((event.zoomFactor - 1) * 100);
        const message = event.isNew
          ? t("stabilize.done", { percent: zoomInPercent })
          : t("stabilize.analysedAgain", { percent: zoomInPercent });
        toasts.show({
          tone: "success",
          group: STABILIZATION_TOAST_GROUP,
          message,
          action: { label: t("toast.undo"), run: () => void editor.undo() },
        });
        return;
      }
      case "failed": {
        this.clipId = null;
        const described = describeError({ code: event.code, details: event.details, fileName: null });
        toasts.show({
          tone: "error",
          group: STABILIZATION_TOAST_GROUP,
          message: described.message,
          details: described.details,
        });
        return;
      }
      case "cancelled":
        this.clipId = null;
        toasts.show({ tone: "info", group: STABILIZATION_TOAST_GROUP, message: t("stabilize.cancelled") });
        return;
    }
  }

  /** The window leaves the project (the back end stops its analysis): no clip is analysed any more. */
  private leaveProject(): void {
    this.analysisNumber += 1;
    this.clipId = null;
    this.progress = { analysedFrameCount: 0, totalFrameCount: 0, elapsedSeconds: 0 };
  }
}

export const stabilization = new Stabilization();

/**
 * The settings edits of one clip's stabilisation, from the inspector's
 * Stabilise section. Like every inspector section, they go to the clip the
 * section was created on, in the project it was created on: the smoothing
 * field sends its value as the inspector closes (WebView2 blurs a typed number
 * while removing it), maybe after Claude opened another project where the same
 * id names another clip. That clip is not this one, so nothing is sent then.
 */
export class ClipStabilizationEdits {
  /** The edits of clip `clipId` of the project opened as `openingIdentity`. */
  constructor(
    private readonly openingIdentity: number | null,
    private readonly clipId: number,
  ) {}

  /** The clip's stabilisation as its project has it now; `null` once the clip, or its project, is gone. */
  current(): StabilizationView | null {
    return editor.clipOfOpening(this.openingIdentity, this.clipId)?.stabilization ?? null;
  }

  async setSmoothing(smoothingInSeconds: number): Promise<void> {
    const current = this.current();
    if (current && smoothingInSeconds !== current.smoothingInSeconds) {
      await editor.edit(
        { type: "setStabilizationSettings", clipId: this.clipId, effectId: current.effectId, changes: { smoothingInSeconds } },
        this.openingIdentity,
      );
    }
  }

  async toggleEnabled(): Promise<void> {
    const current = this.current();
    if (current) {
      await editor.edit(
        { type: "setStabilizationEnabled", clipId: this.clipId, effectId: current.effectId, isEnabled: !current.isEnabled },
        this.openingIdentity,
      );
    }
  }

  async remove(): Promise<void> {
    const current = this.current();
    if (current) {
      await editor.edit({ type: "removeStabilization", clipId: this.clipId, effectId: current.effectId }, this.openingIdentity);
    }
  }
}

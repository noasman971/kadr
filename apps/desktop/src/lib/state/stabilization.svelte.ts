// Steadying a shaky clip (docs/ux.md, "Steadying a shaky clip"): the camera's
// motion is measured in the background, one clip at a time, while editing goes
// on. When it ends, the back end has added the stabilisation to the project
// (one undo step) and sends the new view.
//
// Changing the smoothing, hiding or removing a stabilisation are ordinary edit
// requests (`editor.edit`), instant: they need no new analysis.

import { backend } from "../api/backend";
import type { StabilizationEvent } from "../api/types";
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

  /** Starts measuring the camera's motion through clip `clipId` (again, if it is stabilised). */
  async start(clipId: number): Promise<void> {
    if (this.clipId !== null) {
      return;
    }
    this.clipId = clipId;
    this.progress = { analysedFrameCount: 0, totalFrameCount: 0, elapsedSeconds: 0 };
    try {
      await backend.startClipStabilization(clipId, (event) => this.handleEvent(event));
    } catch (error) {
      this.clipId = null;
      editor.showError(error);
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
}

export const stabilization = new Stabilization();

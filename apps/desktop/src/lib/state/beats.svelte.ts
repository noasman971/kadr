// Finding a clip's beats (docs/ux.md, "Sound"; decision record 0112): the
// Sound inspector's "Detect beats" analyses the clip's sound in the
// background, then keeps the beats on the clip as markers (one undo step),
// shown on the timeline where edges snap to them. One detection runs at a
// time: a new one stops the previous one.
//
// The back end analyses a snapshot of the project, then keeps the beats only
// if the clip still plays the same file in the same opening
// (`beatClipChanged` otherwise): editing goes on meanwhile.

import { backend } from "../api/backend";
import type { ProjectView } from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { editor } from "./editor.svelte";
import { isSupersededError } from "./errors";
import { toasts } from "./toasts.svelte";

/** Notices about beats replace each other. */
const BEATS_TOAST_GROUP = "beats";

class BeatDetections {
  /** The clip whose beats are being found now, or `null`. */
  clipId = $state<number | null>(null);
  percentDone = $state(0);

  /**
   * Numbers the detections started here: what a stopped or replaced one still
   * sends is ignored, or its progress would show on the next project's clip
   * of the same id.
   */
  private detectionNumber = 0;

  constructor() {
    editor.onProjectLeft(() => this.forget());
  }

  /** Whether the beats of `clipId` are being found. */
  isDetecting(clipId: number): boolean {
    return this.clipId === clipId;
  }

  /**
   * Finds the beats of `clipId` in the project of `openingIdentity` and keeps
   * them on the clip. Failures are explained; a stopped one says nothing.
   */
  async detect(clipId: number, openingIdentity: number | null): Promise<void> {
    this.detectionNumber += 1;
    const detectionNumber = this.detectionNumber;
    const isCurrent = () => detectionNumber === this.detectionNumber;
    this.clipId = clipId;
    this.percentDone = 0;
    try {
      await editor.changesAskedSoFar();
      const view = await backend.detectClipBeats(clipId, openingIdentity, (fraction) => {
        if (isCurrent()) {
          this.percentDone = Math.min(100, Math.floor(fraction * 100));
        }
      });
      editor.acceptView(view);
      if (isCurrent()) {
        this.announce(clipId, view);
      }
    } catch (error) {
      if (isCurrent() && !isSupersededError(error)) {
        editor.showError(error);
      }
    } finally {
      if (isCurrent()) {
        this.clipId = null;
      }
    }
  }

  /** Stops the running detection; nothing changes. */
  stop(): void {
    if (this.clipId !== null) {
      this.forget();
      void backend.stopBeatDetection();
    }
  }

  private announce(clipId: number, view: ProjectView): void {
    const clip = view.tracks.flatMap((track) => track.clips).find((candidate) => candidate.id === clipId);
    const beats = clip?.beats;
    if (!beats) {
      return;
    }
    const count = beats.beatTicks.length;
    // Along a speed curve the tempo changes, so the back end gives none.
    const message = clip.speedCurve
      ? t("beats.foundAlongCurve", { count })
      : beats.tempoBpm === null
        ? t("beats.foundWithoutTempo", { count })
        : t("beats.found", { count, tempo: Math.round(beats.tempoBpm) });
    toasts.show({ tone: "success", group: BEATS_TOAST_GROUP, message, action: editor.undoActionFor(view) });
  }

  private forget(): void {
    this.detectionNumber += 1;
    this.clipId = null;
    this.percentDone = 0;
  }
}

export const beats = new BeatDetections();

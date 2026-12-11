// How loud clips sound (docs/ux.md, "Sound"; decision record 0086): the
// inspectors measure the integrated loudness (EBU R128, in LUFS) of one clip
// or of every clip with sound, in the background, and can bring them to a
// target in one undo step. One measure runs at a time: a new one stops the
// previous one.
//
// The back end measures a snapshot of the project, then applies the volumes
// only if no measured clip changed meanwhile (`loudnessClipChanged`
// otherwise): editing goes on while it measures.

import { backend } from "../api/backend";
import type { ClipView, LoudnessReport, ProjectView } from "../api/types";
import { t, translations } from "../i18n/i18n.svelte";
import { editor } from "./editor.svelte";
import { isSupersededError } from "./errors";
import { toasts } from "./toasts.svelte";

/** The target most online platforms use (YouTube, Spotify, TikTok…). */
export const DEFAULT_LOUDNESS_TARGET_LUFS = -14;
/** The targets the engine accepts (`kadr_engine::loudness`). */
export const LOUDNESS_TARGET_RANGE = { minimum: -40, maximum: -5 } as const;

/** Notices about loudness replace each other. */
const LOUDNESS_TOAST_GROUP = "loudness";

/** What a measure is about: one clip, or every clip with sound. */
export type LoudnessScope = { kind: "clip"; clipId: number } | { kind: "allClips" };

/**
 * What decides how loud a clip sounds: a measure of the clip stays true while
 * this stays the same (the track's mute does not count).
 */
export function soundStateOf(clip: ClipView): string {
  return JSON.stringify([
    clip.mediaId,
    clip.sourceStartTicks,
    clip.sourceEndTicks,
    clip.speed,
    clip.volume,
    clip.soundFades,
    clip.keepsPitch,
    clip.soundEffects,
  ]);
}

/** "−14.2 LUFS", or "silent". */
export function formatLoudness(lufs: number | null): string {
  return lufs === null ? t("loudness.silent") : t("loudness.value", { lufs: formatLufs(lufs) });
}

/** A loudness to read (not to type back): one decimal, a true minus sign. */
function formatLufs(lufs: number): string {
  return translations.formatNumber(lufs, 1).replace(/^-/, "−");
}

class LoudnessMeasures {
  /** What is being measured now, or `null`. */
  scope = $state<LoudnessScope | null>(null);
  /** Whether the running measure will then set the volumes. */
  isNormalizing = $state(false);
  percentDone = $state(0);
  /** The target the inspectors offer: the last one chosen. */
  targetLufs = $state(DEFAULT_LOUDNESS_TARGET_LUFS);

  /**
   * Numbers the measures started here: what a stopped or replaced one still
   * sends is ignored, or its progress would show on the next project's clip
   * of the same id.
   */
  private measureNumber = 0;

  constructor() {
    editor.onProjectLeft(() => this.forget());
  }

  /** Whether `scope` is the one being measured. */
  isMeasuring(scope: LoudnessScope): boolean {
    const current = this.scope;
    if (current === null || current.kind !== scope.kind) {
      return false;
    }
    return current.kind === "allClips" || (scope.kind === "clip" && current.clipId === scope.clipId);
  }

  /**
   * Measures `scope` in the project of `openingIdentity`; changes nothing.
   * Returns the measure, or `null` when it failed (explained) or was stopped.
   */
  async measure(scope: LoudnessScope, openingIdentity: number | null): Promise<LoudnessReport | null> {
    return this.run(scope, false, async (onProgress) => {
      await editor.changesAskedSoFar();
      return backend.measureClipLoudness(clipIdsOf(scope), openingIdentity, onProgress);
    });
  }

  /**
   * Measures `scope`, then sets the volumes so that each clip sounds as loud
   * as `targetLufs` (one undo step, announced with an Undo).
   */
  async normalize(
    scope: LoudnessScope,
    targetLufs: number,
    openingIdentity: number | null,
  ): Promise<LoudnessReport | null> {
    return this.run(scope, true, async (onProgress) => {
      await editor.changesAskedSoFar();
      const response = await backend.normalizeClipLoudness(clipIdsOf(scope), targetLufs, openingIdentity, onProgress);
      editor.acceptView(response.view);
      this.announceNormalized(response.report, targetLufs, response.view);
      return response.report;
    });
  }

  /** Stops the running measure; nothing changes. */
  stop(): void {
    if (this.scope !== null) {
      this.forget();
      void backend.stopLoudnessMeasure();
    }
  }

  private async run(
    scope: LoudnessScope,
    isNormalizing: boolean,
    measure: (onProgress: (fraction: number) => void) => Promise<LoudnessReport>,
  ): Promise<LoudnessReport | null> {
    this.measureNumber += 1;
    const measureNumber = this.measureNumber;
    const isCurrent = () => measureNumber === this.measureNumber;
    this.scope = scope;
    this.isNormalizing = isNormalizing;
    this.percentDone = 0;
    try {
      const report = await measure((fraction) => {
        if (isCurrent()) {
          this.percentDone = Math.min(100, Math.floor(fraction * 100));
        }
      });
      return isCurrent() ? report : null;
    } catch (error) {
      if (isCurrent() && !isSupersededError(error)) {
        editor.showError(error);
      }
      return null;
    } finally {
      if (isCurrent()) {
        this.scope = null;
      }
    }
  }

  private announceNormalized(report: LoudnessReport, targetLufs: number, view: ProjectView): void {
    const limitedCount = report.clips.filter((clip) => clip.isLimitedByMaximumVolume).length;
    const target = formatLufs(targetLufs);
    let message =
      report.changedClipCount === 0
        ? t("loudness.nothingChanged", { target })
        : t("loudness.normalized", { count: report.changedClipCount, target });
    if (limitedCount > 0) {
      message += ` ${t("loudness.limited", { count: limitedCount })}`;
    }
    toasts.show({
      tone: limitedCount > 0 ? "info" : "success",
      group: LOUDNESS_TOAST_GROUP,
      message,
      ...(report.changedClipCount > 0 ? { action: editor.undoActionFor(view) } : {}),
    });
  }

  private forget(): void {
    this.measureNumber += 1;
    this.scope = null;
    this.isNormalizing = false;
    this.percentDone = 0;
  }
}

function clipIdsOf(scope: LoudnessScope): number[] {
  return scope.kind === "clip" ? [scope.clipId] : [];
}

export const loudness = new LoudnessMeasures();

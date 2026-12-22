// The Sound sheet's automatic tools (phase 9q, decision record 0143): the
// clip's silences, found in the background and then cut out in one undo step,
// and its beats, found in the background and kept as markers.
//
// They work on the clip and the opening the sheet was opened on (the sheet's
// `ClipSettingsTool`). A search's cuts are sent only while the clip and the
// settings are as they were searched (`removableCuts`, the desktop's rule):
// an undo can move the clip while the sheet is open, and old cuts would then
// fall on speech. Every search is numbered, so the answer of one stopped or
// replaced is ignored.

import { isCommandError, type ClipView, type SilencePlan, type SilenceSearchSettings } from "$desktop/api/types";
import { DEFAULT_SILENCE_SEARCH_SETTINGS, removableCuts, silenceSearchKey } from "$desktop/silences/silencePlan";

import * as backend from "../api/editorBackend";
import { describeEditorFailure, formatNumber, translate, translateDesktopText } from "../i18n/translate";
import type { ClipSettingsHost } from "./clipSettings.svelte";

/** The silences' search: not started, listening (0 to 1 done), or what it found. */
export type SilenceSearchState =
  | { phase: "idle" }
  | { phase: "searching"; fraction: number }
  | { phase: "found"; plan: SilencePlan; key: string };

/** The beats' detection: idle, or listening (0 to 1 done). */
export type BeatDetectionState = { phase: "idle" } | { phase: "detecting"; fraction: number };

/** The silences the sheet offers to shorten: at least this long, in seconds. */
export const SHORTEST_SILENCE_CHOICES = [0.3, 0.5, 1, 2] as const;

const TICKS_PER_SECOND = 705_600_000;

/** What the tools need of the sheet they belong to. */
export interface SoundSheetClip {
  /** The clip, while it is in the opening the sheet was opened on. */
  readonly clip: ClipView | null;
  /** That opening. */
  readonly opening: number | null;
}

/** The notice after beats were found on `clip` (the desktop's words). */
export function beatsFoundNotice(clip: ClipView): string {
  const beats = clip.beats;
  const count = beats?.beatTicks.length ?? 0;
  if (clip.speedCurve) {
    return translateDesktopText("beats.foundAlongCurve", { count });
  }
  if (!beats || beats.tempoBpm === null) {
    return translateDesktopText("beats.foundWithoutTempo", { count });
  }
  return translateDesktopText("beats.found", { count, tempo: Math.round(beats.tempoBpm) });
}

export class SoundAnalyses {
  silences = $state<SilenceSearchState>({ phase: "idle" });
  /** Silences shorter than this stay as they are. */
  shortestSilenceSeconds = $state<number>(DEFAULT_SILENCE_SEARCH_SETTINGS.minimumSilenceInSeconds);
  beats = $state<BeatDetectionState>({ phase: "idle" });

  private searchNumber = 0;
  private detectionNumber = 0;

  constructor(
    private readonly sheet: SoundSheetClip,
    private readonly host: ClipSettingsHost,
  ) {}

  /** The search's settings: the engine's, with the shortest silence chosen. */
  get settings(): SilenceSearchSettings {
    return { ...DEFAULT_SILENCE_SEARCH_SETTINGS, minimumSilenceInSeconds: this.shortestSilenceSeconds };
  }

  /** The cuts *Cut the silences* would send now; `null` when there is nothing to cut. */
  get cuts(): Array<{ startTicks: number; endTicks: number }> | null {
    const clip = this.sheet.clip;
    if (!clip || this.silences.phase !== "found") {
      return null;
    }
    return removableCuts(this.silences.plan, this.silences.key, silenceSearchKey(this.settings, clip));
  }

  /** Looks for the clip's silences with the settings chosen; changes nothing. */
  async findSilences(): Promise<void> {
    const clip = this.sheet.clip;
    if (!clip) {
      return;
    }
    const settings = this.settings;
    const key = silenceSearchKey(settings, clip);
    const number = ++this.searchNumber;
    this.silences = { phase: "searching", fraction: 0 };
    try {
      const plan = await backend.findClipSilences(clip.id, settings, this.sheet.opening, (fraction) => {
        if (number === this.searchNumber) {
          this.silences = { phase: "searching", fraction };
        }
      });
      if (number === this.searchNumber) {
        this.silences = { phase: "found", plan, key };
      }
    } catch (error) {
      if (number === this.searchNumber) {
        this.silences = { phase: "idle" };
        if (!isSupersededError(error)) {
          this.host.failure = describeEditorFailure(error);
        }
      }
    }
  }

  /** Chooses the shortest silence to shorten, and looks again. */
  setShortestSilence(seconds: number): Promise<void> {
    this.shortestSilenceSeconds = seconds;
    return this.findSilences();
  }

  /** Cuts the silences found out of the clip, the later clips of its track following (one undo step). */
  async cutSilences(): Promise<void> {
    const clip = this.sheet.clip;
    const cuts = this.cuts;
    if (!clip || !cuts || this.silences.phase !== "found") {
      return;
    }
    const removedSeconds = this.silences.plan.removedTicks / TICKS_PER_SECOND;
    this.silences = { phase: "idle" };
    const revisionBefore = this.host.view?.revision ?? null;
    await this.host.edit({ type: "removeSilences", clipId: clip.id, cuts }, this.sheet.opening);
    const view = this.host.view;
    // A refused edit leaves the view as it was (and says why).
    if (view && view.revision !== revisionBefore && view.openingIdentity === this.sheet.opening) {
      this.host.notice = translate(cuts.length === 1 ? "sound.silenceCut" : "sound.silencesCut", {
        count: cuts.length,
        seconds: formatNumber(removedSeconds, 1),
      });
    }
  }

  /** Finds the clip's beats and keeps them on it as markers (one undo step). */
  async detectBeats(): Promise<void> {
    const clip = this.sheet.clip;
    if (!clip || this.beats.phase === "detecting") {
      return;
    }
    const number = ++this.detectionNumber;
    this.beats = { phase: "detecting", fraction: 0 };
    try {
      const view = await backend.detectClipBeats(clip.id, this.sheet.opening, (fraction) => {
        if (number === this.detectionNumber) {
          this.beats = { phase: "detecting", fraction };
        }
      });
      // The clip has its beats, even if the detection was stopped just before.
      this.host.acceptAnalysisView(view);
      if (number !== this.detectionNumber) {
        return;
      }
      const found = this.sheet.clip;
      if (found) {
        this.host.notice = beatsFoundNotice(found);
      }
    } catch (error) {
      if (number === this.detectionNumber && !isSupersededError(error)) {
        this.host.failure = describeEditorFailure(error);
      }
    } finally {
      if (number === this.detectionNumber) {
        this.beats = { phase: "idle" };
      }
    }
  }

  /** Stops the beats' detection; nothing changes. */
  async stopBeats(): Promise<void> {
    this.detectionNumber += 1;
    this.beats = { phase: "idle" };
    await backend.stopBeatDetection();
  }

  /** Forgets the clip's beat markers (one undo step). */
  async forgetBeats(): Promise<void> {
    const clip = this.sheet.clip;
    if (clip?.beats) {
      await this.host.edit({ type: "removeBeats", clipId: clip.id }, this.sheet.opening);
    }
  }

  /** The sheet closes: running searches stop, and what they found is forgotten. */
  stop(): void {
    if (this.silences.phase === "searching") {
      void backend.stopSilenceSearch();
    }
    if (this.beats.phase === "detecting") {
      void backend.stopBeatDetection();
    }
    this.reset();
  }

  /** Forgets everything, without asking the back end (it stopped the searches itself). */
  reset(): void {
    this.searchNumber += 1;
    this.detectionNumber += 1;
    this.silences = { phase: "idle" };
    this.beats = { phase: "idle" };
    this.shortestSilenceSeconds = DEFAULT_SILENCE_SEARCH_SETTINGS.minimumSilenceInSeconds;
  }
}

function isSupersededError(error: unknown): boolean {
  return isCommandError(error) && error.code === "superseded";
}

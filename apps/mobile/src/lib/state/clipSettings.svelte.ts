// The Sound and Speed sheets' state (phase 9m, decision record 0142): which
// sheet is open on which clip, and *Even out the loudness* while it measures.
// The Sound sheet's silences and beats are `soundAnalyses.svelte.ts`' (phase
// 9q, decision record 0143).
//
// Like the blur tool, the sheets keep the clip and the opening they were
// opened on: every request names them, never the selection or the view of the
// moment, and a project opened meanwhile closes them (its clips have the same
// ids). The requests themselves are `editing/soundAndSpeed.ts`'.

import {
  isCommandError,
  type ClipView,
  type EditRequest,
  type ProjectView,
  type SpeedPreset,
  type VoicePresetChoice,
} from "$desktop/api/types";
import { findClip } from "$desktop/blur/blurTarget";

import * as backend from "../api/editorBackend";
import { momentComingOnto } from "../editing/clipMoments";
import { frameRateOf } from "../editing/mainTrack";
import {
  LOUDNESS_TARGET_LUFS,
  directionRequest,
  effectEnabledRequest,
  extractSoundRequest,
  fadeRequest,
  keepsPitchRequest,
  loudnessOutcomeOf,
  removeEffectRequest,
  speedCurveRequest,
  speedRequest,
  voicePresetRequest,
  volumeRequest,
} from "../editing/soundAndSpeed";
import { describeEditorFailure, translate } from "../i18n/translate";
import { SoundAnalyses } from "./soundAnalyses.svelte";

/** What the sheets need of the editor. */
export interface ClipSettingsHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  notice: string | null;
  failure: string | null;
  pause(): void;
  seek(ticks: number): void;
  select(clipId: number | null): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
  /** Sends the edit made of the view as the edits asked before it left it. */
  editInTurn(requestFor: (view: ProjectView) => EditRequest | null, openingIdentity: number | null): Promise<number[]>;
  /** Shows the view a background job answered with, as an edit's. */
  acceptAnalysisView(view: ProjectView): void;
}

/** Which settings sheet is open. */
export type ClipSheet = "sound" | "speed";

/** *Even out the loudness*: idle, or listening to the clip (0 to 1 done). */
export type LoudnessMeasureState = { phase: "idle" } | { phase: "measuring"; fraction: number };

const LOUDNESS_NOTICES = {
  evenedOut: "sound.evenedOut",
  alreadyEven: "sound.alreadyEven",
  limited: "sound.limited",
  silent: "sound.silent",
} as const;

export class ClipSettingsTool {
  sheet = $state<ClipSheet | null>(null);
  /** The clip the sheet is open on, from when it opened. */
  clipId = $state<number | null>(null);
  loudness = $state<LoudnessMeasureState>({ phase: "idle" });
  /** The Sound sheet's silences and beats. */
  readonly analyses: SoundAnalyses;

  private openingIdentity: number | null = null;
  /** Bumped by every measure started, and when the sheet closes: older answers are ignored. */
  private measureNumber = 0;

  constructor(private readonly host: ClipSettingsHost) {
    this.analyses = new SoundAnalyses(this, host);
  }

  /** The opening the sheet was opened on. */
  get opening(): number | null {
    return this.openingIdentity;
  }

  /** The clip, while it is in the opening the sheet was opened on. */
  get clip(): ClipView | null {
    const view = this.host.view;
    if (!view || this.clipId === null || view.openingIdentity !== this.openingIdentity) {
      return null;
    }
    return findClip(view, this.clipId) ?? null;
  }

  /**
   * Opens `sheet` on clip `clipId` of the view shown; playback pauses, and the
   * playhead comes onto the clip: a volume with keyframes changes where it is.
   */
  open(sheet: ClipSheet, clipId: number): void {
    this.host.pause();
    if (this.clipId !== clipId) {
      this.analyses.stop();
    }
    this.sheet = sheet;
    this.clipId = clipId;
    const view = this.host.view;
    this.openingIdentity = view?.openingIdentity ?? null;
    const clip = this.clip;
    const moment = view && clip ? momentComingOnto(clip, this.host.playheadTicks, frameRateOf(view)) : null;
    if (moment !== null) {
      this.host.seek(moment);
    }
  }

  /** Closes the sheet; a running loudness measure, silence search or beat detection stops. */
  close(): void {
    if (this.loudness.phase === "measuring") {
      void backend.stopLoudnessMeasure();
    }
    this.analyses.stop();
    this.closeWithoutStopping();
  }

  /** Closes the sheet when its clip is gone (deleted, or undone away). */
  viewChanged(): void {
    if (this.sheet !== null && this.clip === null) {
      this.close();
    }
  }

  /** The project was left: the back end stopped the measure already. */
  forget(): void {
    this.closeWithoutStopping();
  }

  setVolume(percent: number): Promise<void> {
    return this.change((clip) => volumeRequest(clip, percent, this.host.playheadTicks));
  }

  setFade(edge: "in" | "out", seconds: number): Promise<void> {
    return this.change((clip) => fadeRequest(clip, edge, seconds));
  }

  applyVoicePreset(preset: VoicePresetChoice | null): Promise<void> {
    return this.change((clip) => voicePresetRequest(clip, preset));
  }

  setEffectEnabled(effectId: number, isEnabled: boolean): Promise<void> {
    return this.change((clip) => effectEnabledRequest(clip, effectId, isEnabled));
  }

  removeEffect(effectId: number): Promise<void> {
    return this.change((clip) => removeEffectRequest(clip, effectId));
  }

  setSpeed(speed: number): Promise<void> {
    return this.changeInView((view, clip) => speedRequest(view, clip, speed));
  }

  /**
   * Gives the clip a ready-made speed curve, or none (`null`): normal speed
   * again. *None* is lit for every clip without a curve and does nothing to it:
   * it would take away the speed chosen above.
   */
  async setSpeedCurve(preset: SpeedPreset | null): Promise<void> {
    const { clipId, openingIdentity } = this;
    if (this.clip === null) {
      return;
    }
    await this.host.editInTurn((view) => {
      const clip = clipId === null ? undefined : findClip(view, clipId);
      return clip && (preset !== null || clip.speedCurve) ? speedCurveRequest(view, clip, preset) : null;
    }, openingIdentity);
  }

  setBackwards(isBackwards: boolean): Promise<void> {
    return this.change((clip) => directionRequest(clip, isBackwards));
  }

  setKeepsPitch(keepsPitch: boolean): Promise<void> {
    return this.change((clip) => keepsPitchRequest(clip, keepsPitch));
  }

  /** Moves the video's sound to a sound lane of its own, selects it there and closes the sheet. */
  async extractSound(): Promise<void> {
    const clip = this.clip;
    if (!clip) {
      return;
    }
    const opening = this.openingIdentity;
    const created = await this.host.edit(extractSoundRequest(clip), opening);
    const sound = created[0];
    if (sound !== undefined && this.host.view?.openingIdentity === opening) {
      // Beats still being found would land as a step after the extraction, which Undo would then leave.
      this.close();
      this.host.select(sound);
      this.host.notice = translate("sound.extracted");
    }
  }

  /** Measures the clip, then sets its volume so it sounds as loud as online videos (one undo step). */
  async evenOutLoudness(): Promise<void> {
    const clip = this.clip;
    if (!clip || this.loudness.phase === "measuring") {
      return;
    }
    const number = ++this.measureNumber;
    this.loudness = { phase: "measuring", fraction: 0 };
    try {
      const response = await backend.normalizeClipLoudness(
        [clip.id],
        LOUDNESS_TARGET_LUFS,
        this.openingIdentity,
        (fraction) => {
          if (number === this.measureNumber) {
            this.loudness = { phase: "measuring", fraction };
          }
        },
      );
      // The project changed, even if the sheet was closed just before.
      this.host.acceptAnalysisView(response.view);
      if (number !== this.measureNumber) {
        return;
      }
      this.host.notice = translate(LOUDNESS_NOTICES[loudnessOutcomeOf(response.report, clip.id)]);
    } catch (error) {
      if (number === this.measureNumber && !(isCommandError(error) && error.code === "superseded")) {
        this.host.failure = describeEditorFailure(error);
      }
    } finally {
      if (number === this.measureNumber) {
        this.loudness = { phase: "idle" };
      }
    }
  }

  /** Stops *Even out the loudness*; the volume stays as it was. */
  async stopLoudness(): Promise<void> {
    this.measureNumber += 1;
    this.loudness = { phase: "idle" };
    await backend.stopLoudnessMeasure();
  }

  private closeWithoutStopping(): void {
    this.analyses.reset();
    this.measureNumber += 1;
    this.loudness = { phase: "idle" };
    this.sheet = null;
    this.clipId = null;
    this.openingIdentity = null;
  }

  private change(requestFor: (clip: ClipView) => EditRequest): Promise<void> {
    return this.changeInView((_, clip) => requestFor(clip));
  }

  private async changeInView(requestFor: (view: ProjectView, clip: ClipView) => EditRequest): Promise<void> {
    const view = this.host.view;
    const clip = this.clip;
    if (view && clip) {
      await this.host.edit(requestFor(view, clip), this.openingIdentity);
    }
  }
}

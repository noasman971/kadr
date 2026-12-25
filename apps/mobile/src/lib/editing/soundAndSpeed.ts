// The Sound and Speed sheets' numbers and requests (phase 9m, decision record
// 0142), kept apart from the sheets so they can be tested without a screen.
//
// A clip on the main track keeps the track closed up when its speed changes
// its length: its requests ask the later clips to follow its end
// (`movesLaterClips`). A sound on a sound lane leaves its neighbours where
// they are, as its moves do (`audioLanes.ts`). An overlay has its own requests:
// one that gets longer than the room on its lane goes to a lane above.

import type {
  ClipDirection,
  ClipView,
  EditRequest,
  LoudnessReport,
  ProjectView,
  SpeedPreset,
  VoicePresetChoice,
} from "$desktop/api/types";
import { valueAt } from "$desktop/keyframes/keyframes";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { mainTrackOf } from "./mainTrack";
import { overlayOf } from "./overlayLanes";

/** The slowest and fastest speeds the engine plays (`PlaybackSpeed`). */
export const SLOWEST_SPEED = 0.1;
export const FASTEST_SPEED = 16;
/** The speeds offered as buttons; the slider reaches the others. */
export const SPEED_CHOICES = [0.5, 1, 1.5, 2, 3] as const;
/** The ready-made speed curves, in the order the sheet shows them. */
export const SPEED_PRESETS: readonly SpeedPreset[] = ["montage", "hero", "bullet", "flashIn", "flashOut"];
/** The voice presets, in the order the sheet shows them. */
export const VOICE_PRESETS: readonly VoicePresetChoice[] = ["deeper", "higher", "robot", "telephone", "radio"];
/** The volume slider's end, in percent, unless the clip is louder already (up to 400 % on the computer). */
export const VOLUME_SLIDER_PERCENT = 200;
/** The fade sliders' end, in seconds, unless the clip is shorter. */
export const LONGEST_FADE_SECONDS = 10;
/** The loudness online videos aim at, which *Even out the loudness* brings a clip to. */
export const LOUDNESS_TARGET_LUFS = -14;

/** Whether the Sound tool applies: a clip that plays sound (a video with sound, a sound). */
export function hasSoundSettings(clip: ClipView): boolean {
  return clip.hasSound;
}

/** Whether the Speed tool applies: a video or a sound (a photo or a freeze frame has no motion). */
export function hasSpeedSettings(clip: ClipView): boolean {
  return clip.kind === "video" || clip.kind === "audio";
}

/** Whether `clip` is on the project's main track, whose later clips follow its end. */
export function isOnMainTrack(view: ProjectView, clip: ClipView): boolean {
  return mainTrackOf(view)?.id === clip.trackId;
}

/** Whether the clip's sound can go to a sound lane of its own: a video on the main track that still plays it. */
export function canExtractSound(view: ProjectView, clip: ClipView): boolean {
  return clip.kind === "video" && clip.hasSound && isOnMainTrack(view, clip);
}

/** The speed the slider shows at `position` (0 to 1), evenly spaced in ratios. */
export function speedAtSliderPosition(position: number): number {
  const clamped = Math.min(1, Math.max(0, position));
  return roundedSpeed(SLOWEST_SPEED * (FASTEST_SPEED / SLOWEST_SPEED) ** clamped);
}

/** Where `speed` sits on the slider (0 to 1). */
export function sliderPositionOfSpeed(speed: number): number {
  const clamped = Math.min(FASTEST_SPEED, Math.max(SLOWEST_SPEED, speed));
  return Math.log(clamped / SLOWEST_SPEED) / Math.log(FASTEST_SPEED / SLOWEST_SPEED);
}

/** A speed rounded as people say it: to a hundredth below 1×, a tenth above. */
export function roundedSpeed(speed: number): number {
  return speed < 1 ? Math.round(speed * 100) / 100 : Math.round(speed * 10) / 10;
}

/** The clip's volume at the playhead, in percent (its keyframes' value there when it is animated). */
export function volumePercentAt(clip: ClipView, playheadTicks: number): number {
  const offset = Math.min(Math.max(playheadTicks - clip.startTicks, 0), clip.durationTicks);
  return Math.round(valueAt(clip.volume, offset) * 100);
}

/** Where the volume slider ends: 200 %, or the clip's own volume when it is louder. */
export function volumeSliderMaximum(volumePercent: number): number {
  return Math.max(VOLUME_SLIDER_PERCENT, Math.ceil(volumePercent));
}

/** Where a fade slider ends, in seconds: 10, or the clip's length when shorter (to a tenth). */
export function fadeSliderMaximumSeconds(clip: ClipView): number {
  const clipSeconds = Math.floor((clip.durationTicks / TICKS_PER_SECOND) * 10) / 10;
  return Math.max(0.1, Math.min(LONGEST_FADE_SECONDS, clipSeconds));
}

/** A length in ticks as seconds to a tenth, as the fade sliders show it. */
export function secondsOf(ticks: number): number {
  return Math.round((ticks / TICKS_PER_SECOND) * 10) / 10;
}

export function volumeRequest(clip: ClipView, percent: number, playheadTicks: number): EditRequest {
  return { type: "setClipValue", clipId: clip.id, value: "volume", amount: percent / 100, timeTicks: playheadTicks };
}

export function fadeRequest(clip: ClipView, edge: "in" | "out", seconds: number): EditRequest {
  const ticks = Math.round(Math.max(0, seconds) * TICKS_PER_SECOND);
  const changes = edge === "in" ? { fadeInTicks: ticks } : { fadeOutTicks: ticks };
  return { type: "setSoundFades", clipId: clip.id, changes };
}

export function voicePresetRequest(clip: ClipView, preset: VoicePresetChoice | null): EditRequest {
  return { type: "applyVoicePreset", clipId: clip.id, preset };
}

export function effectEnabledRequest(clip: ClipView, effectId: number, isEnabled: boolean): EditRequest {
  return { type: "setSoundEffectEnabled", clipId: clip.id, effectId, isEnabled };
}

export function removeEffectRequest(clip: ClipView, effectId: number): EditRequest {
  return { type: "removeSoundEffect", clipId: clip.id, effectId };
}

export function extractSoundRequest(clip: ClipView): EditRequest {
  return { type: "extractAudio", clipId: clip.id };
}

export function speedRequest(view: ProjectView, clip: ClipView, speed: number): EditRequest {
  const clamped = Math.min(FASTEST_SPEED, Math.max(SLOWEST_SPEED, speed));
  if (overlayOf(view, clip.id)) {
    return { type: "setOverlaySpeed", clipId: clip.id, speed: clamped };
  }
  return { type: "setClipSpeed", clipId: clip.id, speed: clamped, movesLaterClips: isOnMainTrack(view, clip) };
}

/** A ready-made curve for the clip, or none (`null`: one speed again, normal). */
export function speedCurveRequest(view: ProjectView, clip: ClipView, preset: SpeedPreset | null): EditRequest {
  const curve = preset === null ? {} : { preset };
  if (overlayOf(view, clip.id)) {
    return { type: "setOverlaySpeedCurve", clipId: clip.id, ...curve };
  }
  return {
    type: "setClipSpeedCurve",
    clipId: clip.id,
    ...curve,
    movesLaterClips: isOnMainTrack(view, clip),
  };
}

/** Backwards plays the pictures and the sound backwards; forwards as filmed. */
export function directionRequest(clip: ClipView, isBackwards: boolean): EditRequest {
  const direction: ClipDirection = isBackwards ? "reversed" : "forward";
  return { type: "setClipDirection", clipId: clip.id, direction };
}

export function keepsPitchRequest(clip: ClipView, keepsPitch: boolean): EditRequest {
  return { type: "setSpeedKeepsPitch", clipId: clip.id, keepsPitch };
}

/** What *Even out the loudness* did to one clip, as the editor says it. */
export type LoudnessOutcome = "evenedOut" | "alreadyEven" | "limited" | "silent";

export function loudnessOutcomeOf(report: LoudnessReport, clipId: number): LoudnessOutcome {
  const clip = report.clips.find((measured) => measured.clipId === clipId);
  if (!clip || clip.loudnessLufs === null) {
    return "silent";
  }
  if (clip.isLimitedByMaximumVolume) {
    return "limited";
  }
  return report.changedClipCount === 0 ? "alreadyEven" : "evenedOut";
}

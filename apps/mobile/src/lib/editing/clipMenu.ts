// The clip menu (phase 9n, decision record 0153): a long press on a clip of
// the touch timeline, released without moving, opens it (a long press that
// then drags moves the clip, phase 9k). Duplicate, freeze frame and mirror are
// edit requests; *Replace* goes through `replace_clip_video`.

import type { ClipView, EditRequest } from "$desktop/api/types";
import { TICKS_PER_SECOND, snapToFrame, ticksPerFrame, type FrameRate } from "$desktop/time/ticks";

/** How long a finger stays still for a long press. */
export const LONG_PRESS_MILLISECONDS = 500;

/** How long a freeze frame made from the menu lasts (trimmed afterwards like any clip). */
export const FREEZE_FRAME_SECONDS = 3;

/** Whether a finger pressed at `pressedAt` and lifted at `liftedAt` (milliseconds) made a long press. */
export function isLongPress(pressedAt: number, liftedAt: number): boolean {
  return liftedAt - pressedAt >= LONG_PRESS_MILLISECONDS;
}

/** Whether the menu's picture items apply to `clip`: a video or a picture. */
export function showsPicture(clip: ClipView): boolean {
  return clip.hasPicture && clip.kind !== "text" && clip.kind !== "subtitle";
}

/** Whether `clip` can be frozen: a video (a picture is still already). */
export function canFreeze(clip: ClipView): boolean {
  return clip.kind === "video" && clip.hasPicture;
}

/** One copy of `clip`, placed just after it. */
export function duplicateRequestOf(clip: ClipView): EditRequest {
  return { type: "duplicateClips", clipIds: [clip.id] };
}

/** `clip` mirrored left to right, or back. */
export function mirrorRequestOf(clip: ClipView): EditRequest {
  return { type: "setClipFlip", clipId: clip.id, horizontally: !clip.isFlippedHorizontally };
}

/**
 * The picture `clip` shows at the playhead held for three seconds; at its
 * first frame when the playhead is elsewhere, its last when the playhead is
 * at its end.
 */
export function freezeFrameRequestAt(clip: ClipView, playheadTicks: number, frameRate: FrameRate): EditRequest {
  const end = clip.startTicks + clip.durationTicks;
  const lastFrame = Math.max(clip.startTicks, end - ticksPerFrame(frameRate));
  const inside = playheadTicks >= clip.startTicks && playheadTicks < end;
  // The back end holds the clip's last picture at its end.
  const timeTicks = inside ? Math.min(snapToFrame(playheadTicks, frameRate), lastFrame) : playheadTicks === end ? end : clip.startTicks;
  return {
    type: "freezeFrame",
    clipId: clip.id,
    timeTicks,
    durationTicks: FREEZE_FRAME_SECONDS * TICKS_PER_SECOND,
  };
}

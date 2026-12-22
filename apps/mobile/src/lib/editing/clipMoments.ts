// Where the playhead goes for a clip's tools: its settings show on the preview,
// and its animated values change, only while the playhead is on it.

import type { ClipView } from "$desktop/api/types";
import { snapToFrame, ticksPerFrame, type FrameRate } from "$desktop/time/ticks";

/**
 * Where the playhead goes to be on `clip`: its first frame, or `null` when the
 * playhead is on it already. A clip can start between two frames (after the
 * speed of the one before changed): the first frame on it is then the next one.
 */
export function momentComingOnto(clip: ClipView, playheadTicks: number, frameRate: FrameRate): number | null {
  if (playheadTicks >= clip.startTicks && playheadTicks < clip.startTicks + clip.durationTicks) {
    return null;
  }
  const frame = snapToFrame(clip.startTicks, frameRate);
  // `seek` goes down to the frame a time falls in: half a frame further names the next one safely.
  return frame < clip.startTicks ? frame + Math.ceil(1.5 * ticksPerFrame(frameRate)) : frame;
}

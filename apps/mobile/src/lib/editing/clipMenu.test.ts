// The clip menu's requests (phase 9n): what a long press is, and what each
// item sends.

import { describe, expect, it } from "vitest";

import type { ClipView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import {
  FREEZE_FRAME_SECONDS,
  LONG_PRESS_MILLISECONDS,
  canFreeze,
  duplicateRequestOf,
  freezeFrameRequestAt,
  isLongPress,
  mirrorRequestOf,
  showsPicture,
} from "./clipMenu";

const SECOND = TICKS_PER_SECOND;
const THIRTY = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY);

function clip(changes: Partial<ClipView> = {}): ClipView {
  return {
    id: 3,
    kind: "video",
    hasPicture: true,
    startTicks: 2 * SECOND,
    durationTicks: 4 * SECOND,
    isFlippedHorizontally: false,
    ...changes,
  } as unknown as ClipView;
}

describe("a long press", () => {
  it("lasts half a second", () => {
    expect(isLongPress(1000, 1000 + LONG_PRESS_MILLISECONDS)).toBe(true);
    expect(isLongPress(1000, 1000 + LONG_PRESS_MILLISECONDS - 1)).toBe(false);
  });
});

describe("the menu's items", () => {
  it("duplicate and mirror the clip", () => {
    expect(duplicateRequestOf(clip())).toEqual({ type: "duplicateClips", clipIds: [3] });
    expect(mirrorRequestOf(clip())).toEqual({ type: "setClipFlip", clipId: 3, horizontally: true });
    expect(mirrorRequestOf(clip({ isFlippedHorizontally: true }))).toEqual({ type: "setClipFlip", clipId: 3, horizontally: false });
  });

  it("freeze the frame at the playhead for three seconds", () => {
    const request = freezeFrameRequestAt(clip(), 3 * SECOND + FRAME / 2, THIRTY);
    expect(request).toEqual({ type: "freezeFrame", clipId: 3, timeTicks: 3 * SECOND, durationTicks: FREEZE_FRAME_SECONDS * SECOND });
  });

  it("freeze the first frame when the playhead is elsewhere, the last at the clip's end", () => {
    expect(freezeFrameRequestAt(clip(), 9 * SECOND, THIRTY)).toMatchObject({ timeTicks: 2 * SECOND });
    expect(freezeFrameRequestAt(clip(), 6 * SECOND, THIRTY)).toMatchObject({ timeTicks: 6 * SECOND });
  });

  it("freeze only videos, and mirror only pictures", () => {
    expect(canFreeze(clip())).toBe(true);
    expect(canFreeze(clip({ kind: "image" }))).toBe(false);
    expect(showsPicture(clip({ kind: "image" }))).toBe(true);
    expect(showsPicture(clip({ kind: "audio", hasPicture: false }))).toBe(false);
  });
});

import { describe, expect, it } from "vitest";

import { ENGINE_TIMINGS_LENGTH, decodeTimedPreviewFrame } from "./timedPreviewFrame";

/** The bytes `timed_frame.rs` writes for a 4 × 2 frame (see its test). */
function timedFrameBytes(): ArrayBuffer {
  const bytes = new Uint8Array(ENGINE_TIMINGS_LENGTH + 8 + 8 + 2 + 2);
  const view = new DataView(bytes.buffer);
  view.setUint32(0, 250, true);
  view.setUint32(4, 12_000, true);
  view.setUint32(8, 1_500, true);
  view.setFloat64(12, 1_796_390_322_081.5, true);
  view.setUint32(20, 4, true);
  view.setUint32(24, 2, true);
  bytes.fill(1, 28, 36);
  bytes.fill(2, 36, 38);
  bytes.fill(3, 38, 40);
  return bytes.buffer;
}

describe("decodeTimedPreviewFrame", () => {
  it("reads the engine's timings in milliseconds, then the frame", () => {
    const decoded = decodeTimedPreviewFrame(timedFrameBytes());

    expect(decoded.timings).toEqual({
      waitingMilliseconds: 0.25,
      renderingMilliseconds: 12,
      encodingMilliseconds: 1.5,
      receivedAtEpochMilliseconds: 1_796_390_322_081.5,
    });
    expect([decoded.frame.width, decoded.frame.height]).toEqual([4, 2]);
    expect(Array.from(decoded.frame.yPlane)).toEqual([1, 1, 1, 1, 1, 1, 1, 1]);
    expect(Array.from(decoded.frame.uPlane)).toEqual([2, 2]);
    expect(Array.from(decoded.frame.vPlane)).toEqual([3, 3]);
    expect(decoded.byteLength).toBe(40);
  });

  it("refuses an answer too short to hold the timings", () => {
    expect(() => decodeTimedPreviewFrame(new ArrayBuffer(4))).toThrow(/timings/);
  });
});

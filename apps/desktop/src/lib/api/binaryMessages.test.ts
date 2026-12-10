import { describe, expect, it } from "vitest";

import { decodeYuvFrame } from "./binaryMessages";

/** A 4 × 2 frame as `binary_messages.rs` writes it, after `prefixLength` other bytes. */
function frameBytes(prefixLength: number): ArrayBuffer {
  const bytes = new Uint8Array(prefixLength + 8 + 8 + 2 + 2);
  const view = new DataView(bytes.buffer);
  view.setUint32(prefixLength, 4, true);
  view.setUint32(prefixLength + 4, 2, true);
  bytes.fill(1, prefixLength + 8, prefixLength + 16);
  bytes.fill(2, prefixLength + 16, prefixLength + 18);
  bytes.fill(3, prefixLength + 18, prefixLength + 20);
  return bytes.buffer;
}

describe("decodeYuvFrame", () => {
  it("reads the size, then the three planes", () => {
    const frame = decodeYuvFrame(frameBytes(0));
    expect([frame.width, frame.height]).toEqual([4, 2]);
    expect(Array.from(frame.yPlane)).toEqual([1, 1, 1, 1, 1, 1, 1, 1]);
    expect(Array.from(frame.uPlane)).toEqual([2, 2]);
    expect(Array.from(frame.vPlane)).toEqual([3, 3]);
  });

  it("reads a frame that starts further into the buffer", () => {
    const frame = decodeYuvFrame(frameBytes(12), 12);
    expect([frame.width, frame.height]).toEqual([4, 2]);
    expect(Array.from(frame.vPlane)).toEqual([3, 3]);
  });

  it("refuses a frame of the wrong length", () => {
    expect(() => decodeYuvFrame(frameBytes(12))).toThrow(/needs/);
  });
});

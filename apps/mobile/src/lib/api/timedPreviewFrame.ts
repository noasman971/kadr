// The answer to a preview frame request: the engine's timings, then the frame
// in the desktop app's layout. Written by `src-tauri/src/timed_frame.rs`; every
// number is little-endian.

import { decodeYuvFrame, type YuvFrame } from "$desktop/api/binaryMessages";

/** Bytes of the timings before the frame. */
export const ENGINE_TIMINGS_LENGTH = 20;
/** Where the time the back end received the request is written. */
const RECEIVED_AT_OFFSET = 12;

/** How long the engine's side of a frame took, in milliseconds. */
export interface EngineTimings {
  /** The request waiting for the preview thread (a frame asked ahead waits for the previous one). */
  waitingMilliseconds: number;
  /** The engine making the frame: decoding, composing, converting, shrinking. */
  renderingMilliseconds: number;
  /** Writing the frame into the answer's bytes. */
  encodingMilliseconds: number;
  /**
   * When the back end received the request, in milliseconds since the Unix
   * epoch on the device's clock (the clock `performance.timeOrigin` counts from).
   */
  receivedAtEpochMilliseconds: number;
}

/** A decoded answer. */
export interface TimedPreviewFrame {
  timings: EngineTimings;
  frame: YuvFrame;
  /** Size of the whole answer, as it crossed from Rust to the web view. */
  byteLength: number;
}

const MICROSECONDS_PER_MILLISECOND = 1_000;

export function decodeTimedPreviewFrame(buffer: ArrayBuffer): TimedPreviewFrame {
  if (buffer.byteLength < ENGINE_TIMINGS_LENGTH) {
    throw new Error(`a timed frame starts with ${ENGINE_TIMINGS_LENGTH} bytes of timings, got ${buffer.byteLength} bytes`);
  }
  const header = new DataView(buffer, 0, ENGINE_TIMINGS_LENGTH);
  const milliseconds = (offset: number) => header.getUint32(offset, true) / MICROSECONDS_PER_MILLISECOND;
  return {
    timings: {
      waitingMilliseconds: milliseconds(0),
      renderingMilliseconds: milliseconds(4),
      encodingMilliseconds: milliseconds(8),
      receivedAtEpochMilliseconds: header.getFloat64(RECEIVED_AT_OFFSET, true),
    },
    frame: decodeYuvFrame(buffer, ENGINE_TIMINGS_LENGTH),
    byteLength: buffer.byteLength,
  };
}

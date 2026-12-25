// The preview while the playhead stands or is moved by hand.
//
// One frame is asked for at a time. While it is being made, newer playhead
// positions replace each other, and the newest is asked for next: the preview
// never falls behind, it skips frames instead.
//
// Far from the last frame, in a video without a proxy, the exact picture takes a
// while to decode: the keyframe a little before it is shown first, then the exact
// frame as soon as the playhead rests (decision records 0074 and 0077). It is the
// phone's rule (`editorSession.showFrame`).

import { TICKS_PER_SECOND } from "../time/ticks";

/**
 * How far the playhead moves between two frames, in ticks, for a picture from a
 * little before to do for a moment. Closer, the decoder goes on from the last frame,
 * and the picture from before could be that frame again.
 */
export const DISTANCE_FOR_A_QUICK_FRAME = TICKS_PER_SECOND;

/** What the preview needs from the app (tests give their own). */
export interface StillFrameDependencies<Wanted extends { timeTicks: number }, Frame> {
  /** What the preview must show now. */
  wantedFrame(): Wanted;
  /** Whether the video shown at `timeTicks` has no proxy, which gives any frame quickly. */
  isSlowToReach(timeTicks: number): boolean;
  /** Whether playback draws the frames meanwhile. */
  isPlaybackRunning(): boolean;
  /** Asks the back end for `wanted`, or with `isQuick` for the quickest picture near it. */
  requestFrame(wanted: Wanted, isQuick: boolean): Promise<Frame>;
  /** Draws a frame on the preview. */
  draw(frame: Frame): void;
  /** A frame could not be made (never called for a superseded one). */
  onFailure(error: unknown): void;
  /** Whether `error` only says that a newer frame replaced the one asked. */
  isSuperseded(error: unknown): boolean;
}

export class StillFrames<Wanted extends { timeTicks: number }, Frame> {
  private isAsking = false;
  private isNewerFrameWanted = false;
  /** Where the last frame asked is; `null` before the first one and after a playback. */
  private lastTimeTicks: number | null = null;

  constructor(private readonly app: StillFrameDependencies<Wanted, Frame>) {}

  /** Shows the frame wanted now, once the one being made is there. */
  async showWantedFrame(): Promise<void> {
    if (this.isAsking) {
      this.isNewerFrameWanted = true;
      return;
    }
    this.isAsking = true;
    do {
      this.isNewerFrameWanted = false;
      await this.showOneFrame(this.app.wantedFrame());
      // A still frame asked once the edit plays would replace playback's.
    } while (this.isNewerFrameWanted && !this.app.isPlaybackRunning());
    this.isAsking = false;
  }

  /**
   * Playback draws the frames from now on. Where it stops, the picture shown is the
   * exact one already: a picture from before must not take its place, however far
   * the playhead went.
   */
  leaveToPlayback(): void {
    this.lastTimeTicks = null;
  }

  private async showOneFrame(wanted: Wanted): Promise<void> {
    const isQuick = this.isFarFromLastFrame(wanted.timeTicks) && this.app.isSlowToReach(wanted.timeTicks);
    this.lastTimeTicks = wanted.timeTicks;
    try {
      const frame = await this.app.requestFrame(wanted, isQuick);
      if (isQuick) {
        // The exact frame follows, unless the playhead is elsewhere already.
        this.isNewerFrameWanted = true;
        if (this.app.isPlaybackRunning()) {
          return;
        }
      }
      this.app.draw(frame);
    } catch (error) {
      if (this.app.isSuperseded(error)) {
        return;
      }
      if (isQuick) {
        // The exact frame may still come: it is the one that says what is wrong.
        this.isNewerFrameWanted = true;
      } else {
        this.app.onFailure(error);
      }
    }
  }

  private isFarFromLastFrame(timeTicks: number): boolean {
    return this.lastTimeTicks !== null && Math.abs(timeTicks - this.lastTimeTicks) >= DISTANCE_FOR_A_QUICK_FRAME;
  }
}

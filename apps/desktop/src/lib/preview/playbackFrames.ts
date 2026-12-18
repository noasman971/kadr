// Playback frames asked ahead (decision record 0131).
//
// While the edit plays, the preview asks the back end for the next frames
// before their time comes (`framesAheadFor`: about 200 ms of the edit) and
// draws each one when the playhead reaches it. The back end renders playback
// frames in the order asked, so the engine works on the next frames while the
// web view receives and draws this one, and a frame that takes long to make
// (the computer busy elsewhere for a moment) is covered by the frames already
// waiting instead of showing as a jerk. A pause or a seek asks a still frame,
// which replaces the playback frames still waiting at the back end.
//
// Pictures never drift from the sound: the playhead, which follows the sound,
// decides which frame is drawn, and when several answered frames are due only
// the latest is. When answers come back slower than the edit plays, the next
// frame asked jumps ahead by the time answers take (the median of the last
// round trips), so the frames that are drawn still come on time. And when the
// back end needs more than a frame's time per frame (a slow or busy computer),
// only every second (third…) frame is asked: the frames shown are then evenly
// spaced, instead of runs of frames broken by frames made for nothing.

import { TICKS_PER_SECOND, frameIndexAt, ticksOfFrame, type FrameRate } from "../time/ticks";

/** How much of the edit is asked ahead of the playhead. */
const LEAD_IN_SECONDS = 0.2;
/** The fewest and most frames asked ahead, whatever the frame rate. */
const FEWEST_FRAMES_AHEAD = 3;
const MOST_FRAMES_AHEAD = 12;
/** How many of the last round trips predict how long the next answer takes. */
const PREDICTING_ROUND_TRIPS = 5;
/** Answers measured before the back end's pace decides how many frames to skip. */
const FEWEST_PACE_MEASUREMENTS = 3;
/**
 * How far behind the edit the back end may fall before frames are skipped, in
 * frames per frame: 0.25 asks every frame as long as the back end makes one in
 * 1.25 frames' time, and drops the few that come too late.
 */
const TOLERATED_LAG_IN_FRAMES = 0.25;

/** How many frames to keep asked and not yet drawn at `frameRate`: 6 at 30 fps, 12 at 60. */
export function framesAheadFor(frameRate: FrameRate): number {
  const framesPerSecond = frameRate.numerator / frameRate.denominator;
  const frames = Math.round(framesPerSecond * LEAD_IN_SECONDS);
  return Math.min(MOST_FRAMES_AHEAD, Math.max(FEWEST_FRAMES_AHEAD, frames));
}

/** What is played. */
export interface PlaybackFramePlan {
  frameRate: FrameRate;
  /** The playback speed: positive forwards, negative backwards, 1 for normal. */
  speed: number;
  /** The edit's length: no frame is asked at or after it. */
  durationTicks: number;
}

/** What the frames need from the app (tests give their own). */
export interface PlaybackFrameDependencies<Frame> {
  /** Asks the back end for the playback frame starting at `timeTicks`. */
  requestFrame(timeTicks: number): Promise<Frame>;
  /** Draws a frame on the preview. */
  draw(frame: Frame): void;
  /** A frame could not be made (never called for a superseded one). */
  onFailure(error: unknown): void;
  /** Whether `error` only says that a newer frame replaced the one asked. */
  isSuperseded(error: unknown): boolean;
  /** A monotonic clock in milliseconds (`performance.now`). */
  now(): number;
}

/** A frame asked and not yet drawn or dropped. */
interface AskedFrame<Frame> {
  frameIndex: number;
  /** The frame, once it has come. */
  frame?: Frame;
}

/** The median of `values` (0 for none). */
function medianOf(values: readonly number[]): number {
  if (values.length === 0) {
    return 0;
  }
  const sorted = [...values].sort((first, second) => first - second);
  return sorted[Math.floor(sorted.length / 2)] ?? 0;
}

/**
 * How many frames apart the frames asked are: the speed's own step (2 at double
 * speed), or more when the back end needs `millisecondsPerFrame` to make each
 * frame and could not keep up.
 */
export function frameStepFor(frameRate: FrameRate, speed: number, millisecondsPerFrame: number | undefined): number {
  const speedStep = Math.max(1, Math.round(Math.abs(speed)));
  if (millisecondsPerFrame === undefined) {
    return speedStep;
  }
  const editFramesPerAnswer = (millisecondsPerFrame / 1_000) * (frameRate.numerator / frameRate.denominator) * Math.abs(speed);
  return Math.max(speedStep, Math.ceil(editFramesPerAnswer - TOLERATED_LAG_IN_FRAMES));
}

/** The frames of one playback run: made for one start, one speed, one project revision and one size. */
export class PlaybackFrames<Frame> {
  /** Frames asked and not yet drawn, in the order they play. */
  private readonly asked: Array<AskedFrame<Frame>> = [];
  /** Requests the back end has not answered yet (dropped ones included). */
  private framesAtTheBackEnd = 0;
  /** The next frame to ask, once the first position is known. */
  private nextFrameIndex: number | undefined;
  /** The last round trips, from asking to the answer, in milliseconds. */
  private readonly roundTrips: number[] = [];
  /**
   * How long the back end took for each of the last frames, in milliseconds:
   * from the moment it could start on it (asked, and the frame before it
   * answered: it renders them in order) to its answer.
   */
  private readonly answerTimes: number[] = [];
  private lastAnswerAt: number | undefined;
  private playheadTicks = 0;
  private isPlayheadMoving = false;
  private isStopped = false;
  private readonly direction: 1 | -1;
  private readonly framesAhead: number;
  private readonly lastFrameIndex: number;

  constructor(
    private readonly plan: PlaybackFramePlan,
    private readonly dependencies: PlaybackFrameDependencies<Frame>,
  ) {
    this.direction = plan.speed < 0 ? -1 : 1;
    this.framesAhead = framesAheadFor(plan.frameRate);
    this.lastFrameIndex = frameIndexAt(Math.max(0, plan.durationTicks - 1), plan.frameRate);
  }

  /**
   * The playhead is at `playheadTicks`, moving with the sound's clock or not
   * yet (`isPlayheadMoving`: the sound is still being fetched): draws the
   * latest frame that is due and has come, and asks the next ones.
   */
  showAt(playheadTicks: number, isPlayheadMoving: boolean): void {
    if (this.isStopped) {
      return;
    }
    this.playheadTicks = playheadTicks;
    this.isPlayheadMoving = isPlayheadMoving;
    this.drawLatestDueFrame();
    this.askAhead();
  }

  /** Playback stopped or changed: nothing more is drawn or asked. */
  stop(): void {
    this.isStopped = true;
    this.asked.length = 0;
  }

  /** Whether frame `frameIndex` is due: the playhead has reached it. */
  private isDue(frameIndex: number): boolean {
    const frameUnderPlayhead = frameIndexAt(this.playheadTicks, this.plan.frameRate);
    return this.direction > 0 ? frameIndex <= frameUnderPlayhead : frameIndex >= frameUnderPlayhead;
  }

  private drawLatestDueFrame(): void {
    let latestReady = -1;
    for (const [position, asked] of this.asked.entries()) {
      if (!this.isDue(asked.frameIndex)) {
        break;
      }
      if (asked.frame !== undefined) {
        latestReady = position;
      }
    }
    const drawn = this.asked[latestReady];
    if (drawn?.frame === undefined) {
      return;
    }
    // Earlier frames, come or not, are dropped: their time has passed.
    this.asked.splice(0, latestReady + 1);
    this.dependencies.draw(drawn.frame);
  }

  private askAhead(): void {
    this.nextFrameIndex ??= frameIndexAt(this.playheadTicks, this.plan.frameRate);
    while (this.asked.length < this.framesAhead && this.framesAtTheBackEnd < this.framesAhead) {
      const frameIndex = this.firstFrameStillOnTime(this.nextFrameIndex);
      if (frameIndex < 0 || frameIndex > this.lastFrameIndex) {
        return;
      }
      this.ask(frameIndex);
      this.nextFrameIndex = frameIndex + this.direction * this.frameStep();
    }
  }

  /** Frames between two frames asked: 2 at double speed, more when the back end cannot keep up. */
  private frameStep(): number {
    const millisecondsPerFrame =
      this.answerTimes.length >= FEWEST_PACE_MEASUREMENTS ? medianOf(this.answerTimes) : undefined;
    return frameStepFor(this.plan.frameRate, this.plan.speed, millisecondsPerFrame);
  }

  /**
   * `plannedFrameIndex`, or a later frame when the planned one would come after
   * its time: the frame after the one expected under the playhead when an
   * answer asked now comes back.
   */
  private firstFrameStillOnTime(plannedFrameIndex: number): number {
    if (!this.isPlayheadMoving || this.roundTrips.length === 0) {
      return plannedFrameIndex;
    }
    const expectedWaitInSeconds = medianOf(this.roundTrips) / 1_000;
    const expectedPlayheadTicks = this.playheadTicks + expectedWaitInSeconds * this.plan.speed * TICKS_PER_SECOND;
    const expectedFrameIndex = frameIndexAt(expectedPlayheadTicks, this.plan.frameRate);
    const isOnTime =
      this.direction > 0 ? plannedFrameIndex > expectedFrameIndex : plannedFrameIndex < expectedFrameIndex;
    return isOnTime ? plannedFrameIndex : expectedFrameIndex + this.direction;
  }

  private ask(frameIndex: number): void {
    const asked: AskedFrame<Frame> = { frameIndex };
    const askedAt = this.dependencies.now();
    this.asked.push(asked);
    this.framesAtTheBackEnd += 1;
    this.dependencies.requestFrame(ticksOfFrame(frameIndex, this.plan.frameRate)).then(
      (frame) => {
        this.framesAtTheBackEnd -= 1;
        this.noteAnswer(askedAt);
        asked.frame = frame;
        this.showAt(this.playheadTicks, this.isPlayheadMoving);
      },
      (error: unknown) => {
        this.framesAtTheBackEnd -= 1;
        this.lastAnswerAt = this.dependencies.now();
        const position = this.asked.indexOf(asked);
        if (position >= 0) {
          this.asked.splice(position, 1);
        }
        if (!this.isStopped && !this.dependencies.isSuperseded(error)) {
          this.dependencies.onFailure(error);
        }
        this.showAt(this.playheadTicks, this.isPlayheadMoving);
      },
    );
  }

  /** Notes how long the answer to a frame asked at `askedAt` took, and the back end's time for it. */
  private noteAnswer(askedAt: number): void {
    const answeredAt = this.dependencies.now();
    keepLast(this.roundTrips, answeredAt - askedAt);
    keepLast(this.answerTimes, answeredAt - Math.max(askedAt, this.lastAnswerAt ?? askedAt));
    this.lastAnswerAt = answeredAt;
  }
}

/** Adds `value` to `values`, keeping the last few. */
function keepLast(values: number[], value: number): void {
  values.push(value);
  if (values.length > PREDICTING_ROUND_TRIPS) {
    values.shift();
  }
}

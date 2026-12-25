// Playing the edit's sound while the preview plays (decision record 0049).
//
// As on the desktop (decision 0022), the sound is the clock. The engine mixes
// the timeline's sound a second at a time (`get_timeline_sound`, the export's
// own mix); Web Audio plays each piece at an exact moment, a late piece
// starting part-way so it stays in sync; and the frame player shows each frame
// when its sound is heard (`heardAt`), skipping frames that come too late. The
// moment a sound is heard comes from Web Audio's output timestamp, which counts
// the output's latency (a Bluetooth headset's included): the pictures wait for
// the sound, never the other way round.
//
// A resting output takes a while to run again (0.06 to 0.24 s on the emulator):
// it stays awake for a moment after a pause, and Play then only waits for the
// sound itself (decision record 0127). It rests at once when the page is hidden,
// or when its clock has stopped: resting is what opens it again.
//
// When the web view has no audio output, or its clock stops, playback goes on
// without sound on the frame player's own clock.

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

/** Sound is fetched this many seconds at a time. */
export const SOUND_CHUNK_IN_SECONDS = 1;
/** Playback keeps at least this much sound scheduled ahead of the clock. */
export const SOUND_LEAD_IN_SECONDS = 2;
/**
 * Time given to the output to start the first piece on time, at least: twice
 * its base latency when that is longer (an output that renders in large blocks
 * would otherwise start it late, out of sync).
 */
export const START_DELAY_IN_SECONDS = 0.1;
/** How often the player looks whether the output's clock has started moving. */
export const CLOCK_START_POLL_MILLISECONDS = 20;
/** How often the player checks that enough sound is scheduled ahead. */
export const FEED_INTERVAL_MILLISECONDS = 200;
/** How long the output may take to start before playback goes on without sound. */
export const OUTPUT_START_TIMEOUT_MILLISECONDS = 1_500;
/**
 * How long the output stays awake after a pause, playing nothing: long enough to
 * look at a picture, change something and play again, short enough for the battery.
 */
export const OUTPUT_AWAKE_MILLISECONDS = 15_000;
/** An output clock that has not moved for this long has stopped. */
export const FROZEN_CLOCK_MILLISECONDS = 1_000;
/**
 * The output's timestamps jitter by a few milliseconds: a change of the clock's
 * offset smaller than this is smoothed, a larger one (a glitch, another output)
 * taken at once.
 */
export const CLOCK_JUMP_MILLISECONDS = 30;
/** The share of a small change of the clock's offset taken at each reading. */
export const CLOCK_SMOOTHING = 0.05;

/** What the player uses of Web Audio's `AudioContext` (tests give a fake). */
export type SoundOutput = Pick<
  AudioContext,
  "sampleRate" | "currentTime" | "state" | "destination" | "resume" | "suspend" | "createBuffer" | "createBufferSource"
> &
  Partial<Pick<AudioContext, "getOutputTimestamp" | "outputLatency" | "baseLatency">>;

/** What the player needs from the page (tests give fakes). */
export interface SoundDependencies {
  /** Creates the audio output at `sampleRate`; throws when the web view has none. */
  createOutput(sampleRate: number): SoundOutput;
  /** The timeline's sound from `firstSample`: interleaved stereo samples. */
  fetchSound(firstSample: number, sampleCount: number): Promise<Float32Array>;
  /** The page's clock in milliseconds (`performance.now`). */
  now(): number;
  /** Calls `callback` every `milliseconds` until the returned function is called. */
  repeat(callback: () => void, milliseconds: number): () => void;
  /** Resolves after `milliseconds`. */
  wait(milliseconds: number): Promise<void>;
  /** Hears a failure to fetch the sound while playing (playback goes on). */
  reportFailure(error: unknown): void;
}

/** The clock of an output kept awake after a pause. */
interface AwakeClock {
  /** The output's time last seen moving. */
  contextTime: number;
  /** When it was (`now()`). */
  movedAt: number;
}

/** The sound being played. */
interface PlayingSound {
  run: number;
  sampleRate: number;
  /** The timeline sample the sound started at. */
  startSample: number;
  /** The first sample past the end of the timeline. */
  endSample: number;
  /** The output's time at which `startSample` plays (`NaN` until scheduled). */
  contextStart: number;
  /** The first sample not fetched yet. */
  nextSample: number;
  isFetching: boolean;
  sources: Set<AudioBufferSourceNode>;
  stopFeeding: () => void;
  /** The output's time last seen moving, and when (`now()`). */
  lastContextTime: number;
  lastMovedAt: number;
  /** The clock stopped: the sound no longer says when frames are heard. */
  hasClockStopped: boolean;
}

/**
 * The offset between the output's clock (seconds) and the page's (milliseconds)
 * to use after a new reading `fresh`: `held` follows small changes slowly
 * (the readings jitter) and jumps to large ones.
 */
export function nextClockOffset(held: number | null, fresh: number): number {
  if (held === null || !Number.isFinite(held) || Math.abs(fresh - held) > CLOCK_JUMP_MILLISECONDS) {
    return fresh;
  }
  return held + (fresh - held) * CLOCK_SMOOTHING;
}

/**
 * The page's time (ms) minus the output's time (s × 1000) at which a sound
 * scheduled at an output time is heard: from the output timestamp when the
 * output gives one, from its latency otherwise.
 */
export function clockOffsetOf(output: SoundOutput, now: number): number {
  const stamp = output.getOutputTimestamp?.();
  const contextTime = stamp?.contextTime ?? 0;
  const performanceTime = stamp?.performanceTime ?? 0;
  if (contextTime > 0 && performanceTime > 0) {
    return performanceTime - contextTime * 1_000;
  }
  const latency = output.outputLatency || output.baseLatency || 0;
  return now - (output.currentTime - latency) * 1_000;
}

/** The timeline sample at `ticks` (fractional) at `sampleRate`. */
export function sampleAtTicks(ticks: number, sampleRate: number): number {
  return (ticks * sampleRate) / TICKS_PER_SECOND;
}

export class SoundPlayer {
  private output: SoundOutput | null = null;
  private playing: PlayingSound | null = null;
  private clockOffset: number | null = null;
  /** Bumped on every start and stop: answers for an older run are dropped. */
  private run = 0;
  /** The output's clock at the last pause, while the output is kept awake (`null`: it rests, or was never opened). */
  private awakeClock: AwakeClock | null = null;
  /**
   * Bumped by every pause of something that played, every start and every rest: only
   * the last pause lets the output rest. Not `run`, which every touch of the timeline
   * bumps too: looking around after a pause would keep the output awake for good.
   */
  private restNumber = 0;

  constructor(private readonly dependencies: SoundDependencies) {}

  /**
   * Plays the timeline's sound from `startTicks` to `endTicks`. Call it in the
   * task of the tap that starts playback: the output is created or resumed
   * before the first `await`, as web views ask. Resolves `true` once the first
   * second is scheduled, `false` when there is no sound output (playback then
   * goes on without sound), when the sound could not be mixed, or when stopped
   * meanwhile.
   */
  async start(startTicks: number, endTicks: number, sampleRate: number): Promise<boolean> {
    this.stop();
    // The rest an earlier pause planned is not for what plays now.
    this.restNumber += 1;
    const output = this.outputAt(sampleRate);
    if (!output) {
      return false;
    }
    if (this.needsRestFirst(output)) {
      this.rest();
    }
    const run = this.run;
    // An output kept awake has shown that its clock moves: nothing to wait for.
    const timeAtResume = this.awakeClock?.contextTime ?? output.currentTime;
    const resumed = output.resume().then(
      () => true,
      () => false,
    );
    const rate = output.sampleRate;
    const startSample = Math.floor(sampleAtTicks(startTicks, rate));
    const playing: PlayingSound = {
      run,
      sampleRate: rate,
      startSample,
      endSample: Math.ceil(sampleAtTicks(endTicks, rate)),
      contextStart: Number.NaN,
      nextSample: startSample,
      isFetching: false,
      sources: new Set(),
      stopFeeding: () => undefined,
      lastContextTime: output.currentTime,
      lastMovedAt: this.dependencies.now(),
      hasClockStopped: false,
    };
    this.playing = playing;
    const [isRunning, firstPiece] = await Promise.all([
      this.whenRunning(output, resumed, timeAtResume),
      this.fetchNextPiece(playing),
    ]);
    if (run !== this.run) {
      return false;
    }
    if (!isRunning) {
      // Kept awake as it is, it would fail again: the next start opens it anew.
      this.rest();
      return false;
    }
    if (!firstPiece) {
      this.stop();
      return false;
    }
    playing.contextStart = output.currentTime + Math.max(START_DELAY_IN_SECONDS, 2 * (output.baseLatency ?? 0));
    playing.lastContextTime = output.currentTime;
    playing.lastMovedAt = this.dependencies.now();
    this.clockOffset = null;
    this.schedule(playing, firstPiece.samples, firstPiece.firstSample);
    playing.stopFeeding = this.dependencies.repeat(() => void this.keepAhead(playing), FEED_INTERVAL_MILLISECONDS);
    return true;
  }

  /**
   * When the sound of timeline time `ticks` is heard, on the page's clock
   * (`now()`, milliseconds); `undefined` before the sound starts, after it
   * stops, or once the output's clock has stopped moving.
   */
  heardAt(ticks: number): number | undefined {
    const playing = this.playing;
    const output = this.output;
    if (!playing || !output || playing.run !== this.run || Number.isNaN(playing.contextStart)) {
      return undefined;
    }
    const now = this.dependencies.now();
    if (!this.isClockMoving(playing, output, now)) {
      return undefined;
    }
    this.clockOffset = nextClockOffset(this.clockOffset, clockOffsetOf(output, now));
    const contextTime = playing.contextStart + (sampleAtTicks(ticks, playing.sampleRate) - playing.startSample) / playing.sampleRate;
    return contextTime * 1_000 + this.clockOffset;
  }

  /**
   * Stops the sound at once (pause, seek, another project). The output stays awake
   * for a moment, in case Play comes next, unless its clock has stopped.
   */
  stop(): void {
    const playing = this.silence();
    const output = this.output;
    if (!playing || !output) {
      return;
    }
    if (!this.isClockMoving(playing, output, this.dependencies.now())) {
      this.rest();
      return;
    }
    this.awakeClock = { contextTime: playing.lastContextTime, movedAt: playing.lastMovedAt };
    void this.restLater();
  }

  /** Stops the sound and lets the output rest now, whatever comes next (the page is hidden). */
  rest(): void {
    this.silence();
    this.restNumber += 1;
    this.awakeClock = null;
    // An output awake keeps the phone's audio awake.
    void this.output?.suspend().catch(() => undefined);
  }

  /** Stops what plays, and gives it (`null`: nothing did). Answers still to come are dropped. */
  private silence(): PlayingSound | null {
    this.run += 1;
    const playing = this.playing;
    this.playing = null;
    playing?.stopFeeding();
    for (const source of playing?.sources ?? []) {
      try {
        source.stop();
      } catch {
        // Already ended.
      }
    }
    playing?.sources.clear();
    return playing;
  }

  /** Lets the output rest after a moment, unless something played since, or it already rests. */
  private async restLater(): Promise<void> {
    this.restNumber += 1;
    const restNumber = this.restNumber;
    await this.dependencies.wait(OUTPUT_AWAKE_MILLISECONDS);
    if (restNumber === this.restNumber) {
      this.rest();
    }
  }

  /**
   * Whether an output meant to be awake is not: the phone put it to rest itself (a
   * call), or its clock stopped while it still says that it runs (a headset gone).
   * Resting, then starting like any resting output, is what brings its sound back.
   */
  private needsRestFirst(output: SoundOutput): boolean {
    const clock = this.awakeClock;
    if (!clock) {
      return false;
    }
    const hasStopped =
      output.currentTime <= clock.contextTime && this.dependencies.now() - clock.movedAt > FROZEN_CLOCK_MILLISECONDS;
    return output.state !== "running" || hasStopped;
  }

  /** The output at `sampleRate`, created at the first start; `null` when the web view has none. */
  private outputAt(sampleRate: number): SoundOutput | null {
    if (this.output && this.output.sampleRate !== sampleRate) {
      const old = this.output;
      this.output = null;
      this.awakeClock = null;
      void (old as Partial<Pick<AudioContext, "close">>).close?.().catch(() => undefined);
    }
    if (!this.output) {
      try {
        this.output = this.dependencies.createOutput(sampleRate);
      } catch {
        return null;
      }
    }
    return this.output;
  }

  /**
   * Whether the output runs, waiting a moment for it to start. Its clock only
   * moves past `timeAtResume` once it renders, a while after it says it runs
   * (half a second on the emulator): a piece scheduled before that would start
   * late.
   */
  private async whenRunning(output: SoundOutput, resumed: Promise<boolean>, timeAtResume: number): Promise<boolean> {
    const deadline = this.dependencies.now() + OUTPUT_START_TIMEOUT_MILLISECONDS;
    const hasResumed = await Promise.race([
      resumed,
      this.dependencies.wait(OUTPUT_START_TIMEOUT_MILLISECONDS).then(() => false),
    ]);
    if (!hasResumed) {
      return false;
    }
    while (output.state === "running" && output.currentTime <= timeAtResume) {
      if (this.dependencies.now() > deadline) {
        return false;
      }
      await this.dependencies.wait(CLOCK_START_POLL_MILLISECONDS);
    }
    return output.state === "running";
  }

  /** Whether the output's clock still moves; once stopped, for good in this run. */
  private isClockMoving(playing: PlayingSound, output: SoundOutput, now: number): boolean {
    if (playing.hasClockStopped) {
      return false;
    }
    if (output.currentTime > playing.lastContextTime) {
      playing.lastContextTime = output.currentTime;
      playing.lastMovedAt = now;
    } else if (now - playing.lastMovedAt > FROZEN_CLOCK_MILLISECONDS) {
      playing.hasClockStopped = true;
      return false;
    }
    return true;
  }

  /** Fetches the next second when less than the lead is scheduled. */
  private async keepAhead(playing: PlayingSound): Promise<void> {
    const output = this.output;
    if (!output || playing.run !== this.run || playing.isFetching || playing.nextSample >= playing.endSample) {
      return;
    }
    const scheduledUntil = playing.contextStart + (playing.nextSample - playing.startSample) / playing.sampleRate;
    if (scheduledUntil - output.currentTime > SOUND_LEAD_IN_SECONDS) {
      return;
    }
    const piece = await this.fetchNextPiece(playing);
    if (piece && playing.run === this.run) {
      this.schedule(playing, piece.samples, piece.firstSample);
    }
  }

  /** The next second of sound (less at the end of the timeline); `null` on failure or when stopped. */
  private async fetchNextPiece(playing: PlayingSound): Promise<{ samples: Float32Array; firstSample: number } | null> {
    const firstSample = playing.nextSample;
    const sampleCount = Math.min(Math.round(SOUND_CHUNK_IN_SECONDS * playing.sampleRate), playing.endSample - firstSample);
    if (sampleCount <= 0) {
      return null;
    }
    playing.isFetching = true;
    try {
      const samples = await this.dependencies.fetchSound(firstSample, sampleCount);
      if (playing.run !== this.run) {
        return null;
      }
      playing.nextSample = firstSample + sampleCount;
      return { samples, firstSample };
    } catch (error) {
      if (playing.run === this.run) {
        this.dependencies.reportFailure(error);
      }
      return null;
    } finally {
      playing.isFetching = false;
    }
  }

  /** Plays `interleaved` (stereo) at the moment timeline sample `firstSample` is due. */
  private schedule(playing: PlayingSound, interleaved: Float32Array, firstSample: number): void {
    const output = this.output;
    const frameCount = Math.floor(interleaved.length / 2);
    if (!output || frameCount === 0) {
      return;
    }
    const startTime = playing.contextStart + (firstSample - playing.startSample) / playing.sampleRate;
    const lateness = Math.max(0, output.currentTime - startTime);
    if (lateness * playing.sampleRate >= frameCount) {
      // Entirely in the past: its moment is over.
      return;
    }
    const buffer = output.createBuffer(2, frameCount, playing.sampleRate);
    const left = new Float32Array(frameCount);
    const right = new Float32Array(frameCount);
    for (let frame = 0; frame < frameCount; frame += 1) {
      left[frame] = interleaved[frame * 2] ?? 0;
      right[frame] = interleaved[frame * 2 + 1] ?? 0;
    }
    buffer.copyToChannel(left, 0);
    buffer.copyToChannel(right, 1);
    const source = output.createBufferSource();
    source.buffer = buffer;
    source.connect(output.destination);
    // A piece that arrives late starts part-way through, so it stays in sync.
    source.start(Math.max(startTime, output.currentTime), lateness);
    source.addEventListener("ended", () => playing.sources.delete(source));
    playing.sources.add(source);
  }
}

import { describe, expect, it } from "vitest";

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import {
  CLOCK_JUMP_MILLISECONDS,
  FEED_INTERVAL_MILLISECONDS,
  FROZEN_CLOCK_MILLISECONDS,
  OUTPUT_AWAKE_MILLISECONDS,
  OUTPUT_START_TIMEOUT_MILLISECONDS,
  START_DELAY_IN_SECONDS,
  SoundPlayer,
  clockOffsetOf,
  nextClockOffset,
  type SoundDependencies,
  type SoundOutput,
} from "./soundPlayer";

const RATE = 48_000;

interface StartedPiece {
  when: number;
  offset: number;
  frameCount: number;
  firstValue: number;
}

/** How a fake output starts: at once, says it runs but its clock waits, refuses, or never answers. */
type OutputStart = "running" | "runningLater" | "notRunning" | "never";

/** Just enough of Web Audio's `AudioContext`, with a clock the test moves. */
class FakeOutput {
  currentTime = 5;
  state: AudioContextState = "suspended";
  readonly destination = {};
  outputLatency = 0.04;
  baseLatency = 0.01;
  /** What `getOutputTimestamp` answers; `null`: the output gives none. */
  timestamp: { contextTime: number; performanceTime: number } | null = null;
  readonly started: StartedPiece[] = [];
  stoppedCount = 0;
  /** Its clock stopped while it says it runs, until it has rested (a headset gone). */
  isStuck = false;

  constructor(
    readonly sampleRate: number,
    private readonly starts: OutputStart = "running",
  ) {}

  resume(): Promise<void> {
    if (this.starts === "never") {
      return new Promise(() => undefined);
    }
    if (this.starts !== "notRunning") {
      this.isStuck = this.isStuck && this.state === "running";
      this.state = "running";
    }
    if (this.starts === "running" && !this.isStuck) {
      // Its clock starts moving as it renders its first block.
      this.currentTime += 0.02;
    }
    return Promise.resolve();
  }

  suspend(): Promise<void> {
    this.state = "suspended";
    return Promise.resolve();
  }

  getOutputTimestamp(): AudioTimestamp {
    return this.timestamp ?? { contextTime: 0, performanceTime: 0 };
  }

  createBuffer(_channels: number, length: number) {
    const channels: Float32Array[] = [];
    return {
      length,
      channels,
      copyToChannel(data: Float32Array, channel: number) {
        channels[channel] = data;
      },
    };
  }

  createBufferSource() {
    const output = this;
    return {
      buffer: null as { length: number; channels: Float32Array[] } | null,
      connect() {},
      start(when: number, offset: number) {
        output.started.push({
          when,
          offset,
          frameCount: this.buffer?.length ?? 0,
          firstValue: this.buffer?.channels[0]?.[0] ?? Number.NaN,
        });
      },
      stop() {
        output.stoppedCount += 1;
      },
      addEventListener() {},
    };
  }
}

/** A player on a fake output, whose sound's samples say which timeline sample they are. */
function playerWith(
  options: { noOutput?: boolean; failingFetch?: boolean; outputStarts?: OutputStart; baseLatency?: number } = {},
) {
  let output: FakeOutput | null = null;
  let feed: (() => void) | null = null;
  let now = 1_000;
  const fetched: Array<[number, number]> = [];
  const failures: unknown[] = [];
  const pendingWaits: Array<() => void> = [];
  const waitsAsked: number[] = [];
  const dependencies: SoundDependencies = {
    createOutput: (sampleRate) => {
      if (options.noOutput) {
        throw new Error("no audio output");
      }
      output = new FakeOutput(sampleRate, options.outputStarts);
      output.baseLatency = options.baseLatency ?? output.baseLatency;
      return output as unknown as SoundOutput;
    },
    fetchSound: (firstSample, sampleCount) => {
      fetched.push([firstSample, sampleCount]);
      if (options.failingFetch) {
        return Promise.reject(new Error("the sound could not be decoded"));
      }
      const samples = new Float32Array(sampleCount * 2);
      for (let index = 0; index < sampleCount; index += 1) {
        samples[index * 2] = firstSample + index;
        samples[index * 2 + 1] = firstSample + index;
      }
      return Promise.resolve(samples);
    },
    now: () => now,
    repeat: (callback) => {
      feed = callback;
      return () => {
        feed = null;
      };
    },
    wait: (milliseconds) => {
      waitsAsked.push(milliseconds);
      return new Promise((resolve) => pendingWaits.push(resolve));
    },
    reportFailure: (error) => failures.push(error),
  };
  const player = new SoundPlayer(dependencies);
  return {
    player,
    output: () => output,
    fetched,
    failures,
    feed: async () => {
      feed?.();
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    },
    isFeeding: () => feed !== null,
    setNow: (milliseconds: number) => {
      now = milliseconds;
    },
    timeOut: () => pendingWaits.splice(0).forEach((resolve) => resolve()),
    waitsAsked,
  };
}

/** Starts `app`'s sound on an output whose clock waits before moving, and gives that output. */
async function startedLate(app: ReturnType<typeof playerWith>): Promise<FakeOutput> {
  const starting = app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
  await Promise.resolve();
  await Promise.resolve();
  const output = app.output();
  if (!output) {
    throw new Error("no output");
  }
  output.currentTime = 5.6;
  app.timeOut();
  expect(await starting).toBe(true);
  return output;
}

describe("nextClockOffset", () => {
  it("takes the first reading and large jumps at once, and smooths small changes", () => {
    expect(nextClockOffset(null, 120)).toBe(120);
    expect(nextClockOffset(120, 120 + CLOCK_JUMP_MILLISECONDS + 1)).toBe(120 + CLOCK_JUMP_MILLISECONDS + 1);
    const smoothed = nextClockOffset(120, 124);
    expect(smoothed).toBeGreaterThan(120);
    expect(smoothed).toBeLessThan(121);
  });
});

describe("clockOffsetOf", () => {
  it("places the sound when the output says it is heard", () => {
    const output = new FakeOutput(RATE);
    output.timestamp = { contextTime: 2, performanceTime: 7_000 };
    // Output time 2 s is heard at 7000 ms: 3 s is heard at 8000 ms.
    expect(3 * 1_000 + clockOffsetOf(output as unknown as SoundOutput, 0)).toBe(8_000);
  });

  it("counts the output's latency when it gives no timestamp", () => {
    const output = new FakeOutput(RATE);
    output.currentTime = 2;
    output.outputLatency = 0.05;
    // Scheduled now, it is heard 50 ms from now.
    expect(2 * 1_000 + clockOffsetOf(output as unknown as SoundOutput, 9_000)).toBeCloseTo(9_050);
  });
});

describe("SoundPlayer", () => {
  it("plays the first second from the playhead a moment after starting, and says when it is heard", async () => {
    const app = playerWith();
    const startTicks = 2 * TICKS_PER_SECOND;

    expect(await app.player.start(startTicks, 10 * TICKS_PER_SECOND, RATE)).toBe(true);

    const output = app.output();
    expect(app.fetched).toEqual([[2 * RATE, RATE]]);
    expect(output?.started).toEqual([{ when: 5.02 + START_DELAY_IN_SECONDS, offset: 0, frameCount: RATE, firstValue: 2 * RATE }]);
    // No timestamp: heard after the output's latency (40 ms), on the page's clock.
    const heardAt = app.player.heardAt(startTicks) ?? Number.NaN;
    expect(heardAt).toBeCloseTo(1_000 + (START_DELAY_IN_SECONDS + 0.04) * 1_000);
    expect(app.player.heardAt(startTicks + TICKS_PER_SECOND)).toBeCloseTo(heardAt + 1_000);
  });

  it("gives an output with a long latency more time to start the first piece", async () => {
    const app = playerWith({ baseLatency: 0.09 });

    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);

    expect(app.output()?.started[0]?.when).toBeCloseTo(5.02 + 0.18);
  });

  it("schedules nothing before the output's clock moves", async () => {
    const app = playerWith({ outputStarts: "runningLater" });
    const starting = app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    await Promise.resolve();
    await Promise.resolve();
    const output = app.output();
    expect(output?.started).toEqual([]);

    // A block rendered: the clock moves, the first piece follows it.
    if (output) {
      output.currentTime = 5.6;
    }
    app.timeOut();

    expect(await starting).toBe(true);
    expect(output?.started[0]?.when).toBeCloseTo(5.6 + START_DELAY_IN_SECONDS);
  });

  it("keeps two seconds ahead, each second joining the last exactly", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    const output = app.output();
    if (!output) {
      throw new Error("no output");
    }

    await app.feed();
    expect(app.fetched).toEqual([
      [0, RATE],
      [RATE, RATE],
    ]);
    // 2.1 s scheduled ahead of the clock, more than the lead: nothing more yet.
    await app.feed();
    expect(app.fetched).toHaveLength(2);
    output.currentTime += 0.5;
    await app.feed();
    expect(app.fetched).toEqual([
      [0, RATE],
      [RATE, RATE],
      [2 * RATE, RATE],
    ]);
    const whens = output.started.map((piece) => piece.when);
    expect(whens).toEqual([5.12, 6.12, 7.12].map((when) => expect.closeTo(when, 9)));
    expect(output.started.map((piece) => piece.firstValue)).toEqual([0, RATE, 2 * RATE]);
    expect(FEED_INTERVAL_MILLISECONDS).toBeLessThan(1_000);
  });

  it("starts a piece that arrives late part-way, so it stays in sync", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    const output = app.output();
    if (!output) {
      throw new Error("no output");
    }
    // The second piece's moment (6.12 s) passed 0.25 s ago when it arrives.
    output.currentTime = 6.37;
    await app.feed();

    expect(output.started[1]?.when).toBeCloseTo(6.37);
    expect(output.started[1]?.offset).toBeCloseTo(0.25);
  });

  it("fetches nothing past the end of the timeline", async () => {
    const app = playerWith();
    await app.player.start(0, Math.round(1.5 * TICKS_PER_SECOND), RATE);
    await app.feed();
    await app.feed();

    expect(app.fetched).toEqual([
      [0, RATE],
      [RATE, RATE / 2],
    ]);
  });

  it("answers false without an output, or when it does not start, and playback goes on silently", async () => {
    const withoutOutput = playerWith({ noOutput: true });
    expect(await withoutOutput.player.start(0, TICKS_PER_SECOND, RATE)).toBe(false);
    expect(withoutOutput.player.heardAt(0)).toBeUndefined();

    const notRunning = playerWith({ outputStarts: "notRunning" });
    expect(await notRunning.player.start(0, TICKS_PER_SECOND, RATE)).toBe(false);

    const neverStarting = playerWith({ outputStarts: "never" });
    const starting = neverStarting.player.start(0, TICKS_PER_SECOND, RATE);
    await Promise.resolve();
    neverStarting.timeOut();
    expect(await starting).toBe(false);
  });

  it("answers false and reports it when the sound cannot be mixed", async () => {
    const app = playerWith({ failingFetch: true });

    expect(await app.player.start(0, TICKS_PER_SECOND, RATE)).toBe(false);
    expect(app.failures).toHaveLength(1);
  });

  it("stops every piece at once, and lets the output rest after a moment", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    await app.feed();

    app.player.stop();

    expect(app.output()?.stoppedCount).toBe(2);
    expect(app.isFeeding()).toBe(false);
    expect(app.player.heardAt(0)).toBeUndefined();
    expect(app.output()?.state).toBe("running");
    expect(app.waitsAsked.at(-1)).toBe(OUTPUT_AWAKE_MILLISECONDS);

    app.timeOut();
    await Promise.resolve();
    expect(app.output()?.state).toBe("suspended");
  });

  it("plays again without waiting for an output still awake", async () => {
    const app = playerWith({ outputStarts: "runningLater" });
    const output = await startedLate(app);
    app.player.stop();
    // Two seconds of pause: the clock went on.
    output.currentTime = 7.6;

    // No wait is let go: it answers as soon as the sound is there.
    expect(await app.player.start(TICKS_PER_SECOND, 10 * TICKS_PER_SECOND, RATE)).toBe(true);

    expect(output.started[1]).toEqual({
      when: expect.closeTo(7.6 + START_DELAY_IN_SECONDS, 9),
      offset: 0,
      frameCount: RATE,
      firstValue: RATE,
    });
  });

  it("does not let the output rest while it plays again", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    app.player.stop();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);

    // The wait of the first stop ends during the second playback.
    app.timeOut();
    await Promise.resolve();

    expect(app.output()?.state).toBe("running");
    expect(app.player.heardAt(0)).toBeDefined();
  });

  it("lets the output rest after the pause, however often it is stopped again", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    app.player.stop();
    // The user looks around: every touch of the timeline pauses again.
    app.player.stop();
    app.player.stop();
    expect(app.output()?.state).toBe("running");
    expect(app.waitsAsked.filter((wait) => wait === OUTPUT_AWAKE_MILLISECONDS)).toHaveLength(1);

    app.timeOut();
    await Promise.resolve();

    expect(app.output()?.state).toBe("suspended");
  });

  it("does not let the output rest while it plays again without a stop between", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    await app.player.start(TICKS_PER_SECOND, 10 * TICKS_PER_SECOND, RATE);

    app.timeOut();
    await Promise.resolve();

    expect(app.output()?.state).toBe("running");
    expect(app.player.heardAt(TICKS_PER_SECOND)).toBeDefined();
  });

  it("does not keep awake an output whose clock has stopped: the next playback has sound again", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    const output = app.output();
    if (!output) {
      throw new Error("no output");
    }
    output.isStuck = true;
    app.setNow(1_000 + FROZEN_CLOCK_MILLISECONDS + 1);
    expect(app.player.heardAt(0)).toBeUndefined();

    app.player.stop();
    expect(output.state).toBe("suspended");

    expect(await app.player.start(0, 10 * TICKS_PER_SECOND, RATE)).toBe(true);
    expect(output.started).toHaveLength(2);
  });

  it("wakes again an output whose clock did not move during the pause", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    const output = app.output();
    if (!output) {
      throw new Error("no output");
    }
    // It stopped just before the pause: nothing could tell yet.
    output.isStuck = true;
    app.player.stop();
    expect(output.state).toBe("running");
    app.setNow(4_000);

    expect(await app.player.start(0, 10 * TICKS_PER_SECOND, RATE)).toBe(true);
    expect(output.started).toHaveLength(2);
  });

  it("lets rest at once an output that did not start, so that the next playback wakes it", async () => {
    const app = playerWith({ outputStarts: "runningLater" });
    const starting = app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    app.setNow(1_000 + OUTPUT_START_TIMEOUT_MILLISECONDS + 1);

    expect(await starting).toBe(false);

    expect(app.output()?.state).toBe("suspended");
  });

  it("waits for the clock of an output the phone put to rest during the pause", async () => {
    const app = playerWith({ outputStarts: "runningLater" });
    const output = await startedLate(app);
    app.player.stop();
    // A phone call: Android suspends the page's audio, some time after the pause.
    output.currentTime = 7.6;
    output.state = "suspended";

    const starting = app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    // Long enough for the sound to be there: only the clock is waited for.
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(output.started).toHaveLength(1);
    output.currentTime = 8;
    app.timeOut();

    expect(await starting).toBe(true);
    expect(output.started[1]?.when).toBeCloseTo(8 + START_DELAY_IN_SECONDS);
  });

  it("rests at once when asked, and then waits again for the clock to move", async () => {
    const app = playerWith({ outputStarts: "runningLater" });
    const output = await startedLate(app);
    app.player.stop();
    output.currentTime = 6;

    app.player.rest();
    expect(output.state).toBe("suspended");

    const starting = app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    await Promise.resolve();
    await Promise.resolve();
    expect(output.started).toHaveLength(1);
    output.currentTime = 6.4;
    app.timeOut();
    expect(await starting).toBe(true);
    expect(output.started[1]?.when).toBeCloseTo(6.4 + START_DELAY_IN_SECONDS);
  });

  it("stops what plays when it is asked to rest", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);

    app.player.rest();

    expect(app.output()?.stoppedCount).toBe(1);
    expect(app.output()?.state).toBe("suspended");
    expect(app.player.heardAt(0)).toBeUndefined();
  });

  it("drops a start overtaken by a stop", async () => {
    const app = playerWith();
    const starting = app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    app.player.stop();

    expect(await starting).toBe(false);
    expect(app.output()?.started).toEqual([]);
  });

  it("stops placing frames once the output's clock stops moving", async () => {
    const app = playerWith();
    await app.player.start(0, 10 * TICKS_PER_SECOND, RATE);
    expect(app.player.heardAt(0)).toBeDefined();

    app.setNow(1_000 + FROZEN_CLOCK_MILLISECONDS + 1);

    expect(app.player.heardAt(0)).toBeUndefined();
  });
});

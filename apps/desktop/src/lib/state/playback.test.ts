import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ProjectView } from "../api/types";

const backend = vi.hoisted(() => ({
  getTimelineSound: vi.fn<(firstSample: number, sampleCount: number) => Promise<Float32Array>>(),
}));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts: { show: vi.fn() } }));
vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => undefined });
vi.stubGlobal("requestAnimationFrame", () => 1);
vi.stubGlobal("cancelAnimationFrame", () => undefined);

const { editor } = await import("./editor.svelte");
const { playback } = await import("./playback.svelte");
const { toasts } = await import("./toasts.svelte");

const SECOND = 705_600_000;
const RATE = 48_000;

function project(): ProjectView {
  return {
    openingIdentity: 1,
    revision: 1,
    name: "p",
    filePath: "p.kadr",
    settings: { frameRateNumerator: 30, frameRateDenominator: 1, audioSampleRate: RATE },
    durationTicks: 10 * SECOND,
    media: [],
    tracks: [],
  } as unknown as ProjectView;
}

/** Lets every promise already settled run what waits for it. */
const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** An answer of the back end that comes when the test says so. */
function soundOnDemand(): { answer: () => Promise<void> } {
  let resolveSound: (sound: Float32Array) => void = () => undefined;
  backend.getTimelineSound.mockImplementationOnce(() => new Promise((resolve) => (resolveSound = resolve)));
  return {
    answer: () => {
      resolveSound(new Float32Array(4));
      return settle();
    },
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  backend.getTimelineSound.mockResolvedValue(new Float32Array(4));
  editor.showProject(project());
});

describe("the sound prepared while the playhead rests", () => {
  it("is the second that Play would ask first", async () => {
    editor.seek(2 * SECOND);
    await playback.prepareSoundAtPlayhead();
    expect(backend.getTimelineSound.mock.calls).toEqual([[2 * RATE, RATE]]);
    // At the end, Play starts from the beginning.
    editor.seek(10 * SECOND);
    await playback.prepareSoundAtPlayhead();
    expect(backend.getTimelineSound).toHaveBeenLastCalledWith(0, RATE);
  });

  it("is asked once at a time, then again only where the playhead rests now", async () => {
    const first = soundOnDemand();
    editor.seek(1 * SECOND);
    void playback.prepareSoundAtPlayhead();
    for (const seconds of [2, 3, 4]) {
      editor.seek(seconds * SECOND);
      void playback.prepareSoundAtPlayhead();
    }
    expect(backend.getTimelineSound).toHaveBeenCalledTimes(1);
    await first.answer();
    expect(backend.getTimelineSound.mock.calls.map(([firstSample]) => firstSample)).toEqual([RATE, 4 * RATE]);
  });

  it("says nothing when it cannot be read: Play will", async () => {
    backend.getTimelineSound.mockRejectedValueOnce(new Error("damaged file"));
    await playback.prepareSoundAtPlayhead();
    expect(toasts.show).not.toHaveBeenCalled();
    await playback.prepareSoundAtPlayhead();
    expect(backend.getTimelineSound).toHaveBeenCalledTimes(2);
  });
});

describe("starting to play", () => {
  /** An audio output that is ready when the test says so. */
  let startOutput: () => void = () => undefined;

  beforeEach(() => {
    const outputStarted = new Promise<void>((resolve) => (startOutput = resolve));
    vi.stubGlobal(
      "AudioContext",
      class {
        sampleRate = RATE;
        currentTime = 0;
        destination = {};
        createGain = () => ({ gain: { value: 1 }, connect: () => undefined });
        createBuffer = () => ({ copyToChannel: () => undefined });
        createBufferSource = () => ({
          playbackRate: { value: 1 },
          connect: () => undefined,
          start: () => undefined,
          stop: () => undefined,
          addEventListener: () => undefined,
        });
        resume = () => outputStarted;
      },
    );
  });

  afterEach(() => playback.pause());

  it("asks for the first sound while the audio output starts, and waits for both", async () => {
    const sound = soundOnDemand();
    editor.seek(1 * SECOND);
    void playback.play(1);
    expect(backend.getTimelineSound.mock.calls).toEqual([[RATE, RATE]]);
    expect(playback.isStarting).toBe(true);
    await sound.answer();
    expect(playback.isPlaying).toBe(false);
    startOutput();
    await settle();
    expect(playback.isPlaying).toBe(true);

    // Nothing is prepared at the playhead while the edit plays.
    backend.getTimelineSound.mockClear();
    await playback.prepareSoundAtPlayhead();
    expect(backend.getTimelineSound).not.toHaveBeenCalled();
  });
});

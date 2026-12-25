import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ProjectView } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";

const backend = vi.hoisted(() => ({ getTimelineSound: vi.fn(() => Promise.resolve(new Float32Array(2))) }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts: { show: vi.fn() } }));

/** The sound's clock, in seconds: the tests move it. */
let clock = 0;
let nextFrame: (() => void) | null = null;

/** Stands for whatever node of the web view's sound output playback makes. */
const soundNode = () => ({
  connect: vi.fn(),
  disconnect: vi.fn(),
  start: vi.fn(),
  stop: vi.fn(),
  addEventListener: vi.fn(),
  gain: { value: 1, setTargetAtTime: vi.fn() },
  playbackRate: { value: 1 },
});
vi.stubGlobal(
  "AudioContext",
  class {
    sampleRate = 48_000;
    destination = {};
    get currentTime(): number {
      return clock;
    }
    resume = (): Promise<void> => Promise.resolve();
    createGain = soundNode;
    createBufferSource = soundNode;
    createBuffer = () => ({ getChannelData: () => new Float32Array(2), copyToChannel: vi.fn() });
  },
);
vi.stubGlobal("requestAnimationFrame", (callback: () => void) => {
  nextFrame = callback;
  return 1;
});
vi.stubGlobal("cancelAnimationFrame", () => (nextFrame = null));

const { editor } = await import("./editor.svelte");
const { playback } = await import("./playback.svelte");

const SECOND = TICKS_PER_SECOND;
const STRETCH = { startTicks: 3 * SECOND, endTicks: 4.5 * SECOND, restTicks: 3.7 * SECOND };

/** `seconds` of sound go by, and a frame is drawn. */
function letPass(seconds: number): void {
  clock += seconds;
  nextFrame?.();
}

describe("a stretch played once", () => {
  beforeEach(() => {
    playback.pause();
    editor.showProject({
      openingIdentity: 1,
      revision: 1,
      name: "p",
      filePath: "p.kadr",
      durationTicks: 10 * SECOND,
      settings: { frameRateNumerator: 30, frameRateDenominator: 1, audioSampleRate: 48_000 },
      media: [],
      tracks: [],
    } as unknown as ProjectView);
  });

  it("plays from its start to its end, then stands where it is told", async () => {
    await playback.playStretch(STRETCH);
    expect(playback.isPlaying).toBe(true);
    letPass(1);
    expect(editor.playheadTicks).toBeGreaterThan(3.8 * SECOND);
    expect(editor.playheadTicks).toBeLessThan(4.1 * SECOND);
    letPass(1);
    expect(playback.isPlaying).toBe(false);
    expect(editor.playheadTicks / SECOND).toBeCloseTo(3.7);
  });

  it("ends when the playhead is moved, without playing on from there", async () => {
    await playback.playStretch(STRETCH);
    letPass(0.5);
    playback.seek(8 * SECOND);
    expect(playback.isPlaying).toBe(false);
    expect(editor.playheadTicks).toBe(8 * SECOND);
  });

  it("is what the playhead shows until somebody moves it", async () => {
    await playback.playStretch(STRETCH);
    expect(playback.isShowingStretch).toBe(true);
    letPass(1);
    playback.pause();
    expect(playback.isShowingStretch).toBe(true);
    await playback.playStretch(STRETCH);
    letPass(2);
    expect(playback.isPlaying).toBe(false);
    expect(playback.isShowingStretch).toBe(true);
    playback.seek(3.8 * SECOND);
    expect(playback.isShowingStretch).toBe(false);
  });

  it("leaves nothing behind: the edit then plays to its own end", async () => {
    await playback.playStretch(STRETCH);
    playback.pause();
    await playback.play(1);
    letPass(3);
    expect(playback.isPlaying).toBe(true);
    playback.seek(6 * SECOND);
    await vi.waitFor(() => expect(playback.isPlaying).toBe(true));
    letPass(9);
    expect(playback.isPlaying).toBe(false);
    expect(editor.playheadTicks).toBe(10 * SECOND);
  });
});

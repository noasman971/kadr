import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { SoundListener, type Listening } from "./soundListener";

/** Stands for the page's player: the test says when it plays and ends. */
class FakeAudio extends EventTarget {
  static made: FakeAudio[] = [];
  src = "";
  volume = 1;
  currentTime = 0;
  duration = Number.POSITIVE_INFINITY;
  error: unknown = null;
  isPaused = true;

  constructor() {
    super();
    FakeAudio.made.push(this);
  }

  play(): Promise<void> {
    this.isPaused = false;
    return Promise.resolve();
  }

  pause(): void {
    this.isPaused = true;
  }

  removeAttribute(): void {
    this.src = "";
  }
}

const revoked = vi.fn();

beforeEach(() => {
  FakeAudio.made = [];
  vi.stubGlobal("Audio", FakeAudio);
  vi.stubGlobal("URL", { createObjectURL: () => "blob:sound", revokeObjectURL: revoked });
});
afterEach(() => {
  vi.unstubAllGlobals();
  revoked.mockReset();
});

function listenerOnBench() {
  const answers = new Map<string, (bytes: ArrayBuffer) => void>();
  const failures = new Map<string, (error: unknown) => void>();
  /** The calls made, in order. */
  const asked: string[] = [];
  let hasStopped: () => void = () => undefined;
  const stopFetching = vi.fn(() => new Promise<void>((resolve) => (hasStopped = resolve)));
  const fail = vi.fn();
  let shown: Listening | null = null;
  const listener = new SoundListener(
    (soundId) => {
      asked.push(soundId);
      return new Promise((resolve, reject) => {
        answers.set(soundId, resolve);
        failures.set(soundId, reject);
      });
    },
    stopFetching,
    (listening) => (shown = listening),
    fail,
  );
  return { listener, answers, failures, asked, stopFetching, hasStopped: () => hasStopped(), fail, shown: () => shown };
}

it("plays a sound once it is there, shows how much was heard, and ends", async () => {
  const { listener, answers, shown } = listenerOnBench();
  const listened = listener.listen("a", 200, 0.5);
  expect(shown()).toEqual({ soundId: "a", state: "loading", progress: 0 });
  answers.get("a")?.(new ArrayBuffer(4));
  await listened;
  const audio = FakeAudio.made[0]!;
  expect(audio).toMatchObject({ src: "blob:sound", volume: 0.5, isPaused: false });
  audio.currentTime = 50;
  audio.dispatchEvent(new Event("timeupdate"));
  expect(shown()).toEqual({ soundId: "a", state: "playing", progress: 0.25 });
  audio.dispatchEvent(new Event("ended"));
  expect(shown()).toBeNull();
  expect(revoked).toHaveBeenCalledOnce();
});

it("plays one sound at a time", async () => {
  const { listener, answers, stopFetching, shown } = listenerOnBench();
  const first = listener.listen("a", null, 1);
  const second = listener.listen("b", null, 1);
  // The back end replaces the first itself: a stop could reach it after the
  // second, and end it.
  expect(stopFetching).not.toHaveBeenCalled();
  answers.get("b")?.(new ArrayBuffer(4));
  answers.get("a")?.(new ArrayBuffer(4));
  await Promise.all([first, second]);
  expect(FakeAudio.made).toHaveLength(1);
  expect(shown()?.soundId).toBe("b");
  listener.stop();
  expect(FakeAudio.made[0]?.isPaused).toBe(true);
  expect(shown()).toBeNull();
});

it("listens to another sound only once the stop before it is done", async () => {
  const { listener, answers, asked, stopFetching, hasStopped, shown } = listenerOnBench();
  void listener.listen("a", null, 1);
  listener.stop();
  expect(stopFetching).toHaveBeenCalledOnce();
  const second = listener.listen("b", null, 1);
  await Promise.resolve();
  expect(asked).toEqual(["a"]);
  hasStopped();
  await vi.waitFor(() => expect(asked).toEqual(["a", "b"]));
  answers.get("b")?.(new ArrayBuffer(4));
  await second;
  expect(shown()).toMatchObject({ soundId: "b", state: "playing" });
});

it("asks again for a sound that the one before it ended", async () => {
  const { listener, answers, failures, asked, fail, shown } = listenerOnBench();
  const superseded = { code: "superseded", details: "", fileName: null };
  let listened = listener.listen("a", null, 1);
  failures.get("a")?.(superseded);
  await vi.waitFor(() => expect(asked).toEqual(["a", "a"]));
  answers.get("a")?.(new ArrayBuffer(4));
  await listened;
  expect(shown()).toMatchObject({ soundId: "a", state: "playing" });

  // Once only: something else ends it each time.
  listened = listener.listen("b", null, 1);
  failures.get("b")?.(superseded);
  await vi.waitFor(() => expect(asked).toEqual(["a", "a", "b", "b"]));
  failures.get("b")?.(superseded);
  await listened;
  expect(shown()).toBeNull();
  expect(fail).toHaveBeenCalledWith(superseded);
});

it("follows the volume of the preview", async () => {
  const { listener, answers } = listenerOnBench();
  const listened = listener.listen("a", null, 1);
  listener.setVolume(0);
  answers.get("a")?.(new ArrayBuffer(4));
  await listened;
  expect(FakeAudio.made[0]?.volume).toBe(0);
  listener.setVolume(0.4);
  expect(FakeAudio.made[0]?.volume).toBe(0.4);
});

it("says that a sound cannot be read, but not when it stops where it was cut", async () => {
  const { listener, answers, fail } = listenerOnBench();
  let listened = listener.listen("a", 200, 1);
  answers.get("a")?.(new ArrayBuffer(4));
  await listened;
  FakeAudio.made[0]!.dispatchEvent(new Event("error"));
  expect(fail).toHaveBeenCalledOnce();

  listened = listener.listen("a", 200, 1);
  answers.get("a")?.(new ArrayBuffer(4));
  await listened;
  FakeAudio.made[1]!.currentTime = 60;
  FakeAudio.made[1]!.dispatchEvent(new Event("error"));
  expect(fail).toHaveBeenCalledOnce();
});

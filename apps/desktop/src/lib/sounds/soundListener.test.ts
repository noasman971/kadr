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
  const stopFetching = vi.fn();
  const fail = vi.fn();
  let shown: Listening | null = null;
  const listener = new SoundListener(
    (soundId) => new Promise((resolve) => answers.set(soundId, resolve)),
    stopFetching,
    (listening) => (shown = listening),
    fail,
  );
  return { listener, answers, stopFetching, fail, shown: () => shown };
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
  expect(stopFetching).toHaveBeenCalledOnce();
  answers.get("b")?.(new ArrayBuffer(4));
  answers.get("a")?.(new ArrayBuffer(4));
  await Promise.all([first, second]);
  expect(FakeAudio.made).toHaveLength(1);
  expect(shown()?.soundId).toBe("b");
  listener.stop();
  expect(FakeAudio.made[0]?.isPaused).toBe(true);
  expect(shown()).toBeNull();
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

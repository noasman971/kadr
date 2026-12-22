import { afterEach, describe, expect, it, vi } from "vitest";

import { FIRST_RETRY_MILLISECONDS } from "./thumbnailCache";
import { WaveformCache } from "./waveformCache";

const waveform = { peaksPerSecond: 100, peaks: new Uint8Array(3) };

describe("the waveforms of the sound lanes", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("are asked once, and the timeline hears when one arrives", async () => {
    const fetchWaveform = vi.fn(() => Promise.resolve(waveform));
    const onArrived = vi.fn();
    const cache = new WaveformCache({ fetchWaveform, onArrived });
    expect(cache.waveformFor(4, "/a.mp3")).toBeNull();
    expect(cache.waveformFor(4, "/a.mp3")).toBeNull();
    await vi.waitFor(() => expect(onArrived).toHaveBeenCalledOnce());
    expect(cache.waveformFor(4, "/a.mp3")).toBe(waveform);
    expect(fetchWaveform).toHaveBeenCalledOnce();
  });

  it("of a project left are dropped", async () => {
    let answer: (value: typeof waveform) => void = () => {};
    const onArrived = vi.fn();
    const cache = new WaveformCache({ fetchWaveform: () => new Promise((resolve) => (answer = resolve)), onArrived });
    cache.waveformFor(1, "/a.mp3");
    cache.clear();
    answer(waveform);
    await Promise.resolve();
    expect(onArrived).not.toHaveBeenCalled();
    expect(cache.waveformFor(1, "/a.mp3")).toBeNull();
  });

  it("that failed are asked again when the sound is drawn, later and later", async () => {
    vi.useFakeTimers();
    const fetchWaveform = vi
      .fn(() => Promise.resolve(waveform))
      .mockRejectedValueOnce(new Error("no decoder free"))
      .mockRejectedValueOnce(new Error("no decoder free"));
    const onArrived = vi.fn();
    const cache = new WaveformCache({ fetchWaveform, onArrived });
    cache.waveformFor(4, "/a.mp3");
    await vi.advanceTimersByTimeAsync(FIRST_RETRY_MILLISECONDS - 1);
    expect(cache.waveformFor(4, "/a.mp3")).toBeNull();
    expect(fetchWaveform).toHaveBeenCalledOnce();
    expect(onArrived).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(1);
    expect(onArrived).toHaveBeenCalledOnce();
    cache.waveformFor(4, "/a.mp3");
    expect(fetchWaveform).toHaveBeenCalledTimes(2);

    // Twice as long after the second failure.
    await vi.advanceTimersByTimeAsync(2 * FIRST_RETRY_MILLISECONDS - 1);
    expect(onArrived).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(1);
    cache.waveformFor(4, "/a.mp3");
    await vi.advanceTimersByTimeAsync(0);
    expect(cache.waveformFor(4, "/a.mp3")).toBe(waveform);
  });

  it("that failed in a project left are not waited for", async () => {
    vi.useFakeTimers();
    const onArrived = vi.fn();
    const cache = new WaveformCache({ fetchWaveform: () => Promise.reject(new Error("unreadable")), onArrived });
    cache.waveformFor(1, "/a.mp3");
    await vi.advanceTimersByTimeAsync(0);
    cache.clear();
    await vi.advanceTimersByTimeAsync(FIRST_RETRY_MILLISECONDS);
    expect(onArrived).not.toHaveBeenCalled();
  });
});

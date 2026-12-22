import { describe, expect, it, vi } from "vitest";

import { WaveformCache } from "./waveformCache";

const waveform = { peaksPerSecond: 100, peaks: new Uint8Array(3) };

describe("the waveforms of the sound lanes", () => {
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
});

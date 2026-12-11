import { describe, expect, it } from "vitest";

import type { PlaybackRecord, ShownFrame } from "../playback/framePlayer";
import {
  describeProxyUse,
  measuredSizes,
  parseMeasurementRequest,
  playbackSummaryOf,
  reportNameFor,
  reportNameIn,
  scatteredFrameIndices,
} from "./measurementRun";

describe("parseMeasurementRequest", () => {
  it("keeps the fields it knows", () => {
    expect(
      parseMeasurementRequest('{"video":"a.mp4","playbackFrames":90,"scrubJumps":10,"framesAhead":1,"label":"emulator","reportName":"run-1"}'),
    ).toEqual({ video: "a.mp4", playbackFrames: 90, scrubJumps: 10, framesAhead: 1, label: "emulator", reportName: "run-1" });
    expect(parseMeasurementRequest("{}")).toEqual({});
  });

  it("knows the two ways frames travel", () => {
    expect(parseMeasurementRequest('{"transport":"protocol"}')).toEqual({ transport: "protocol" });
    expect(() => parseMeasurementRequest('{"transport":"carrier pigeon"}')).toThrow(/transport/);
  });

  it("says whether the preview reads proxies", () => {
    expect(parseMeasurementRequest('{"proxies":"off"}')).toEqual({ proxies: "off" });
    expect(parseMeasurementRequest('{"proxies":"use"}')).toEqual({ proxies: "use" });
    expect(() => parseMeasurementRequest('{"proxies":true}')).toThrow(/proxies/);
  });

  it("refuses wrong values instead of measuring something else", () => {
    expect(() => parseMeasurementRequest("[]")).toThrow(/object/);
    expect(() => parseMeasurementRequest('{"playbackFrames":0}')).toThrow(/playbackFrames/);
    expect(() => parseMeasurementRequest('{"framesAhead":1.5}')).toThrow(/framesAhead/);
    expect(() => parseMeasurementRequest('{"video":3}')).toThrow(/video/);
  });
});

describe("measuredSizes", () => {
  it("measures the preview area in device pixels, then half of it", () => {
    expect(measuredSizes({ cssWidth: 411.43, cssHeight: 231.43, devicePixelRatio: 2.625 })).toEqual({
      full: { width: 1080, height: 608 },
      half: { width: 540, height: 304 },
    });
  });
});

describe("scatteredFrameIndices", () => {
  it("is the same on every run, inside the clip, never the same frame twice in a row", () => {
    const first = scatteredFrameIndices(30, 600);
    expect(scatteredFrameIndices(30, 600)).toEqual(first);
    expect(first).toHaveLength(30);
    for (const [position, index] of first.entries()) {
      expect(index).toBeGreaterThanOrEqual(0);
      expect(index).toBeLessThan(600);
      expect(index).not.toBe(first[position - 1]);
    }
    expect(new Set(first).size).toBeGreaterThan(20);
  });
});

function shownFrame(slot: number, shownAt: number, late = false): ShownFrame {
  return {
    slot,
    frameIndex: slot,
    timeTicks: 0,
    roundTripMilliseconds: 30,
    waitingMilliseconds: 1,
    renderingMilliseconds: 20,
    encodingMilliseconds: 2,
    requestLegMilliseconds: 2,
    answerLegMilliseconds: 5,
    transferMilliseconds: 7,
    bytes: 1_000,
    frameWidth: 1080,
    frameHeight: 608,
    decodeMilliseconds: 0.1,
    drawCallMilliseconds: 0.5,
    uploadAndDrawMilliseconds: 3,
    tauriCostMilliseconds: 12.1,
    shownAt,
    drawnByGpuAt: shownAt + 3,
    late,
  };
}

describe("playbackSummaryOf", () => {
  it("counts skipped and late frames as dropped and measures the frame rate reached", () => {
    const record: PlaybackRecord = {
      plannedFrames: 5,
      slotMilliseconds: 1_000 / 30,
      startedAt: 900,
      shown: [shownFrame(0, 1_000), shownFrame(1, 1_033.3), shownFrame(3, 1_100, true)],
      skippedFrameIndices: [2, 4],
      failures: [],
      stopped: false,
    };

    const summary = playbackSummaryOf(record);

    expect(summary.shownFrames).toBe(3);
    expect(summary.droppedFrames).toBe(3);
    expect(summary.lateFrames).toBe(1);
    expect(summary.onTimeFrames).toBe(2);
    expect(summary.gpuTimeUnknownFrames).toBe(0);
    expect(summary.tauriCostMilliseconds?.p50).toBe(12.1);
    expect(summary.targetFramesPerSecond).toBe(30);
    expect(summary.achievedFramesPerSecond).toBe(20);
    expect(summary.firstFrameMilliseconds).toBe(100);
    expect(summary.intervalMilliseconds?.max).toBe(66.7);
    expect(summary.frameSize).toEqual({ width: 1080, height: 608 });
  });
});

describe("describeProxyUse", () => {
  const ready = { state: "ready", widthInPixels: 1280, heightInPixels: 720 } as const;

  it("names the proxy read, which is the default", () => {
    expect(describeProxyUse({}, ready)).toBe("from its 1280×720 proxy");
    expect(describeProxyUse({ proxies: "use" }, { state: "notNeeded" })).toBe("no proxy needed");
    expect(describeProxyUse({}, null)).toBe("no proxy");
  });

  it("says when proxies were turned off, even with one ready", () => {
    expect(describeProxyUse({ proxies: "off" }, ready)).toBe("proxies off");
  });
});

describe("reportNameFor", () => {
  it("is a file name the back end accepts", () => {
    expect(reportNameFor(new Date("2026-12-04T11:30:05.123Z"))).toBe("trial-2026-12-04T11-30-05");
  });
});

describe("reportNameIn", () => {
  it("finds the report's name even in a request that is wrong otherwise", () => {
    expect(reportNameIn('{"reportName":"run-1","framesAhead":0}')).toBe("run-1");
    expect(reportNameIn('{"video":"a.mp4"}')).toBeNull();
    expect(reportNameIn('{"reportName":3}')).toBeNull();
    expect(reportNameIn("not JSON")).toBeNull();
  });
});

// When the phone's screen is kept on: while something runs without a touch.

import { describe, expect, it } from "vitest";

import { needsScreenOn, type EditorActivity, type TrialActivity } from "./screenOn.svelte";

const IDLE_TRIAL: TrialActivity = { isPlaying: false, isMeasuring: false };

/** An editor at rest, but for `changes`. */
function editor(changes: Partial<EditorActivity> = {}): EditorActivity {
  return {
    isPlaying: false,
    loading: null,
    exportState: { phase: "idle" },
    transcription: { phase: "closed" },
    blur: { state: { phase: "closed" } },
    picture: { steadying: null },
    preparedVideos: { percent: null },
    soundFinder: { isDownloading: false },
    settings: { loudness: { phase: "idle" }, analyses: { silences: { phase: "idle" }, beats: { phase: "idle" } } },
    ...changes,
  };
}

/** The settings' analyses at rest, but for `silences` and `beats`. */
function analysing(changes: Partial<EditorActivity["settings"]["analyses"]>): EditorActivity {
  const { settings } = editor();
  return editor({ settings: { ...settings, analyses: { ...settings.analyses, ...changes } } });
}

describe("the phone's screen", () => {
  it("turns off as usual while nothing runs, sheets open or not", () => {
    expect(needsScreenOn(editor(), IDLE_TRIAL)).toBe(false);
    expect(needsScreenOn(editor({ exportState: { phase: "choosing" } }), IDLE_TRIAL)).toBe(false);
    expect(needsScreenOn(editor({ exportState: { phase: "finished" } }), IDLE_TRIAL)).toBe(false);
    expect(needsScreenOn(editor({ transcription: { phase: "choosing" } }), IDLE_TRIAL)).toBe(false);
    expect(needsScreenOn(editor({ blur: { state: { phase: "drawing" } } }), IDLE_TRIAL)).toBe(false);
    expect(needsScreenOn(analysing({ silences: { phase: "found" } }), IDLE_TRIAL)).toBe(false);
  });

  it("stays on while something plays, is written, copied, downloaded, analysed or measured", () => {
    const busyEditors = [
      editor({ isPlaying: true }),
      editor({ loading: { what: "project", copied: 1, total: 3 } }),
      editor({ exportState: { phase: "running" } }),
      editor({ exportState: { phase: "saving" } }),
      editor({ transcription: { phase: "running" } }),
      editor({ blur: { state: { phase: "tracking" } } }),
      editor({ picture: { steadying: { clipId: 3, analysedFrameCount: 0, totalFrameCount: 0 } } }),
      editor({ preparedVideos: { percent: 60 } }),
      editor({ soundFinder: { isDownloading: true } }),
      editor({ settings: { ...editor().settings, loudness: { phase: "measuring" } } }),
      analysing({ silences: { phase: "searching" } }),
      analysing({ beats: { phase: "detecting" } }),
    ];
    for (const busyEditor of busyEditors) {
      expect(needsScreenOn(busyEditor, IDLE_TRIAL), JSON.stringify(busyEditor)).toBe(true);
    }
    expect(needsScreenOn(editor(), { isPlaying: true, isMeasuring: false })).toBe(true);
    expect(needsScreenOn(editor(), { isPlaying: false, isMeasuring: true })).toBe(true);
  });
});

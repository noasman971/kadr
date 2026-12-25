import { beforeEach, describe, expect, it, vi } from "vitest";

import type {
  EditResponse,
  ProjectView,
  TranscribedSubtitles,
  Transcript,
  TranscriptionProgress,
  TranscriptionSettings,
} from "../api/types";

const backend = vi.hoisted(() => ({
  transcribeSpeech:
    vi.fn<
      (
        settings: TranscriptionSettings,
        openingIdentity: number | null,
        onProgress: (progress: TranscriptionProgress) => void,
      ) => Promise<Transcript>
    >(),
  stopTranscription: vi.fn(() => Promise.resolve()),
  addTranscribedSubtitles: vi.fn<(subtitles: TranscribedSubtitles) => Promise<EditResponse>>(),
  finishSaving: vi.fn(() => Promise.resolve()),
  closeProject: vi.fn(() => Promise.resolve()),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("../state/toasts.svelte", () => ({ toasts }));

const { editor } = await import("../state/editor.svelte");
const { TranscriptionRun } = await import("./transcriptionRun.svelte");

/** A project's view; its tracks do not matter to the run. */
function projectView(openingIdentity: number, name: string): ProjectView {
  return {
    openingIdentity,
    revision: 1,
    name,
    filePath: `C:/${name}.kadr`,
    saveFailure: null,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    adoptsFirstVideoFormat: false,
    durationTicks: 0,
    media: [],
    tracks: [],
    undoLabel: null,
    redoLabel: null,
  } as unknown as ProjectView;
}

const SETTINGS: TranscriptionSettings = { model: "fast", language: "fr", range: null, allowModelDownload: false };

/** What a transcription of the first project found. */
function transcript(): Transcript {
  return {
    cues: [{ startTicks: 0, endTicks: 1_000, text: "Bonjour" }],
    language: "fr",
    range: { startTicks: 0, endTicks: 10_000 },
    soundLayout: "0123456789abcdef",
    openingIdentity: 1,
  };
}

describe("the automatic-subtitles dialog's transcription", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(projectView(1, "interview"));
  });

  it("transcribes the project shown, and adds the cues to that opening", async () => {
    backend.transcribeSpeech.mockResolvedValueOnce(transcript());
    backend.addTranscribedSubtitles.mockResolvedValueOnce({
      view: { ...projectView(1, "interview"), revision: 2 },
      outcome: { createdClipIds: [7], notices: [] },
    } as unknown as EditResponse);
    const run = new TranscriptionRun(() => undefined);

    expect(await run.transcribe(SETTINGS, null)).toBe(true);
    expect(backend.transcribeSpeech).toHaveBeenCalledWith(SETTINGS, 1, expect.any(Function));
    expect(backend.addTranscribedSubtitles).toHaveBeenCalledWith(
      expect.objectContaining({ trackId: null, soundLayout: "0123456789abcdef", openingIdentity: 1 }),
    );
    expect(editor.selectedClipIds).toEqual([7]);
    run.dispose();
  });

  it("says so when another project was opened before the window heard of it", async () => {
    // The back end refuses the cues: Claude's project is open there already.
    backend.transcribeSpeech.mockResolvedValueOnce(transcript());
    backend.addTranscribedSubtitles.mockRejectedValueOnce({
      code: "projectChanged",
      details: "the change was made on another project than the one now open",
      fileName: null,
    });
    const run = new TranscriptionRun(() => undefined);

    expect(await run.transcribe(SETTINGS, 4)).toBe(false);
    expect(run.phase).toBe("failed");
    expect(run.failureDetails).toContain("another project");
    run.dispose();
  });

  it("stops, closes and adds nothing when the window leaves the project", async () => {
    let answer: (found: Transcript) => void = () => undefined;
    backend.transcribeSpeech.mockImplementationOnce(
      () =>
        new Promise<Transcript>((resolve) => {
          answer = resolve;
        }),
    );
    const onProjectLeft = vi.fn();
    const run = new TranscriptionRun(onProjectLeft);
    const transcribing = run.transcribe(SETTINGS, 4);
    expect(run.phase).toBe("running");

    // Claude opens another project; its track 4 is another track.
    editor.showProject(projectView(2, "other"));
    expect(onProjectLeft).toHaveBeenCalledTimes(1);
    expect(backend.stopTranscription).toHaveBeenCalled();
    expect(run.phase).toBe("choosing");

    // The first project's transcription still answers: nothing is added anywhere.
    answer(transcript());
    expect(await transcribing).toBe(false);
    expect(backend.addTranscribedSubtitles).not.toHaveBeenCalled();
    expect(run.phase).toBe("choosing");

    // Once the dialog is gone, leaving a project concerns it no more.
    run.dispose();
    await editor.closeProject(false);
    expect(onProjectLeft).toHaveBeenCalledTimes(1);
  });
});

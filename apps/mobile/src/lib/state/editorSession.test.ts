// The editor's automatic subtitles and export choice (decision records 0125
// and 0126), with the back end mocked: what is asked of it, and what the
// sheets show.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type {
  EditResponse,
  ExportEvent,
  ExportStarted,
  ProjectView,
  SpeechModelsView,
  TranscribedSubtitles,
  Transcript,
  TranscriptionProgress,
  TranscriptionSettings,
} from "$desktop/api/types";

import type { MobileExportFormat } from "../api/editorBackend";

const backend = vi.hoisted(() => ({
  openProject: vi.fn<(fileName: string) => Promise<ProjectView>>(),
  listSpeechModels: vi.fn<() => Promise<SpeechModelsView>>(),
  transcribeSpeech:
    vi.fn<
      (
        settings: TranscriptionSettings,
        openingIdentity: number | null,
        onProgress: (progress: TranscriptionProgress) => void,
      ) => Promise<Transcript>
    >(),
  stopTranscription: vi.fn<() => Promise<void>>(),
  addTranscribedSubtitles: vi.fn<(subtitles: TranscribedSubtitles) => Promise<EditResponse>>(),
  startExport:
    vi.fn<
      (openingIdentity: number | null, format: MobileExportFormat, onEvent: (event: ExportEvent) => void) => Promise<ExportStarted>
    >(),
}));

vi.mock("../api/editorBackend", () => backend);
// The preview's frames never come: the tests look at the sheets only.
vi.mock("../api/mobileBackend", () => ({ fetchTimedPreviewFrame: () => new Promise(() => undefined) }));

const { EditorSession } = await import("./editorSession.svelte");

/** A promise the test settles by hand, standing for an answer still on its way. */
function pendingAnswer<Answer>() {
  let resolve: (answer: Answer) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  const promise = new Promise<Answer>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

/** A project of one video with its sound, `revision` and opening `openingIdentity`. */
function projectView(revision = 1, openingIdentity = 7): ProjectView {
  return {
    openingIdentity,
    revision,
    name: "Interview",
    filePath: "Interview.kadr",
    saveFailure: null,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    adoptsFirstVideoFormat: false,
    durationTicks: 705_600_000 * 10,
    media: [],
    tracks: [
      {
        id: 1,
        kind: "video",
        name: "Video",
        isMuted: false,
        hasSound: true,
        isHidden: false,
        subtitleStyle: null,
        clips: [{ id: 3, trackId: 1, kind: "video", startTicks: 0, durationTicks: 705_600_000 * 10 }],
      },
    ],
    undoLabel: null,
    redoLabel: null,
  } as unknown as ProjectView;
}

const MODELS: SpeechModelsView = {
  models: [
    { name: "fast", sizeInMegabytes: 60, isDownloaded: false },
    { name: "balanced", sizeInMegabytes: 190, isDownloaded: true },
    { name: "accurate", sizeInMegabytes: 574, isDownloaded: false },
  ],
  defaultModel: "fast",
  source: "huggingface.co (ggerganov/whisper.cpp)",
  folder: "/sdcard/Android/data/org.kadr.mobile/files/SpeechModels",
};

const TRANSCRIPT: Transcript = {
  cues: [
    { startTicks: 0, endTicks: 705_600_000, text: "Hello" },
    { startTicks: 705_600_000, endTicks: 1_411_200_000, text: "everyone" },
  ],
  language: "en",
  range: { startTicks: 0, endTicks: 705_600_000 * 10 },
  soundLayout: "layout",
  openingIdentity: 7,
};

async function sessionWithAProject() {
  const session = new EditorSession();
  backend.openProject.mockResolvedValue(projectView());
  await session.openProject("Interview.kadr");
  return session;
}

beforeEach(() => {
  vi.clearAllMocks();
  backend.listSpeechModels.mockResolvedValue(MODELS);
  backend.stopTranscription.mockResolvedValue(undefined);
});

describe("automatic subtitles", () => {
  it("offers the phone's default model and downloads it only after the user tapped the download button", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    expect(session.transcription.phase).toBe("choosing");
    expect(session.chosenSpeechModel).toBe("fast");

    backend.transcribeSpeech.mockReturnValue(new Promise(() => undefined));
    void session.startTranscription(true);
    expect(backend.transcribeSpeech).toHaveBeenCalledWith(
      { model: "fast", language: null, range: null, allowModelDownload: true },
      7,
      expect.any(Function),
    );
    expect(session.transcription).toEqual({ phase: "running", stage: "downloadingModel", fraction: 0 });
  });

  it("never asks for a download of a model already on the phone", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    session.chosenSpeechModel = "balanced";
    session.chosenSpeechLanguage = "fr";
    backend.transcribeSpeech.mockReturnValue(new Promise(() => undefined));
    void session.startTranscription(true);
    expect(backend.transcribeSpeech.mock.calls[0]?.[0]).toEqual({
      model: "balanced",
      language: "fr",
      range: null,
      allowModelDownload: false,
    });
    expect(session.transcription).toEqual({ phase: "running", stage: "loadingModel", fraction: 0 });
  });

  it("adds the cues on a new track as one step, then closes the sheet", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    backend.transcribeSpeech.mockImplementation(async (_settings, _opening, onProgress) => {
      onProgress({ stage: "recognisingSpeech", fraction: 0.5 });
      return TRANSCRIPT;
    });
    backend.addTranscribedSubtitles.mockResolvedValue({
      view: projectView(2),
      outcome: { createdClipIds: [10, 11], notices: [] },
    } as EditResponse);

    await session.startTranscription(false);

    expect(backend.addTranscribedSubtitles).toHaveBeenCalledWith({
      cues: TRANSCRIPT.cues,
      language: "en",
      range: TRANSCRIPT.range,
      trackId: null,
      soundLayout: "layout",
      openingIdentity: 7,
    });
    expect(session.view?.revision).toBe(2);
    expect(session.transcription.phase).toBe("closed");
    expect(session.notice).toContain("2");
  });

  it("ignores what a stopped transcription still sends", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    const answer = pendingAnswer<Transcript>();
    backend.transcribeSpeech.mockReturnValue(answer.promise);
    const running = session.startTranscription(false);

    await session.stopTranscription();
    expect(backend.stopTranscription).toHaveBeenCalled();
    answer.resolve(TRANSCRIPT);
    await running;

    expect(backend.addTranscribedSubtitles).not.toHaveBeenCalled();
    expect(session.transcription.phase).toBe("closed");
  });

  it("does not show the superseded error of a transcription replaced by another", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    backend.transcribeSpeech.mockRejectedValue({ code: "superseded", details: "a newer transcription started" });
    await session.startTranscription(false);
    expect(session.transcription.phase).toBe("running");
  });

  it("shows a failure with its details, and an empty transcript adds nothing", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    backend.transcribeSpeech.mockRejectedValue({
      code: "transcriptionFailed",
      details: "this phone's processor lacks the dot product instructions",
    });
    await session.startTranscription(false);
    expect(session.transcription).toMatchObject({
      phase: "failed",
      details: "this phone's processor lacks the dot product instructions",
    });

    await session.retrySubtitles();
    backend.transcribeSpeech.mockResolvedValue({ ...TRANSCRIPT, cues: [] });
    await session.startTranscription(false);
    expect(backend.addTranscribedSubtitles).not.toHaveBeenCalled();
    expect(session.transcription.phase).toBe("failed");
  });
});

describe("the export", () => {
  it("asks for the video or the sound alone, then exports in the format chosen", async () => {
    const session = await sessionWithAProject();
    session.chooseExport();
    expect(session.exportState.phase).toBe("choosing");

    backend.startExport.mockResolvedValue({ filePath: "Exports/Interview.mp3" } as ExportStarted);
    await session.startExport("mp3");
    expect(backend.startExport).toHaveBeenCalledWith(7, "mp3", expect.any(Function));
    expect(session.exportState).toMatchObject({ phase: "running", format: "mp3", filePath: "Exports/Interview.mp3" });
  });
});

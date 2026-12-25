// The editor's automatic subtitles, export choice (decision records 0125 and
// 0126), subtitle cues on the timeline (phase 9i), blur tool (phase 9j,
// decision record 0140), subtitles by hand, silences and beats (phase 9q,
// decision record 0143), the home screen's projects renamed and deleted (phase 9r,
// decision record 0144), and a project left while it loads, with the back end mocked: what is asked of
// it, and what the sheets show.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type {
  AddFoundSoundRequest,
  NormalizeLoudnessResponse,
  BlurShapeChoice,
  ClipOverlay,
  EditRequest,
  EditResponse,
  ExportEvent,
  ExportFormats,
  ExportStarted,
  FoundSound,
  ProjectSoundCredits,
  ProjectView,
  SilencePlan,
  SilenceSearchSettings,
  SourceRegion,
  SpeechModelsView,
  TrackedBlurView,
  TrackingEvent,
  TranscribedSubtitles,
  Transcript,
  TranscriptionProgress,
  TranscriptionSettings,
} from "$desktop/api/types";

import type {
  AppFacts,
  GalleryVideo,
  MediaAdded,
  MediaPlacement,
  MediaVideo,
  MobileExportChoices,
  MobileExportFormat,
  PageStart,
  PickedFiles,
  PickedKind,
  PickProgress,
  ProjectStarted,
  ProjectSummary,
} from "../api/editorBackend";
import { translate, translateDesktopText, translateErrorCode, translateUndoLabel } from "../i18n/translate";

const backend = vi.hoisted(() => ({
  openProject: vi.fn<(fileName: string) => Promise<ProjectView>>(),
  closeProject: vi.fn<() => Promise<void>>(),
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
  addFoundSound: vi.fn<(request: AddFoundSoundRequest) => Promise<EditResponse>>(),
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
      (
        openingIdentity: number | null,
        format: MobileExportFormat,
        choices: MobileExportChoices,
        onEvent: (event: ExportEvent) => void,
      ) => Promise<ExportStarted>
    >(),
  cancelExport: vi.fn<() => Promise<void>>(),
  publishExport: vi.fn<(exportFileName: string) => Promise<GalleryVideo | null>>(),
  getExportFormats: vi.fn<() => Promise<ExportFormats>>(),
  replaceClipVideo:
    vi.fn<(clipId: number, mediaFileName: string | null, openingIdentity: number | null) => Promise<EditResponse | null>>(),
  pickLookFile: vi.fn<() => Promise<string | null>>(),
  chooseClipLutFile: vi.fn<(clipId: number, fileName: string, openingIdentity: number | null) => Promise<EditResponse>>(),
  getClipOverlay: vi.fn<(clipId: number, timeTicks: number) => Promise<ClipOverlay | null>>(),
  startRegionTracking:
    vi.fn<
      (
        clipId: number,
        timeTicks: number,
        region: SourceRegion,
        shape: BlurShapeChoice,
        effectId: number | null,
        openingIdentity: number | null,
        onEvent: (event: TrackingEvent) => void,
      ) => Promise<{ clipId: number }>
    >(),
  cancelRegionTracking: vi.fn<() => Promise<void>>(),
  undo: vi.fn<(openingIdentity: number | null) => Promise<ProjectView>>(),
  getTimelineSound: vi.fn<(firstSample: number, sampleCount: number) => Promise<Float32Array>>(),
  pickMedia: vi.fn<(kind: PickedKind) => Promise<string | null>>(),
  pickSeveral: vi.fn<(onProgress: (progress: PickProgress) => void) => Promise<PickedFiles>>(),
  createProject: vi.fn<(mediaFileNames: string[]) => Promise<ProjectStarted>>(),
  addMediaFiles:
    vi.fn<(fileNames: string[], placement: MediaPlacement, openingIdentity: number | null) => Promise<MediaAdded>>(),
  normalizeClipLoudness:
    vi.fn<
      (
        clipIds: number[],
        targetLufs: number,
        openingIdentity: number | null,
        onProgress: (fraction: number) => void,
      ) => Promise<NormalizeLoudnessResponse>
    >(),
  stopLoudnessMeasure: vi.fn<() => Promise<void>>(),
  findClipSilences:
    vi.fn<
      (
        clipId: number,
        settings: SilenceSearchSettings,
        openingIdentity: number | null,
        onProgress: (fraction: number) => void,
      ) => Promise<SilencePlan>
    >(),
  stopSilenceSearch: vi.fn<() => Promise<void>>(),
  detectClipBeats:
    vi.fn<(clipId: number, openingIdentity: number | null, onProgress: (fraction: number) => void) => Promise<ProjectView>>(),
  stopBeatDetection: vi.fn<() => Promise<void>>(),
  importSubtitleFile: vi.fn<(fileName: string, openingIdentity: number | null) => Promise<EditResponse>>(),
  stopCopies: vi.fn<() => Promise<void>>(),
  startPage: vi.fn<(onExportEvent: (event: ExportEvent) => void) => Promise<PageStart>>(),
  forgetExport: vi.fn<() => Promise<void>>(),
  publishWaitingExports: vi.fn<() => Promise<number>>(),
  appFacts: vi.fn<() => Promise<AppFacts>>(),
  listProjects: vi.fn<() => Promise<ProjectSummary[]>>(),
  listMediaVideos: vi.fn<() => Promise<MediaVideo[]>>(),
  renameProject: vi.fn<(fileName: string, newName: string) => Promise<string>>(),
  deleteProject: vi.fn<(fileName: string) => Promise<void>>(),
  projectSoundCredits: vi.fn<(openingIdentity: number) => Promise<ProjectSoundCredits>>(() =>
    Promise.resolve({ text: null, soundCount: 0 }),
  ),
}));

vi.mock("../api/editorBackend", () => backend);
// The preview's frames never come, unless a test about them says otherwise.
const preview = vi.hoisted(() => ({
  fetchTimedPreviewFrame: vi.fn<
    (timeTicks: number, maxWidth: number, maxHeight: number, trial: EditRequest | null, isQuick?: boolean) => Promise<ArrayBuffer>
  >(() => new Promise(() => undefined)),
}));
vi.mock("../api/mobileBackend", () => preview);

const { EditorSession } = await import("./editorSession.svelte");
const { ENGINE_TIMINGS_LENGTH } = await import("../api/timedPreviewFrame");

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
  backend.getExportFormats.mockResolvedValue({ videoCodecs: [], soundFormats: [] });
  backend.stopCopies.mockResolvedValue(undefined);
  backend.startPage.mockResolvedValue({ view: null, export: null, isPickLost: false });
  backend.forgetExport.mockResolvedValue(undefined);
  backend.publishWaitingExports.mockResolvedValue(0);
});

describe("a page that starts", () => {
  const PROGRESS: ExportEvent = { type: "progress", encodedFrameCount: 30, totalFrameCount: 120, elapsedSeconds: 2, secondsLeft: 6 };
  const FINISHED: ExportEvent = {
    type: "finished",
    filePath: "/sdcard/Exports/Interview.mp4",
    fileSizeInBytes: 1000,
    videoFrameCount: 120,
    elapsedSeconds: 8,
    encoderName: "c2.android.avc.encoder",
    warnings: [],
  } as unknown as ExportEvent;
  const IN_GALLERY: GalleryVideo = { uri: "content://media/42", folder: "Movies/Kadr", name: "Interview.mp4" };

  beforeEach(() => {
    backend.appFacts.mockResolvedValue({ canPickVideos: true, canShare: true, mediaFolder: "Media" });
    backend.listMediaVideos.mockResolvedValue([]);
    backend.listProjects.mockResolvedValue([]);
    backend.publishExport.mockResolvedValue(IN_GALLERY);
  });

  it("shows the project and the export of the page before it, then hears the rest", async () => {
    let say: (event: ExportEvent) => void = () => undefined;
    backend.startPage.mockImplementation((onExportEvent) => {
      say = onExportEvent;
      return Promise.resolve({
        view: projectView(4),
        export: { format: "mp4", filePath: "/sdcard/Exports/Interview.mp4", lastEvent: PROGRESS },
        isPickLost: false,
      });
    });
    const session = new EditorSession();
    await session.loadHome();
    expect(session.view?.revision).toBe(4);
    expect(session.exportState).toEqual({
      phase: "running",
      format: "mp4",
      fraction: 0.25,
      filePath: "/sdcard/Exports/Interview.mp4",
    });

    say(FINISHED);
    await vi.waitFor(() => expect(session.exportState.phase).toBe("finished"));
    expect(backend.publishExport.mock.calls).toEqual([["Interview.mp4"]]);
    expect(session.exportState).toMatchObject({ gallery: IN_GALLERY, hasGalleryFailed: false });
    session.dismissExport();
    expect(backend.forgetExport).toHaveBeenCalledOnce();
  });

  it("keeps the order of what the export says while the page asks for it", async () => {
    backend.startPage.mockImplementation((onExportEvent) => {
      onExportEvent({ type: "cancelled" });
      return Promise.resolve({
        view: projectView(),
        export: { format: "mp4", filePath: "/sdcard/Exports/Interview.mp4", lastEvent: PROGRESS },
        isPickLost: false,
      });
    });
    const session = new EditorSession();
    await session.loadHome();
    expect(session.exportState).toEqual({ phase: "cancelled" });
  });

  it("says that the files being chosen were lost, and that an earlier export reached the gallery", async () => {
    backend.startPage.mockResolvedValue({ view: null, export: null, isPickLost: true });
    backend.publishWaitingExports.mockResolvedValue(1);
    const session = new EditorSession();
    await session.loadHome();
    expect(session.view).toBeNull();
    expect(session.notice).toBe(`${translate("home.pickLost")} ${translate("home.oneExportSaved", { count: 1 })}`);

    // Asked once: the home screen lists its projects again after each one.
    await session.loadHome();
    expect(backend.startPage).toHaveBeenCalledOnce();
    expect(backend.publishWaitingExports).toHaveBeenCalledOnce();
  });

  it("leaves alone the project opened while it asked", async () => {
    const start = pendingAnswer<PageStart>();
    backend.startPage.mockReturnValue(start.promise);
    backend.openProject.mockResolvedValue(projectView(1, 9));
    const session = new EditorSession();
    const loading = session.loadHome();
    await vi.waitFor(() => expect(backend.startPage).toHaveBeenCalledOnce());
    const opening = session.openProject("Interview.kadr");
    start.resolve({ view: projectView(4, 7), export: null, isPickLost: true });
    await Promise.all([loading, opening]);
    expect(session.view?.openingIdentity).toBe(9);
    expect(session.notice).toBeNull();
  });
});

describe("the preview's frame", () => {
  const ONE_SECOND = 705_600_000;
  const area = (cssWidth: number, cssHeight: number) => ({ cssWidth, cssHeight, devicePixelRatio: 2 });
  /** The frames asked so far, as `[ticks, width, height]`. */
  const askedFrames = () => preview.fetchTimedPreviewFrame.mock.calls.map(([ticks, width, height]) => [ticks, width, height]);
  /** The edit the last frame was asked with, not made yet. */
  const lastTrial = () => preview.fetchTimedPreviewFrame.mock.calls.at(-1)?.[3];

  beforeEach(() => {
    preview.fetchTimedPreviewFrame.mockReset();
    preview.fetchTimedPreviewFrame.mockResolvedValue(new ArrayBuffer(0));
    backend.openProject.mockResolvedValue(projectView());
  });

  it("is asked once the preview is measured, never at an unknown size", async () => {
    const session = new EditorSession();
    await session.openProject("Interview.kadr");
    expect(askedFrames()).toEqual([]);

    session.previewArea = area(400, 500);
    await vi.waitFor(() => expect(session.hasFrame).toBe(true));
    expect(askedFrames()).toEqual([[0, 800, 1000]]);
  });

  it("comes from a little before first, after a long jump in videos not prepared yet", async () => {
    const session = new EditorSession();
    session.previewArea = area(400, 500);
    await session.openProject("Interview.kadr");
    await vi.waitFor(() => expect(session.hasFrame).toBe(true));
    const asked = () => preview.fetchTimedPreviewFrame.mock.calls.map(([ticks, , , , isQuick]) => [ticks, isQuick]);
    const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

    preview.fetchTimedPreviewFrame.mockClear();
    session.seek(2 * ONE_SECOND);
    await settled();
    expect(asked()).toEqual([[2 * ONE_SECOND, false]]);

    session.preparedVideos.current = { videoCount: 1, preparedCount: 0, fraction: 0.5, isPreviewSlower: false };
    preview.fetchTimedPreviewFrame.mockClear();
    session.seek(0);
    await settled();
    expect(asked()).toEqual([
      [0, true],
      [0, false],
    ]);

    // Close to the last one, the exact frame is asked for alone.
    preview.fetchTimedPreviewFrame.mockClear();
    session.seek(ONE_SECOND / 2);
    await settled();
    expect(asked()).toEqual([[ONE_SECOND / 2, false]]);
  });

  it("is asked again when a sheet that shrank the preview closes", async () => {
    const session = new EditorSession();
    session.previewArea = area(400, 500);
    await session.openProject("Interview.kadr");
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(1));

    session.previewArea = area(400, 300);
    await Promise.resolve();
    expect(askedFrames()).toHaveLength(1);

    session.seek(ONE_SECOND);
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(2));
    expect(askedFrames()[1]).toEqual([ONE_SECOND, 800, 600]);

    session.previewArea = area(400, 500);
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(3));
    expect(askedFrames()[2]).toEqual([ONE_SECOND, 800, 1000]);
  });

  it("has more detail once the fingers that zoomed into it are off", async () => {
    const session = new EditorSession();
    session.previewArea = area(400, 500);
    await session.openProject("Interview.kadr");
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(1));

    session.zoomPreview({ scale: 1.5, centre: { x: 540, y: 960 } }, false);
    await Promise.resolve();
    expect(askedFrames()).toHaveLength(1);

    // Four times closer: twice the detail at most.
    session.zoomPreview({ scale: 4, centre: { x: 540, y: 960 } }, true);
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(2));
    expect(askedFrames()[1]).toEqual([0, 1600, 2000]);

    session.zoomPreview(null, true);
    session.seek(ONE_SECOND);
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(3));
    expect(askedFrames()[2]).toEqual([ONE_SECOND, 800, 1000]);
  });

  it("no longer says a frame failed once another one shows, and keeps other failures", async () => {
    const session = new EditorSession();
    session.previewArea = area(400, 500);
    await session.openProject("Interview.kadr");
    await vi.waitFor(() => expect(session.hasFrame).toBe(true));

    preview.fetchTimedPreviewFrame.mockRejectedValueOnce(new Error("the decoder stopped"));
    session.seek(ONE_SECOND);
    await vi.waitFor(() => expect(session.failure).not.toBeNull());
    session.seek(2 * ONE_SECOND);
    await vi.waitFor(() => expect(session.failure).toBeNull());

    session.failure = "The project could not be saved.";
    session.seek(ONE_SECOND);
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(4));
    await Promise.resolve();
    expect(session.failure).toBe("The project could not be saved.");
  });

  it("shows an edit under a finger without making it, until it is made or dropped", async () => {
    const session = new EditorSession();
    session.previewArea = area(400, 500);
    await session.openProject("Interview.kadr");
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(1));
    const louder: EditRequest = { type: "setClipColor", clipId: 3, changes: { contrast: 1.5 } };

    session.tryOut(() => session.edit(louder));
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(2));
    expect(lastTrial()).toEqual(louder);
    expect(backend.applyEdit).not.toHaveBeenCalled();

    session.dropTrial();
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(3));
    expect(lastTrial()).toBeNull();

    session.tryOut(() => session.edit(louder));
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(4));
    backend.applyEdit.mockResolvedValue({ view: projectView(2), outcome: { createdClipIds: [], notices: [] } } as unknown as EditResponse);
    await session.edit(louder);
    expect(backend.applyEdit).toHaveBeenCalledWith(louder, 7);
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(5));
    expect(lastTrial()).toBeNull();
  });

  it("follows a finger that changes the same thing again before the first change is made", async () => {
    const session = new EditorSession();
    session.previewArea = area(400, 500);
    await session.openProject("Interview.kadr");
    await vi.waitFor(() => expect(askedFrames()).toHaveLength(1));
    const contrastOf = (contrast: number): EditRequest => ({ type: "setClipColor", clipId: 3, changes: { contrast } });
    // Files being added hold back every change asked after them.
    const added = pendingAnswer<EditResponse | null>();
    const adding = session.sendChange(() => added.promise);
    const answers = [contrastOf(1.5), contrastOf(1.2)].map((request, index) => {
      const answer = pendingAnswer<EditResponse>();
      backend.applyEdit.mockReturnValueOnce(answer.promise);
      const view = projectView(index + 2);
      return { request, give: () => answer.resolve({ view, outcome: { createdClipIds: [], notices: [] } } as unknown as EditResponse) };
    });

    session.tryOut(() => session.edit(contrastOf(1.5)));
    const first = session.edit(contrastOf(1.5));
    session.tryOut(() => session.edit(contrastOf(1.2)));
    await vi.waitFor(() => expect(lastTrial()).toEqual(contrastOf(1.2)));
    const second = session.edit(contrastOf(1.2));

    added.resolve(null);
    await adding;
    answers[0]?.give();
    await first;
    await vi.waitFor(() => expect(askedFrames().length).toBeGreaterThan(3));
    expect(lastTrial()).toEqual(contrastOf(1.2));
    answers[1]?.give();
    await second;
    await vi.waitFor(() => expect(lastTrial()).toBeNull());
    expect(backend.applyEdit.mock.calls.map(([request]) => request)).toEqual(answers.map(({ request }) => request));
  });
});

describe("the words typed in a title", () => {
  const PLACED = { positionX: 0, positionY: 0, scale: 1, rotation: 0 };
  /** What the back end holds: the titles over the video, and what they say. */
  let project: { revision: number; titles: Array<{ id: number; words: string }> };
  /** The answers held back, for the test to give, when it holds them. */
  let held: Array<() => void> | null;

  const viewNow = (): ProjectView => {
    const view = projectView(project.revision);
    const clips = project.titles.map(({ id, words }) => ({
      id,
      trackId: 2,
      kind: "text",
      startTicks: 0,
      durationTicks: view.durationTicks,
      text: { text: words, fontSize: 96 },
      positionX: { value: 0, keyframes: [] },
      positionY: { value: 0, keyframes: [] },
      scale: { value: 1, keyframes: [] },
      rotation: { value: 0, keyframes: [] },
    }));
    return { ...view, tracks: [{ ...view.tracks[0], id: 2, name: "Titles", hasSound: false, clips }, ...view.tracks] } as unknown as ProjectView;
  };

  /** What the preview was last asked to show: the words tried out, a move, or the project itself. */
  const shown = () => {
    const trial = preview.fetchTimedPreviewFrame.mock.calls.at(-1)?.[3] ?? null;
    if (trial?.type === "setClipText") {
      return trial.changes.text ?? trial.changes;
    }
    return trial?.type === "addTitle" ? `new: ${trial.text}` : (trial?.type ?? "project");
  };
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
  const sent = () => backend.applyEdit.mock.calls.map(([request]) => request);
  const words = (text: string): EditRequest => ({ type: "setClipText", clipId: 5, changes: { text } });

  beforeEach(() => {
    project = { revision: 1, titles: [{ id: 5, words: "Hello" }] };
    held = null;
    preview.fetchTimedPreviewFrame.mockReset();
    preview.fetchTimedPreviewFrame.mockResolvedValue(new ArrayBuffer(0));
    backend.openProject.mockImplementation(async () => viewNow());
    backend.applyEdit.mockReset();
    backend.applyEdit.mockImplementation(async (request) => {
      if (held) {
        await new Promise<void>((resolve) => held?.push(resolve));
      }
      const createdClipIds: number[] = [];
      if (request.type === "setClipText" && request.changes.text != null) {
        const title = project.titles.find(({ id }) => id === request.clipId);
        Object.assign(title ?? {}, { words: request.changes.text });
      } else if (request.type === "addTitle") {
        project.titles.push({ id: 9, words: request.text });
        createdClipIds.push(9);
      }
      project.revision += 1;
      return { view: viewNow(), outcome: { createdClipIds, notices: [] } } as unknown as EditResponse;
    });
  });

  async function sessionTyping(typed: string) {
    const session = new EditorSession();
    session.previewArea = { cssWidth: 400, cssHeight: 500, devicePixelRatio: 1 };
    await session.openProject("Interview.kadr");
    session.select(5);
    session.title.open();
    session.title.type(typed);
    await settle();
    expect(shown()).toBe(typed);
    return session;
  }

  /** A finger on the title of the text sheet is now at `positionX`. */
  const drag = (session: Awaited<ReturnType<typeof sessionTyping>>, positionX: number) =>
    session.tryOut(() => session.title.place(5, PLACED, { ...PLACED, positionX }));

  it("are made first when a finger moves it, and never leave the preview", async () => {
    const session = await sessionTyping("Bonjour");
    held = [];
    drag(session, 10);
    drag(session, 20);
    await settle();
    expect(session.title.words).toBe("Bonjour");
    // The project does not have them yet: they still show, where the title was.
    expect(shown()).toBe("Bonjour");
    held.shift()?.();
    await settle();
    // Then the move under the finger, though it has not moved since.
    expect(shown()).toBe("setClipValues");

    const placing = session.title.place(5, PLACED, { ...PLACED, positionX: 20 });
    await settle();
    expect(shown()).toBe("setClipValues");
    held.shift()?.();
    await placing;
    await settle();
    expect(shown()).toBe("project");
    expect(session.title.words).toBe("Bonjour");
    // Two undo steps: the words, then the move.
    expect(sent().map((request) => request.type)).toEqual(["setClipText", "setClipValues"]);
  });

  it("show at once when they are typed on while the ones before are being made", async () => {
    const session = await sessionTyping("Bonjour");
    held = [];
    void session.title.commitWords();
    session.title.type("Bonjour !");
    await settle();
    expect(shown()).toBe("Bonjour !");
    // The words the title had, typed again before the answer, are new ones.
    session.title.type("Hello");
    void session.title.commitWords();
    held.shift()?.();
    await settle();
    expect(session.title.words).toBe("Hello");
    held.shift()?.();
    await settle();
    expect(sent()).toEqual([words("Bonjour"), words("Hello")]);
    expect(session.title.words).toBe("Hello");
    expect(shown()).toBe("project");
  });

  it("stay when an import ends meanwhile, with the title selected", async () => {
    const session = await sessionTyping("Bonjour");
    backend.pickSeveral.mockResolvedValue({ names: ["a.mp4"], failedCount: 0, noSpaceCount: 0 });
    backend.addMediaFiles.mockImplementation(async () => {
      project.revision += 1;
      return { view: viewNow(), outcome: { createdClipIds: [3], notices: [] }, leftOut: [] } as unknown as MediaAdded;
    });
    await session.addMedia();
    await settle();
    expect(shown()).toBe("Bonjour");
    expect(session.title.words).toBe("Bonjour");
    expect(session.selectedClipId).toBe(5);
  });

  it("show again when what a finger tried out is dropped", async () => {
    const session = await sessionTyping("Bonjour");
    drag(session, 10);
    session.title.type("Bonjour !");
    session.dropTrial();
    await settle();
    expect(shown()).toBe("Bonjour !");
  });

  it("are saved when the project is left with the sheet open", async () => {
    backend.closeProject.mockResolvedValue(undefined);
    const session = await sessionTyping("Bonjour");
    await session.closeProject();
    expect(project.titles).toEqual([{ id: 5, words: "Bonjour" }]);
    expect(session.view).toBeNull();
  });

  it("are saved when the project is left before their title is added", async () => {
    backend.closeProject.mockResolvedValue(undefined);
    const session = new EditorSession();
    await session.openProject("Interview.kadr");
    session.title.openNewTitle();
    session.title.type("Hi");
    void session.title.commitWords();
    session.title.type("Hi there");
    await session.closeProject();
    expect(project.titles.at(-1)).toEqual({ id: 9, words: "Hi there" });
    expect(session.view).toBeNull();
    expect(session.selectedClipId).toBeNull();
  });

  it("show once, not over the title being added with the ones before", async () => {
    const session = new EditorSession();
    session.previewArea = { cssWidth: 400, cssHeight: 500, devicePixelRatio: 1 };
    await session.openProject("Interview.kadr");
    session.title.openNewTitle();
    session.title.type("Hi");
    held = [];
    void session.title.commitWords();
    session.title.type("Hi there");
    await settle();
    expect(shown()).toBe("new: Hi");
    held.shift()?.();
    preview.fetchTimedPreviewFrame.mockClear();
    await settle();
    const trials = preview.fetchTimedPreviewFrame.mock.calls.map(([, , , trial]) => trial?.type ?? "project");
    expect(trials).not.toContain("addTitle");
    expect(shown()).toBe("Hi there");
    expect(session.selectedClipId).toBe(9);
  });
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

const SECOND = 705_600_000;

/** The project with a subtitle track above its video: cue 20 from 1 s to 3 s, cue 21 from 3 s to 4 s. */
function projectWithCues(revision = 1, openingIdentity = 7): ProjectView {
  const view = projectView(revision, openingIdentity);
  const subtitleTrack = {
    id: 9,
    kind: "subtitle",
    name: "Subtitles",
    isMuted: false,
    hasSound: false,
    isHidden: false,
    subtitleStyle: null,
    clips: [
      { id: 20, trackId: 9, kind: "subtitle", startTicks: SECOND, durationTicks: 2 * SECOND, cueText: "ask not what" },
      { id: 21, trackId: 9, kind: "subtitle", startTicks: 3 * SECOND, durationTicks: SECOND, cueText: "your country" },
    ],
  };
  return { ...view, tracks: [subtitleTrack, ...view.tracks] } as unknown as ProjectView;
}

async function sessionWithCues() {
  const session = new EditorSession();
  backend.openProject.mockResolvedValue(projectWithCues());
  await session.openProject("Interview.kadr");
  backend.applyEdit.mockResolvedValue({ view: projectWithCues(2), outcome: { createdClipIds: [], notices: [] } } as unknown as EditResponse);
  return session;
}

describe("subtitle cues on the timeline", () => {
  it("are selected like clips, and stay selected while they exist", async () => {
    const session = await sessionWithCues();
    session.select(20);
    expect(session.selectedCue?.cue.id).toBe(20);
    expect(session.selectedClip).toBeNull();

    await session.retimeCue(20, "start", -SECOND / 2);
    expect(session.selectedClipId).toBe(20);
  });

  it("move only the edge a finger moved, and nothing when it did not move", async () => {
    const session = await sessionWithCues();
    session.select(20);
    await session.retimeCue(20, "start", -SECOND / 2);
    expect(backend.applyEdit).toHaveBeenCalledWith(
      { type: "setSubtitleCue", clipId: 20, changes: { startTicks: SECOND / 2 } },
      7,
    );
    backend.applyEdit.mockClear();
    await session.retimeCue(20, "start", 0);
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  it("are deleted without closing a gap, where a clip closes it", async () => {
    const session = await sessionWithCues();
    session.select(21);
    await session.deleteSelected();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "removeClips", clipIds: [21] }, 7);
    expect(session.selectedClipId).toBeNull();

    session.select(3);
    await session.deleteSelected();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "removeClips", clipIds: [3], closeGaps: true }, 7);
  });

  it("are cut by Split when selected, only with the playhead inside", async () => {
    const session = await sessionWithCues();
    session.select(20);
    session.playheadTicks = 2 * SECOND;
    expect(session.canSplit).toBe(true);
    backend.applyEdit.mockResolvedValue({
      view: projectWithCues(2),
      outcome: { createdClipIds: [21], notices: [] },
    } as unknown as EditResponse);
    await session.splitAtPlayhead();
    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "splitClips", clipIds: [20], timeTicks: 2 * SECOND }, 7);
    expect(session.selectedClipId).toBe(21);

    session.select(20);
    session.playheadTicks = 5 * SECOND;
    expect(session.canSplit).toBe(false);
    session.select(null);
    expect(session.canSplit).toBe(true);
  });

  it("get new words from the sheet, in the project it was opened in", async () => {
    const session = await sessionWithCues();
    session.select(20);
    session.openCueWords();
    expect(session.cueWords).toEqual({ clipId: 20, openingIdentity: 7, text: "ask not what" });

    await session.saveCueWords("Ask not what");
    expect(backend.applyEdit).toHaveBeenCalledWith(
      { type: "setSubtitleCue", clipId: 20, changes: { text: "Ask not what" } },
      7,
    );
    expect(session.cueWords).toBeNull();
  });

  it("send nothing for unchanged or empty words", async () => {
    const session = await sessionWithCues();
    session.select(20);
    session.openCueWords();
    await session.saveCueWords("ask not what");
    session.openCueWords();
    await session.saveCueWords("   ");
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  it("close the words' sheet when another project opens or the cue goes", async () => {
    const session = await sessionWithCues();
    session.select(20);
    session.openCueWords();
    backend.openProject.mockResolvedValue(projectView(1, 8));
    await session.openProject("Other.kadr");
    expect(session.cueWords).toBeNull();
    expect(session.selectedClipId).toBeNull();
  });
});

describe("the export", () => {
  it("asks for the video or the sound alone, then exports in the format chosen", async () => {
    const session = await sessionWithAProject();
    session.chooseExport();
    expect(session.exportState.phase).toBe("choosing");

    backend.startExport.mockResolvedValue({ filePath: "Exports/Interview.mp3" } as ExportStarted);
    await session.startExport("mp3");
    expect(backend.startExport).toHaveBeenCalledWith(7, "mp3", {}, expect.any(Function));
    expect(session.exportState).toMatchObject({ phase: "running", format: "mp3", filePath: "Exports/Interview.mp3" });
  });

  it("runs from the tap on, so that a second tap starts no other export", async () => {
    const session = await sessionWithAProject();
    const answer = pendingAnswer<ExportStarted>();
    backend.startExport.mockReturnValue(answer.promise);
    const starting = session.startExport("mp4");
    expect(session.exportState).toEqual({ phase: "running", format: "mp4", fraction: 0, filePath: "" });
    await session.startExport("mp4");
    answer.resolve({ filePath: "Exports/Interview.mp4" } as ExportStarted);
    await starting;
    expect(backend.startExport).toHaveBeenCalledTimes(1);
  });

  it("stays finished when it ended before its start was answered", async () => {
    const session = await sessionWithAProject();
    const answer = pendingAnswer<ExportStarted>();
    backend.startExport.mockReturnValue(answer.promise);
    backend.publishExport.mockResolvedValue(null);
    const starting = session.startExport("png");
    await vi.waitFor(() => expect(backend.startExport).toHaveBeenCalled());
    backend.startExport.mock.calls[0]?.[3]({
      type: "finished",
      filePath: "Exports/Interview.png",
      fileSizeInBytes: 1_000,
      elapsedSeconds: 0.1,
      encoderName: "png",
    } as ExportEvent);
    answer.resolve({ filePath: "Exports/Interview.png" } as ExportStarted);
    await starting;
    await vi.waitFor(() => expect(session.exportState.phase).toBe("finished"));
  });

  it("is finished even when the gallery does not take it, and never says that it is not", async () => {
    const session = await sessionWithAProject();
    backend.startExport.mockResolvedValue({ filePath: "Exports/Interview.mp4" } as ExportStarted);
    backend.publishExport.mockRejectedValue({ code: "exportFailed", details: "ENOSPC", fileName: "Interview.mp4" });
    await session.startExport("mp4");
    backend.startExport.mock.calls[0]?.[3]({
      type: "finished",
      filePath: "Exports/Interview.mp4",
      fileSizeInBytes: 1_000,
      elapsedSeconds: 3,
      encoderName: "c2.android.avc.encoder",
    } as ExportEvent);
    await vi.waitFor(() => expect(session.exportState.phase).toBe("finished"));
    expect(session.exportState).toMatchObject({ gallery: null, hasGalleryFailed: true });
    expect(session.failure).toBeNull();
    // The sheet's words take nothing from the error: the export itself did not fail.
    expect(translate("export.galleryFailed")).not.toMatch(/\{\w+\}/);
  });

  it("is cancelled once started when Cancel is tapped while it starts, and not at all when it never did", async () => {
    const session = await sessionWithAProject();
    backend.cancelExport.mockResolvedValue(undefined);
    const answer = pendingAnswer<ExportStarted>();
    backend.startExport.mockReturnValue(answer.promise);
    const starting = session.startExport("mp4");
    const cancelling = session.cancelExport();
    await vi.waitFor(() => expect(backend.startExport).toHaveBeenCalled());
    expect(backend.cancelExport).not.toHaveBeenCalled();
    answer.resolve({ filePath: "Exports/Interview.mp4" } as ExportStarted);
    await Promise.all([starting, cancelling]);
    expect(backend.cancelExport).toHaveBeenCalledTimes(1);

    const second = await sessionWithAProject();
    backend.startExport.mockRejectedValue(new Error("no encoder"));
    const failing = second.startExport("mp4");
    await Promise.all([failing, second.cancelExport()]);
    expect(second.exportState.phase).toBe("failed");
    expect(backend.cancelExport).toHaveBeenCalledTimes(1);
  });
});

describe("music and sounds", () => {
  it("are asked what the exported file owes, with the edits before it and none after", async () => {
    const session = await sessionWithAProject();
    const answer = pendingAnswer<ProjectSoundCredits>();
    backend.projectSoundCredits.mockReturnValueOnce(answer.promise);
    backend.startExport.mockResolvedValue({ filePath: "Exports/Interview.mp4" } as ExportStarted);
    const starting = session.startExport("mp4");
    const editing = session.edit({ type: "setAllTracksMuted", isMuted: true });
    await vi.waitFor(() => expect(backend.projectSoundCredits).toHaveBeenCalledWith(7));
    expect(backend.applyEdit).not.toHaveBeenCalled();
    answer.resolve({ text: "Epic Unease, Kevin MacLeod", soundCount: 1 });
    await Promise.all([starting, editing]);
    expect(session.exportCredits.text).toBe("Epic Unease, Kevin MacLeod");
  });

  it("are forgotten with the project", async () => {
    const session = await sessionWithAProject();
    session.soundFinder.open();
    expect(session.soundFinder.isOpen).toBe(true);
    await session.closeProject();
    expect(session.soundFinder.isOpen).toBe(false);
    session.soundFinder.open();
    expect(session.soundFinder.isOpen).toBe(false);
  });
});

describe("changes counted from what a clip shows", () => {
  /** The project whose clip is turned by `rotation`, mirrored or not. */
  function viewWithPicture(revision: number, rotation: number, isFlippedHorizontally: boolean): ProjectView {
    const view = projectView(revision);
    const clip = view.tracks[0]?.clips[0];
    if (clip) {
      Object.assign(clip, {
        hasPicture: true,
        positionX: { value: 0, keyframes: [] },
        positionY: { value: 0, keyframes: [] },
        scale: { value: 1, keyframes: [] },
        rotation: { value: rotation, keyframes: [] },
        isFlippedHorizontally,
        isFlippedVertically: false,
        speedCurve: null,
      });
    }
    return view;
  }

  async function sessionOnAPicture() {
    const session = new EditorSession();
    backend.openProject.mockResolvedValue(viewWithPicture(1, 0, false));
    await session.openProject("Interview.kadr");
    session.select(3);
    session.picture.open("frame");
    return session;
  }

  const answered = (view: ProjectView) => ({ view, outcome: { createdClipIds: [], notices: [] } }) as unknown as EditResponse;
  /** The requests sent, in order. */
  const sent = () => backend.applyEdit.mock.calls.map(([request]) => request);

  it("turn the picture twice for two quick taps on Turn", async () => {
    const session = await sessionOnAPicture();
    const first = pendingAnswer<EditResponse>();
    backend.applyEdit.mockReturnValueOnce(first.promise).mockResolvedValueOnce(answered(viewWithPicture(3, 180, false)));
    const turns = Promise.all([session.picture.turnQuarter(), session.picture.turnQuarter()]);
    await vi.waitFor(() => expect(backend.applyEdit).toHaveBeenCalledTimes(1));
    first.resolve(answered(viewWithPicture(2, 90, false)));
    await turns;
    expect(sent()).toMatchObject([
      { type: "setClipValues", clipId: 3, changes: [{ value: "rotation", amount: 90 }] },
      { type: "setClipValues", clipId: 3, changes: [{ value: "rotation", amount: -180 }] },
    ]);
  });

  it("mirror the picture and back for two quick taps on Mirror", async () => {
    const session = await sessionOnAPicture();
    const first = pendingAnswer<EditResponse>();
    backend.applyEdit.mockReturnValueOnce(first.promise).mockResolvedValueOnce(answered(viewWithPicture(3, 0, false)));
    const mirrors = Promise.all([session.picture.mirror("horizontally"), session.picture.mirror("horizontally")]);
    await vi.waitFor(() => expect(backend.applyEdit).toHaveBeenCalledTimes(1));
    first.resolve(answered(viewWithPicture(2, 0, true)));
    await mirrors;
    expect(sent()).toEqual([
      { type: "setClipFlip", clipId: 3, horizontally: true },
      { type: "setClipFlip", clipId: 3, horizontally: false },
    ]);
  });

  it("send nothing once another project is open", async () => {
    const session = await sessionOnAPicture();
    const requestFor = vi.fn(() => null);
    backend.openProject.mockResolvedValue(projectView(1, 8));
    await session.openProject("Other.kadr");
    expect(await session.editInTurn(requestFor, 7)).toEqual([]);
    expect(requestFor).not.toHaveBeenCalled();
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  it("leave the speed of a clip that follows no curve when None is tapped", async () => {
    const session = await sessionOnAPicture();
    session.settings.open("speed", 3);
    await session.settings.setSpeedCurve(null);
    expect(backend.applyEdit).not.toHaveBeenCalled();

    // None right after a curve takes that curve away, though the view did not show it yet.
    const withCurve = viewWithPicture(2, 0, false);
    const clip = withCurve.tracks[0]?.clips[0];
    if (clip) {
      clip.speedCurve = { points: [] } as unknown as typeof clip.speedCurve;
    }
    const curve = pendingAnswer<EditResponse>();
    backend.applyEdit.mockReturnValueOnce(curve.promise).mockResolvedValueOnce(answered(viewWithPicture(3, 0, false)));
    const changes = Promise.all([session.settings.setSpeedCurve("hero"), session.settings.setSpeedCurve(null)]);
    await vi.waitFor(() => expect(backend.applyEdit).toHaveBeenCalledTimes(1));
    curve.resolve(answered(withCurve));
    await changes;
    expect(sent()).toEqual([
      { type: "setClipSpeedCurve", clipId: 3, preset: "hero", movesLaterClips: true },
      { type: "setClipSpeedCurve", clipId: 3, movesLaterClips: true },
    ]);
  });
});

describe("a file chosen for a change", () => {
  const answered = (revision: number) =>
    ({ view: projectView(revision), outcome: { createdClipIds: [], notices: [] } }) as unknown as EditResponse;

  it("does not hold back the other edits while it is chosen and copied", async () => {
    const session = await sessionWithAProject();
    const picked = pendingAnswer<string | null>();
    backend.pickMedia.mockReturnValue(picked.promise);
    backend.replaceClipVideo.mockResolvedValue(answered(3));
    backend.applyEdit.mockResolvedValue(answered(2));
    session.clipMenu.open(3);
    const replacing = session.clipMenu.replace();
    expect(session.isBusy).toBe(true);
    await session.edit({ type: "removeBeats", clipId: 3 });
    expect(session.view?.revision).toBe(2);
    expect(backend.replaceClipVideo).not.toHaveBeenCalled();

    picked.resolve("VID_2.mp4");
    await replacing;
    expect(backend.replaceClipVideo).toHaveBeenCalledWith(3, "VID_2.mp4", 7);
    expect(session.view?.revision).toBe(3);
    expect(session.isBusy).toBe(false);
  });

  it("changes nothing once its project was left, and says the file was not added", async () => {
    const session = await sessionWithAProject();
    backend.closeProject.mockResolvedValue(undefined);
    const picked = pendingAnswer<string | null>();
    backend.pickMedia.mockReturnValue(picked.promise);
    session.clipMenu.open(3);
    const replacing = session.clipMenu.replace();
    await session.closeProject();
    picked.resolve("VID_2.mp4");
    await replacing;
    expect(backend.replaceClipVideo).not.toHaveBeenCalled();
    expect(session.view).toBeNull();
    expect(session.notice).toContain("Interview");
  });

  it("says that a look or an .srt file was not added when its copy stopped with the project left", async () => {
    // What the back end answers once the copy was stopped.
    const stopped = { code: "superseded", details: "the copy was stopped", fileName: null };
    backend.closeProject.mockResolvedValue(undefined);
    const words = translate("home.oneFileNotAdded", { name: "Interview" });
    const leaveWhileCopying = async (
      picker: typeof backend.pickLookFile | typeof backend.pickMedia,
      choose: (session: InstanceType<typeof EditorSession>) => Promise<void>,
    ) => {
      const session = new EditorSession();
      const opened = projectView();
      Object.assign(opened.tracks[0]?.clips[0] ?? {}, { hasPicture: true });
      backend.openProject.mockResolvedValue(opened);
      await session.openProject("Interview.kadr");
      session.select(3);
      session.picture.open("color");
      const picked = pendingAnswer<string | null>();
      picker.mockReturnValueOnce(picked.promise);
      const choosing = choose(session);
      await session.closeProject();
      picked.reject(stopped);
      await choosing;
      expect(session.view).toBeNull();
      expect(session.notice).toBe(words);
      expect(session.failure).toBeNull();
    };
    await leaveWhileCopying(backend.pickLookFile, (session) => session.picture.chooseLook());
    await leaveWhileCopying(backend.pickMedia, (session) => session.subtitleTools.importFile());
    expect(backend.pickMedia).toHaveBeenCalledWith("subtitles");
    expect(backend.chooseClipLutFile).not.toHaveBeenCalled();
    expect(backend.importSubtitleFile).not.toHaveBeenCalled();
  });

  it("gives a clip its look in its turn, without holding back the other edits during the picker", async () => {
    const session = new EditorSession();
    const opened = projectView();
    Object.assign(opened.tracks[0]?.clips[0] ?? {}, { hasPicture: true });
    backend.openProject.mockResolvedValue(opened);
    await session.openProject("Interview.kadr");
    session.select(3);
    session.picture.open("color");
    const picker = pendingAnswer<string | null>();
    backend.pickLookFile.mockReturnValue(picker.promise);
    backend.applyEdit.mockResolvedValueOnce(answered(2));
    const choosing = session.picture.chooseLook();
    await session.edit({ type: "removeBeats", clipId: 3 });
    expect(session.view?.revision).toBe(2);

    // An edit under way when the file is there: the look waits for its answer.
    const edit = pendingAnswer<EditResponse>();
    backend.applyEdit.mockReturnValueOnce(edit.promise);
    const editing = session.edit({ type: "removeBeats", clipId: 3 });
    backend.chooseClipLutFile.mockResolvedValueOnce(answered(4));
    picker.resolve("Warm.cube");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(backend.chooseClipLutFile).not.toHaveBeenCalled();
    edit.resolve(answered(3));
    await Promise.all([editing, choosing]);
    expect(backend.chooseClipLutFile).toHaveBeenCalledWith(3, "Warm.cube", 7);
    expect(session.view?.revision).toBe(4);
    expect(session.notice).toBe(translate("picture.lookAdded"));
  });

  it("says why a look was refused, and not that it was added", async () => {
    const session = new EditorSession();
    const opened = projectView();
    Object.assign(opened.tracks[0]?.clips[0] ?? {}, { hasPicture: true });
    backend.openProject.mockResolvedValue(opened);
    await session.openProject("Interview.kadr");
    session.select(3);
    session.picture.open("color");
    backend.pickLookFile.mockResolvedValue("Warm.cube");
    backend.chooseClipLutFile.mockRejectedValue({ code: "editRefused", details: "clip 3 does not exist" });
    await session.picture.chooseLook();
    expect(session.failure).not.toBeNull();
    expect(session.notice).toBeNull();
  });
});

describe("playing a stretch", () => {
  const SECOND = 705_600_000;
  const FRAME = SECOND / 30;

  /** A 2 × 2 frame, as the back end answers one. */
  function timedFrame(): ArrayBuffer {
    const bytes = new Uint8Array(ENGINE_TIMINGS_LENGTH + 8 + 4 + 1 + 1);
    const view = new DataView(bytes.buffer);
    view.setUint32(ENGINE_TIMINGS_LENGTH, 2, true);
    view.setUint32(ENGINE_TIMINGS_LENGTH + 4, 2, true);
    return bytes.buffer;
  }

  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal("requestAnimationFrame", (callback: (now: number) => void) =>
      setTimeout(() => callback(performance.now()), 16),
    );
    preview.fetchTimedPreviewFrame.mockImplementation(async () => timedFrame());
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    preview.fetchTimedPreviewFrame.mockImplementation(() => new Promise(() => undefined));
  });

  it("plays from its start to its end, not to the project's", async () => {
    const session = await sessionWithAProject();
    session.seek(8 * SECOND);
    await vi.runAllTimersAsync();
    preview.fetchTimedPreviewFrame.mockClear();

    const playing = session.playStretch(2 * SECOND + FRAME / 2, 3 * SECOND);
    // It starts on a frame, the one its start falls in.
    expect(session.playheadTicks).toBe(2 * SECOND);
    expect(session.isPlaying).toBe(true);
    await vi.runAllTimersAsync();
    expect(await playing).toBe(true);
    expect(session.isPlaying).toBe(false);
    expect(session.playheadTicks).toBe(3 * SECOND - FRAME);
    const asked = preview.fetchTimedPreviewFrame.mock.calls.map(([ticks]) => ticks);
    expect(Math.min(...asked)).toBe(2 * SECOND);
    expect(Math.max(...asked)).toBe(3 * SECOND - FRAME);
  });

  describe("with a sound output", () => {
    /** The page's sound output: its clock moves while it runs. */
    let output: { state: AudioContextState } | null;

    beforeEach(() => {
      output = null;
      backend.getTimelineSound.mockImplementation(async (_firstSample, sampleCount) => new Float32Array(sampleCount * 2));
      vi.stubGlobal(
        "AudioContext",
        class {
          state: AudioContextState = "suspended";
          readonly sampleRate = 48_000;
          readonly destination = {};
          constructor() {
            output = this;
          }
          get currentTime() {
            return this.state === "running" ? performance.now() / 1_000 : 0;
          }
          async resume() {
            this.state = "running";
          }
          async suspend() {
            this.state = "suspended";
          }
          createBuffer() {
            return { copyToChannel() {} };
          }
          createBufferSource() {
            return { buffer: null, connect() {}, start() {}, stop() {}, addEventListener() {} };
          }
        },
      );
    });

    /** A session that has played for a second, then paused. */
    async function pausedSession() {
      const session = await sessionWithAProject();
      void session.play();
      await vi.advanceTimersByTimeAsync(1_000);
      expect(session.playheadTicks).toBeGreaterThan(0);
      session.pause();
      return session;
    }

    it("lets it rest 15 seconds after the pause, even when the timeline is touched meanwhile", async () => {
      const session = await pausedSession();
      await vi.advanceTimersByTimeAsync(5_000);
      session.seek(4 * SECOND);
      await vi.advanceTimersByTimeAsync(5_000);
      session.seek(6 * SECOND);
      expect(output?.state).toBe("running");

      await vi.advanceTimersByTimeAsync(5_000);

      expect(output?.state).toBe("suspended");
    });

    it("lets it rest at once when the app is hidden", async () => {
      const session = await pausedSession();
      expect(output?.state).toBe("running");

      session.pauseAndRest();

      expect(output?.state).toBe("suspended");
    });
  });

  it("says nothing of a frame that failed among others", async () => {
    const session = await sessionWithAProject();
    let isFirst = true;
    preview.fetchTimedPreviewFrame.mockImplementation(async (ticks) => {
      if (ticks > 2 * SECOND && isFirst) {
        isFirst = false;
        throw { code: "previewFailed", details: "could not decode /storage/emulated/0/a.mp4" };
      }
      return timedFrame();
    });
    const playing = session.playStretch(2 * SECOND, 3 * SECOND);
    await vi.runAllTimersAsync();
    expect(await playing).toBe(true);
    expect(isFirst).toBe(false);
    expect(session.failure).toBeNull();
  });

  it("says in plain words that the last frames could not be shown, until one is", async () => {
    const session = await sessionWithAProject();
    session.previewArea = { cssWidth: 400, cssHeight: 500, devicePixelRatio: 1 };
    await vi.runAllTimersAsync();
    preview.fetchTimedPreviewFrame.mockImplementation(async (ticks) => {
      if (ticks > 2.5 * SECOND) {
        throw { code: "previewFailed", details: "could not decode /storage/emulated/0/a.mp4" };
      }
      return timedFrame();
    });
    const playing = session.playStretch(2 * SECOND, 3 * SECOND);
    await vi.runAllTimersAsync();
    expect(await playing).toBe(true);
    expect(session.failure).toBe(translateErrorCode("previewFailed"));

    session.seek(2 * SECOND);
    await vi.runAllTimersAsync();
    expect(session.failure).toBeNull();
  });

  it("answers that it did not get to its end when paused", async () => {
    const session = await sessionWithAProject();
    const playing = session.playStretch(2 * SECOND, 6 * SECOND);
    await vi.advanceTimersByTimeAsync(1_000);
    session.pause();
    await vi.runAllTimersAsync();
    expect(await playing).toBe(false);
    expect(session.playheadTicks).toBeGreaterThan(2 * SECOND);
    expect(session.playheadTicks).toBeLessThan(6 * SECOND - FRAME);
  });

  it("does nothing without a project", async () => {
    const session = new EditorSession();
    expect(await session.playStretch(0, SECOND)).toBe(false);
    expect(preview.fetchTimedPreviewFrame).not.toHaveBeenCalled();
  });
});

const SECOND_IN_TICKS = 705_600_000;

/** A blur of the video clip, unsure from 2 s to 3 s. */
function trackedBlur(effectId = 20): TrackedBlurView {
  return {
    effectId,
    isEnabled: true,
    settings: { style: "blur", strength: 30, maskColor: "#000000", shape: "ellipse", marginInPercent: 10 },
    correctionCount: 0,
    unsureRanges: [
      { startTicks: 2 * SECOND_IN_TICKS, endTicks: 3 * SECOND_IN_TICKS, confidence: "uncertain", framesNeverAnalysed: "none" },
    ],
    handPlacedBoxes: [],
    offRanges: [],
  };
}

/** The project's view with its video clip's blurs, at `revision`. */
function viewWithBlurs(blurs: TrackedBlurView[], revision = 1, openingIdentity = 7): ProjectView {
  const view = projectView(revision, openingIdentity);
  const clip = view.tracks[0]?.clips[0];
  if (clip) {
    clip.trackedBlurs = blurs;
  }
  return view;
}

/** The video clip at the playhead: 1920 × 1080 shown at its size, a blur box on it. */
const OVERLAY: ClipOverlay = {
  clipId: 3,
  sourceWidth: 1920,
  sourceHeight: 1080,
  sourceTimeTicks: 0,
  sourceToCanvas: [1, 0, 0, 1, 0, 0],
  visibleSource: [0, 0, 1920, 1080],
  restingBounds: [0, 0, 1920, 1080],
  minimumRegionSide: 16,
  blurBoxes: [
    {
      effectId: 20,
      isEnabled: true,
      shape: "ellipse",
      region: { left: 300, top: 200, width: 120, height: 160 },
      hiddenArea: { left: 288, top: 184, width: 144, height: 192 },
      confidence: "confident",
      isHandPlaced: false,
      isHidingHere: true,
    },
  ],
};

async function sessionWithBlurs(blurs: TrackedBlurView[]) {
  const session = new EditorSession();
  backend.openProject.mockResolvedValue(viewWithBlurs(blurs));
  await session.openProject("Interview.kadr");
  return session;
}

describe("the blur tool", () => {
  beforeEach(() => {
    backend.getClipOverlay.mockResolvedValue(OVERLAY);
    backend.cancelRegionTracking.mockResolvedValue(undefined);
  });

  it("goes straight to drawing on a clip without blur, and follows the box drawn as one new blur", async () => {
    const session = await sessionWithBlurs([]);
    session.blur.open(3);
    expect(session.blur.state).toEqual({ phase: "drawing", correctedEffectId: null });
    await vi.waitFor(() => expect(session.blur.overlay).toEqual(OVERLAY));

    session.blur.setRegion({ left: 10, top: 10, width: 12, height: 40 });
    expect(session.blur.isReadyToFollow).toBe(false);
    const region = { left: 500, top: 300, width: 200, height: 240 };
    session.blur.setRegion(region);
    session.blur.shape = "rectangle";
    let send: (event: TrackingEvent) => void = () => undefined;
    backend.startRegionTracking.mockImplementation(async (...arguments_) => {
      send = arguments_[6];
      return { clipId: 3 };
    });
    await session.blur.follow();
    expect(backend.startRegionTracking).toHaveBeenCalledWith(3, 0, region, "rectangle", null, 7, expect.any(Function));
    expect(session.blur.state.phase).toBe("tracking");

    send({ type: "progress", analysedFrameCount: 30, totalFrameCount: 300, elapsedSeconds: 1 });
    expect(session.blur.state).toMatchObject({ analysedFrameCount: 30, totalFrameCount: 300 });
    send({
      type: "finished",
      view: viewWithBlurs([trackedBlur()], 2),
      clipId: 3,
      effectId: 20,
      isCorrection: false,
      uncertainRangeCount: 1,
      lostRangeCount: 0,
    });
    expect(session.blur.state.phase).toBe("sheet");
    expect(session.blur.blurs).toHaveLength(1);
    expect(session.notice).toContain("1");
  });

  it("ignores what the analysis of a project left still sends", async () => {
    const session = await sessionWithBlurs([]);
    session.blur.open(3);
    await vi.waitFor(() => expect(session.blur.overlay).not.toBeNull());
    session.blur.setRegion({ left: 500, top: 300, width: 200, height: 240 });
    let send: (event: TrackingEvent) => void = () => undefined;
    backend.startRegionTracking.mockImplementation(async (...arguments_) => {
      send = arguments_[6];
      return { clipId: 3 };
    });
    await session.blur.follow();

    backend.openProject.mockResolvedValue(viewWithBlurs([], 1, 8));
    await session.openProject("Other.kadr");
    send({
      type: "finished",
      view: viewWithBlurs([trackedBlur()], 2),
      clipId: 3,
      effectId: 20,
      isCorrection: false,
      uncertainRangeCount: 0,
      lostRangeCount: 0,
    });
    expect(session.blur.state.phase).toBe("closed");
    expect(session.view?.openingIdentity).toBe(8);
    expect(session.view?.tracks[0]?.clips[0]?.trackedBlurs).toEqual([]);
  });

  it("sends only the setting changed, for the clip and the project it was opened on", async () => {
    const session = await sessionWithBlurs([trackedBlur()]);
    backend.applyEdit.mockResolvedValue({ view: viewWithBlurs([trackedBlur()], 2), outcome: { createdClipIds: [] } } as unknown as EditResponse);
    session.blur.open(3);
    expect(session.blur.state.phase).toBe("sheet");
    const blur = session.blur.blurs[0] as TrackedBlurView;

    await session.blur.setStyle(blur, "blur");
    await session.blur.setStrength(blur, 30);
    expect(backend.applyEdit).not.toHaveBeenCalled();

    await session.blur.setStyle(blur, "pixels");
    expect(backend.applyEdit).toHaveBeenLastCalledWith(
      { type: "setBlurSettings", clipId: 3, effectId: 20, changes: { style: "pixels", strength: 24 } },
      7,
    );
    await session.blur.setStrength(blur, 9999);
    expect(backend.applyEdit).toHaveBeenLastCalledWith(
      { type: "setBlurSettings", clipId: 3, effectId: 20, changes: { strength: 500 } },
      7,
    );
    await session.blur.setEnabled(20, false);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "setBlurEnabled", clipId: 3, effectId: 20, isEnabled: false }, 7);
  });

  it("corrects a blur from its box at the playhead, followed again or kept on that frame", async () => {
    const session = await sessionWithBlurs([trackedBlur()]);
    session.blur.open(3);
    await session.blur.startDrawing(20);
    expect(session.blur.region).toEqual({ left: 300, top: 200, width: 120, height: 160 });
    backend.startRegionTracking.mockResolvedValue({ clipId: 3 });
    await session.blur.follow();
    expect(backend.startRegionTracking).toHaveBeenCalledWith(3, 0, OVERLAY.blurBoxes[0]?.region, "ellipse", 20, 7, expect.any(Function));

    await session.blur.stop();
    expect(backend.cancelRegionTracking).toHaveBeenCalled();
  });

  it("goes to the next moment to check, round to the first", async () => {
    const session = await sessionWithBlurs([trackedBlur()]);
    session.blur.open(3);
    session.blur.lookAtNextMomentToCheck();
    expect(session.playheadTicks).toBe(2.5 * SECOND_IN_TICKS);
    session.blur.lookAtNextMomentToCheck();
    expect(session.playheadTicks).toBe(2.5 * SECOND_IN_TICKS);
  });
});

/**
 * The project with two clips on its main track (3 from 0 to 4 s, 4 from 4 s
 * to 10 s) and a sound lane holding music 30 from 1 s to 5 s.
 */
function projectWithMusic(revision = 1, openingIdentity = 7): ProjectView {
  const view = projectView(revision, openingIdentity);
  const [main] = view.tracks;
  const soundTrack = {
    id: 5,
    kind: "audio",
    name: "Audio",
    isMuted: false,
    hasSound: true,
    isHidden: false,
    subtitleStyle: null,
    clips: [{ id: 30, trackId: 5, kind: "audio", name: "song.mp3", startTicks: SECOND, durationTicks: 4 * SECOND }],
  };
  return {
    ...view,
    tracks: [
      {
        ...main,
        clips: [
          { id: 3, trackId: 1, kind: "video", startTicks: 0, durationTicks: 4 * SECOND },
          { id: 4, trackId: 1, kind: "video", startTicks: 4 * SECOND, durationTicks: 6 * SECOND },
        ],
      },
      soundTrack,
    ],
  } as unknown as ProjectView;
}

async function sessionWithMusic() {
  const session = new EditorSession();
  backend.openProject.mockResolvedValue(projectWithMusic());
  await session.openProject("Interview.kadr");
  const answer = { view: projectWithMusic(2), outcome: { createdClipIds: [40], notices: [] } } as unknown as EditResponse;
  backend.applyEdit.mockResolvedValue(answer);
  backend.addMediaFiles.mockResolvedValue({ ...answer, leftOut: [] });
  return session;
}

describe("adding media and music", () => {
  it("inserts a chosen video or photo at the cut nearest the playhead, and selects it", async () => {
    const session = await sessionWithMusic();
    session.seek(3 * SECOND);
    backend.pickSeveral.mockResolvedValue({ names: ["IMG_1.jpg"], failedCount: 0, noSpaceCount: 0 });
    await session.addMedia();
    expect(backend.addMediaFiles).toHaveBeenCalledWith(["IMG_1.jpg"], { kind: "insertedBefore", clipId: 4 }, 7);
    expect(session.selectedClipId).toBe(40);
    expect(session.notice).toBeNull();
  });

  it("adds several files at once, says how far their copies are, and which ones are missing", async () => {
    const session = await sessionWithMusic();
    session.select(3);
    const seen: unknown[] = [];
    backend.pickSeveral.mockImplementation((onProgress) => {
      onProgress({ copied: 1, total: 3 });
      seen.push({ ...session.loading });
      return Promise.resolve({ names: ["a.mp4", "b.mp4"], failedCount: 1, noSpaceCount: 0 });
    });
    const answer = await backend.addMediaFiles([], { kind: "atEndOfFirstTrack" }, 7);
    backend.addMediaFiles.mockResolvedValue({
      ...answer,
      outcome: { ...answer.outcome, createdClipIds: [40, 41] },
      leftOut: ["b.mp4"],
    });
    await session.addMedia();
    expect(seen).toEqual([{ what: "files", copied: 1, total: 3 }]);
    expect(backend.addMediaFiles).toHaveBeenLastCalledWith(["a.mp4", "b.mp4"], { kind: "insertedBefore", clipId: 3 }, 7);
    expect(session.loading).toBeNull();
    expect(session.selectedClipId).toBeNull();
    expect(session.notice).toContain("2");
  });

  it("starts a project from the files chosen, in their order, the editor shown while they are copied", async () => {
    const session = new EditorSession();
    const seen: unknown[] = [];
    backend.pickSeveral.mockImplementation((onProgress) => {
      onProgress({ copied: 0, total: 2 });
      seen.push({ ...session.loading });
      return Promise.resolve({ names: ["b.mp4", "a.mp4"], failedCount: 0, noSpaceCount: 0 });
    });
    backend.createProject.mockResolvedValue({ view: projectWithMusic(), leftOut: [] });
    expect(await session.pickAndCreateProject()).toBe(true);
    expect(seen).toEqual([{ what: "project", copied: 0, total: 2 }]);
    expect(backend.createProject).toHaveBeenCalledWith(["b.mp4", "a.mp4"]);
    expect(session.view?.openingIdentity).toBe(7);
    expect(session.loading).toBeNull();
  });

  it("says which files found no space on the phone apart from those it cannot read", async () => {
    const session = new EditorSession();
    backend.pickSeveral.mockResolvedValue({ names: ["a.mp4", "b.mp4"], failedCount: 3, noSpaceCount: 2 });
    backend.createProject.mockResolvedValue({ view: projectWithMusic(), leftOut: ["b.mp4"] });
    await session.pickAndCreateProject();
    const unreadable = translate("editor.filesLeftOut", { count: 2 });
    expect(session.notice).toBe(`${unreadable} ${translate("editor.filesWithoutSpace", { count: 2 })}`);

    backend.pickSeveral.mockResolvedValue({ names: ["c.mp4"], failedCount: 1, noSpaceCount: 1 });
    backend.addMediaFiles.mockResolvedValue({
      view: projectWithMusic(2),
      outcome: { createdClipIds: [40], notices: [] },
      leftOut: [],
    } as unknown as MediaAdded);
    await session.addMedia();
    expect(session.notice).toBe(translate("editor.oneFileWithoutSpace"));

    // None at all could be copied.
    backend.pickSeveral.mockRejectedValue({ code: "storageFull", details: "ENOSPC", fileName: null });
    await session.addMedia();
    expect(session.failure).toBe(translateErrorCode("storageFull"));
    expect(session.failure).not.toBeNull();
  });

  it("goes back to the projects when a project cannot be started", async () => {
    const session = new EditorSession();
    backend.pickSeveral.mockResolvedValue({ names: ["a.mp4"], failedCount: 0, noSpaceCount: 0 });
    backend.createProject.mockRejectedValue(new Error("no space left"));
    expect(await session.pickAndCreateProject()).toBe(false);
    expect(session.view).toBeNull();
    expect(session.loading).toBeNull();
    expect(session.failure).not.toBeNull();
  });

  it("adds files where the playhead was at the tap, wherever it is once they are copied", async () => {
    const session = await sessionWithMusic();
    const chosen = pendingAnswer<PickedFiles>();
    backend.pickSeveral.mockReturnValue(chosen.promise);
    session.seek(9.9 * SECOND);
    const adding = session.addMedia();
    session.seek(0);
    chosen.resolve({ names: ["IMG_1.jpg"], failedCount: 0, noSpaceCount: 0 });
    await adding;
    expect(backend.addMediaFiles).toHaveBeenLastCalledWith(["IMG_1.jpg"], { kind: "insertedBefore", clipId: null }, 7);

    const music = pendingAnswer<string | null>();
    backend.pickMedia.mockReturnValue(music.promise);
    session.seek(9 * SECOND);
    const addingMusic = session.addMusic();
    session.seek(0);
    music.resolve("song.mp3");
    await addingMusic;
    expect(backend.addMediaFiles.mock.calls.at(-1)?.[1]).toMatchObject({ kind: "at", startTicks: 9 * SECOND });
  });

  it("leaves the selection to the sheet open on it when the files come", async () => {
    const session = await sessionWithMusic();
    const chosen = pendingAnswer<PickedFiles>();
    backend.pickSeveral.mockReturnValue(chosen.promise);
    session.select(3);
    const adding = session.addMedia();
    session.settings.open("speed", 3);
    expect(session.settings.sheet).toBe("speed");
    chosen.resolve({ names: ["IMG_1.jpg"], failedCount: 0, noSpaceCount: 0 });
    await adding;
    expect(session.selectedClipId).toBe(3);
  });

  it("starts chosen music at the playhead, on a new lane when the one there is taken", async () => {
    const session = await sessionWithMusic();
    session.seek(2 * SECOND);
    backend.pickMedia.mockResolvedValue("song.mp3");
    await session.addMusic();
    expect(backend.pickMedia).toHaveBeenCalledWith("sound");
    expect(backend.addMediaFiles).toHaveBeenCalledWith(["song.mp3"], { kind: "at", trackId: null, startTicks: 2 * SECOND }, 7);
  });

  it("adds nothing when the picker is closed", async () => {
    const session = await sessionWithMusic();
    backend.addMediaFiles.mockClear();
    backend.pickSeveral.mockResolvedValue({ names: [], failedCount: 0, noSpaceCount: 0 });
    backend.pickMedia.mockResolvedValue(null);
    await session.addMedia();
    await session.addMusic();
    expect(backend.addMediaFiles).not.toHaveBeenCalled();
    expect(session.failure).toBeNull();
  });

  it("moves, trims, cuts and deletes a sound without touching the rest of its lane", async () => {
    const session = await sessionWithMusic();
    session.select(30);
    expect(session.selectedAudioClip?.clip.id).toBe(30);
    expect(session.selectedClip).toBeNull();
    await session.moveAudioClip(30, 2 * SECOND);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "moveClip", clipId: 30, trackId: 5, startTicks: 2 * SECOND }, 7);
    await session.trimAudioClip(30, "end", { startTicks: SECOND, endTicks: 3 * SECOND });
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "trimClip", clipId: 30, edge: "end", timeTicks: 3 * SECOND }, 7);

    session.select(30);
    session.seek(2 * SECOND);
    expect(session.canSplit).toBe(true);
    await session.splitAtPlayhead();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "splitClips", clipIds: [30], timeTicks: 2 * SECOND }, 7);

    session.select(30);
    await session.deleteSelected();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "removeClips", clipIds: [30], closeGaps: false }, 7);
  });

  it("reorders the main track in one step", async () => {
    const session = await sessionWithMusic();
    await session.reorderClip(4, 0);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "moveClipInTrackOrder", clipId: 4, newPlace: 0 }, 7);
    expect(session.selectedClipId).toBe(4);
    backend.applyEdit.mockClear();
    await session.reorderClip(3, 0);
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  /** Has the project say which of its two tracks with sound are muted, as the back end answers. */
  function withMuted(view: ProjectView, main: boolean, music: boolean): ProjectView {
    return { ...view, tracks: view.tracks.map((track) => ({ ...track, isMuted: track.kind === "audio" ? music : main })) };
  }

  it("silences the videos and leaves the music playing, then turns their sound back on", async () => {
    const session = await sessionWithMusic();
    expect(session.videosSound).toBe("playing");
    backend.applyEdit.mockResolvedValue({
      view: withMuted(projectWithMusic(2), true, false),
      outcome: { createdClipIds: [], notices: [] },
    } as unknown as EditResponse);
    await session.toggleVideosSound();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "setTrackMuted", trackId: 1, isMuted: true }, 7);
    expect(session.videosSound).toBe("silenced");
    await session.toggleVideosSound();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "setTrackMuted", trackId: 1, isMuted: false }, 7);
  });

  it("brings every sound back in a project whose every sound was silenced", async () => {
    const session = await sessionWithMusic();
    backend.openProject.mockResolvedValue(withMuted(projectWithMusic(1, 8), true, true));
    await session.openProject("Older.kadr");
    expect(session.videosSound).toBe("silenced");
    await session.toggleVideosSound();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "setAllTracksMuted", isMuted: false }, 8);
  });

  it("brings back a music silenced before, under photos or beside a sound added since", async () => {
    const session = await sessionWithMusic();
    const silenced = withMuted(projectWithMusic(1, 8), false, true);
    const photos = silenced.tracks.map((track) => ({ ...track, hasSound: track.kind === "audio" }));
    const addedSince = { ...projectWithMusic().tracks[1], id: 6, clips: [] } as unknown as ProjectView["tracks"][number];
    for (const tracks of [photos, [...withMuted(silenced, true, true).tracks, addedSince]]) {
      backend.openProject.mockResolvedValue({ ...silenced, tracks });
      await session.openProject("Older.kadr");
      expect(session.videosSound).toBe("silenced");
      await session.toggleVideosSound();
      expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "setAllTracksMuted", isMuted: false }, 8);
    }
  });

  it("shows no speaker when the main track has no sound", async () => {
    const session = await sessionWithMusic();
    const view = projectWithMusic(1, 8);
    const silentMain = view.tracks.map((track) => ({ ...track, hasSound: track.kind === "audio" }));
    backend.openProject.mockResolvedValue({ ...view, tracks: silentMain });
    await session.openProject("Photos.kadr");
    expect(session.videosSound).toBeNull();
  });
});

describe("a clip held by a finger when added files come", () => {
  /**
   * Runs `lift` once files asked before have been added, with clip `heldId`
   * selected and held meanwhile, the project then being `after`; answers what
   * was sent.
   */
  async function liftedAfterImport(
    session: Awaited<ReturnType<typeof sessionWithMusic>>,
    heldId: number,
    after: ProjectView,
    lift: () => Promise<void>,
  ) {
    const added = pendingAnswer<MediaAdded>();
    backend.pickSeveral.mockResolvedValue({ names: ["long.mp4"], failedCount: 0, noSpaceCount: 0 });
    backend.addMediaFiles.mockReturnValue(added.promise);
    session.select(heldId);
    const adding = session.addMedia();
    session.heldClipId = heldId;
    added.resolve({ view: after, outcome: { createdClipIds: [4], notices: [] }, leftOut: [] } as unknown as MediaAdded);
    await adding;
    expect(session.selectedClipId).toBe(heldId);
    session.heldClipId = null;
    // Even when the selection was taken since.
    session.select(4);
    await lift();
    return backend.applyEdit.mock.calls.map(([request]) => request);
  }

  it("is the one trimmed on the main track", async () => {
    const session = await sessionWithMusic();
    const sent = await liftedAfterImport(session, 3, projectWithMusic(2), () => session.trimClip(3, "end", 2 * SECOND));
    expect(sent).toEqual([{ type: "rippleTrimClip", clipId: 3, edge: "end", durationTicks: 2 * SECOND }]);
  });

  it("is the sound moved", async () => {
    const session = await sessionWithMusic();
    const sent = await liftedAfterImport(session, 30, projectWithMusic(2), () => session.moveAudioClip(30, 2 * SECOND));
    expect(sent).toEqual([{ type: "moveClip", clipId: 30, trackId: 5, startTicks: 2 * SECOND }]);
  });

  it("is the sound trimmed", async () => {
    const session = await sessionWithMusic();
    const times = { startTicks: SECOND, endTicks: 3 * SECOND };
    const sent = await liftedAfterImport(session, 30, projectWithMusic(2), () => session.trimAudioClip(30, "end", times));
    expect(sent).toEqual([{ type: "trimClip", clipId: 30, edge: "end", timeTicks: 3 * SECOND }]);
  });

  /** The project with cues whose main track and cues moved by five seconds: a video was added before them. */
  function cuesAfterAnInsertion(): ProjectView {
    const view = projectWithCues(2);
    view.durationTicks += 5 * SECOND;
    for (const clip of view.tracks.flatMap((track) => track.clips)) {
      clip.startTicks += 5 * SECOND;
    }
    view.tracks[1]?.clips.unshift({ id: 4, trackId: 1, kind: "video", startTicks: 0, durationTicks: 5 * SECOND } as never);
    return view;
  }

  it("is the cue timed again, from where the files moved it", async () => {
    const session = await sessionWithCues();
    const sent = await liftedAfterImport(session, 20, cuesAfterAnInsertion(), () => session.retimeCue(20, "end", -SECOND));
    expect(sent).toEqual([{ type: "setSubtitleCue", clipId: 20, changes: { endTicks: 7 * SECOND } }]);
  });

  it("is timed from there too when the finger lifts before the files are in", async () => {
    const session = await sessionWithCues();
    const added = pendingAnswer<MediaAdded>();
    backend.pickSeveral.mockResolvedValue({ names: ["long.mp4"], failedCount: 0, noSpaceCount: 0 });
    backend.addMediaFiles.mockReturnValue(added.promise);
    const adding = session.addMedia();
    await vi.waitFor(() => expect(backend.addMediaFiles).toHaveBeenCalled());
    const retiming = session.retimeCue(20, "end", -SECOND);
    added.resolve({
      view: cuesAfterAnInsertion(),
      outcome: { createdClipIds: [4], notices: [] },
      leftOut: [],
    } as unknown as MediaAdded);
    await Promise.all([adding, retiming]);
    expect(backend.applyEdit.mock.calls.map(([request]) => request)).toEqual([
      { type: "setSubtitleCue", clipId: 20, changes: { endTicks: 7 * SECOND } },
    ]);
  });
});

describe("undo tapped twice quickly", () => {
  const undone = (label: string) => translate("editor.undone", { step: translateUndoLabel(label) });

  /** A session with `labels` to undo, the last one first, and what it said after each undo. */
  async function sessionToUndo(labels: string[]) {
    const session = await sessionWithAProject();
    session.view = { ...projectView(2), undoLabel: labels.at(-1) ?? null };
    let revision = 2;
    const said: (string | null)[] = [];
    backend.undo.mockImplementation(async () => {
      said.push(session.notice);
      if (labels.pop() === undefined) {
        throw { code: "nothingToUndo", details: "" };
      }
      revision += 1;
      return { ...projectView(revision), undoLabel: labels.at(-1) ?? null };
    });
    return { session, said };
  }

  it("names each step it undoes", async () => {
    const { session, said } = await sessionToUndo(["Split clip", "Change speed"]);
    await Promise.all([session.undo(), session.undo()]);
    expect([...said, session.notice]).toEqual([null, undone("Change speed"), undone("Split clip")]);
    expect(undone("Change speed")).not.toBe(undone("Split clip"));
  });

  it("undoes the only step left once, without an error", async () => {
    const { session } = await sessionToUndo(["Split clip"]);
    await Promise.all([session.undo(), session.undo()]);
    expect(backend.undo).toHaveBeenCalledTimes(1);
    expect(session.failure).toBeNull();
    expect(session.notice).toBe(undone("Split clip"));
  });

  it("undoes nothing in the project opened since", async () => {
    const { session } = await sessionToUndo(["Split clip"]);
    backend.openProject.mockResolvedValue({ ...projectView(1, 8), undoLabel: "Change speed" });
    const opening = session.openProject("Other.kadr");
    await Promise.all([opening, session.undo()]);
    expect(backend.undo).not.toHaveBeenCalled();
    expect(session.failure).toBeNull();
  });
});

describe("a notice that offers to undo", () => {
  async function sessionSaying() {
    const session = await sessionWithAProject();
    session.view = { ...projectView(2), undoLabel: "Split clip" };
    session.sayWithUndo("Same look on the 3 other clips.");
    backend.undo.mockResolvedValue(projectView(3));
    return session;
  }

  it("undoes the step it tells of, once", async () => {
    const session = await sessionSaying();
    expect(session.canUndoNoticedStep).toBe(true);
    await Promise.all([session.undoNoticedStep(), session.undoNoticedStep()]);
    expect(backend.undo).toHaveBeenCalledTimes(1);
    expect(session.notice).toBe(translate("editor.undone", { step: translateUndoLabel("Split clip") }));
    expect(session.canUndoNoticedStep).toBe(false);
  });

  it("offers it no more once another step was made or something else is said", async () => {
    const session = await sessionSaying();
    session.view = projectView(3);
    expect(session.canUndoNoticedStep).toBe(false);
    await session.undoNoticedStep();
    expect(backend.undo).not.toHaveBeenCalled();

    session.sayWithUndo("Same colours on the other clip.");
    expect(session.canUndoNoticedStep).toBe(true);
    session.notice = "Cues added.";
    expect(session.canUndoNoticedStep).toBe(false);
  });
});

describe("a project left while something is on its way", () => {
  /** What the back end was asked about projects, in order. */
  let asked: string[];

  /** The answers to the picker, each held back until the test gives it, and what the picker says of its copies. */
  function heldBackPickers() {
    const pickers: { answer: ReturnType<typeof pendingAnswer<PickedFiles>>; say: (progress: PickProgress) => void }[] = [];
    backend.pickSeveral.mockImplementation((say) => {
      const answer = pendingAnswer<PickedFiles>();
      pickers.push({ answer, say });
      return answer.promise;
    });
    return pickers;
  }

  /** Lets every answer given so far reach the session. */
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

  const listed = (name: string): ProjectSummary => ({ fileName: `${name}.kadr`, name, savedAtMilliseconds: 1 });

  beforeEach(() => {
    asked = [];
    backend.appFacts.mockResolvedValue({ canPickVideos: true, canShare: true, mediaFolder: "Media" });
    backend.listMediaVideos.mockResolvedValue([]);
    backend.listProjects.mockResolvedValue([]);
    backend.closeProject.mockImplementation(() => {
      asked.push("close");
      return Promise.resolve();
    });
    backend.openProject.mockImplementation((fileName) => {
      asked.push(`open ${fileName}`);
      return Promise.resolve(projectView(1, 9));
    });
  });

  it("gives the home screen back at once while a new project's files are copied, and never starts it", async () => {
    const session = new EditorSession();
    const pickers = heldBackPickers();
    const creating = session.pickAndCreateProject();
    pickers[0]?.say({ copied: 3, total: 20 });

    const leaving = session.closeProject();
    expect(session.loading).toBeNull();
    expect(session.isBusy).toBe(false);
    expect(session.notice).toBe(translate("home.projectNotCreated"));
    await leaving;

    pickers[0]?.say({ copied: 4, total: 20 });
    expect(session.loading).toBeNull();
    // The copies stop, but these were just done.
    expect(backend.stopCopies).toHaveBeenCalledOnce();
    pickers[0]?.answer.resolve({ names: ["a.mp4", "b.mp4"], failedCount: 18, noSpaceCount: 0 });
    expect(await creating).toBe(false);
    expect(backend.createProject).not.toHaveBeenCalled();
    expect(session.view).toBeNull();
    expect(session.notice).toBe(translate("home.projectNotCreated"));
  });

  it("shows nothing of the copies left behind in the project started next", async () => {
    const session = new EditorSession();
    const pickers = heldBackPickers();
    const first = session.pickAndCreateProject();
    pickers[0]?.say({ copied: 3, total: 20 });
    await session.closeProject();

    const second = session.pickAndCreateProject();
    expect(session.notice).toBeNull();
    pickers[1]?.say({ copied: 1, total: 2 });
    pickers[0]?.say({ copied: 4, total: 20 });
    expect(session.loading).toEqual({ what: "project", copied: 1, total: 2 });
    // What a pick whose copies were stopped answers.
    pickers[0]?.answer.reject({ code: "superseded", details: "the copy was stopped", fileName: null });
    await first;
    expect(session.loading).toEqual({ what: "project", copied: 1, total: 2 });
    expect(session.isBusy).toBe(true);
    expect(session.failure).toBeNull();

    backend.createProject.mockResolvedValue({ view: projectView(1, 8), leftOut: [] });
    pickers[1]?.answer.resolve({ names: ["c.mp4", "d.mp4"], failedCount: 0, noSpaceCount: 0 });
    expect(await second).toBe(true);
    expect(backend.createProject.mock.calls).toEqual([[["c.mp4", "d.mp4"]]]);
    expect(session.view?.openingIdentity).toBe(8);
    expect(session.isBusy).toBe(false);
  });

  it("closes a project created meanwhile, before the one the user opens next, which stays open", async () => {
    const session = new EditorSession();
    const created = pendingAnswer<ProjectStarted>();
    backend.createProject.mockImplementation(() => {
      asked.push("create");
      return created.promise;
    });
    const creating = session.createProject("a.mp4");
    await settle();
    const leaving = session.closeProject();
    expect(session.loading).toBeNull();
    const opening = session.openProject("Interview.kadr");
    await settle();
    // The back end is still making the first one: opening another now could be undone by it.
    expect(asked).toEqual(["create"]);

    backend.listProjects.mockResolvedValue([listed("a"), listed("Interview")]);
    created.resolve({ view: projectView(1, 8), leftOut: ["a.mp4"] });
    expect(await creating).toBe(false);
    expect(await opening).toBe(true);
    await leaving;
    expect(asked).toEqual(["create", "close", "open Interview.kadr"]);
    expect(session.view?.openingIdentity).toBe(9);
    expect(session.notice).toBeNull();
    // The project was saved: the home screen lists it.
    expect(session.projects.map((project) => project.name)).toEqual(["a", "Interview"]);
  });

  it("never shows a project left while it opens, nor why it could not open", async () => {
    const session = new EditorSession();
    for (const end of ["opened", "failed"] as const) {
      const opened = pendingAnswer<ProjectView>();
      backend.openProject.mockReturnValueOnce(opened.promise);
      const opening = session.openProject("Interview.kadr");
      await settle();
      const leaving = session.closeProject();
      expect(session.loading).toBeNull();
      expect(session.isBusy).toBe(false);
      if (end === "opened") {
        opened.resolve(projectView());
      } else {
        opened.reject(new Error("damaged"));
      }
      expect(await opening).toBe(false);
      await leaving;
      expect(session.view).toBeNull();
      expect(session.failure).toBeNull();
      expect(session.notice).toBeNull();
    }
    expect(asked).toEqual(["close", "close"]);
  });

  it("never starts a project left while it waits for the one left before it", async () => {
    const session = new EditorSession();
    const created = pendingAnswer<ProjectStarted>();
    backend.createProject.mockReturnValue(created.promise);
    const first = session.createProject("a.mp4");
    await settle();
    void session.closeProject();
    const pickers = heldBackPickers();
    const second = session.pickAndCreateProject();
    pickers[0]?.say({ copied: 1, total: 1 });
    pickers[0]?.answer.resolve({ names: ["b.mp4"], failedCount: 0, noSpaceCount: 0 });
    await settle();
    void session.closeProject();
    expect(session.notice).toBe(translate("home.projectNotCreated"));
    created.resolve({ view: projectView(1, 8), leftOut: [] });
    expect(await Promise.all([first, second])).toEqual([false, false]);
    expect(backend.createProject.mock.calls).toEqual([[["a.mp4"]]]);
    expect(session.view).toBeNull();
  });

  it("renames a project only once the one left while it opened is closed", async () => {
    const session = new EditorSession();
    const opened = pendingAnswer<ProjectView>();
    backend.openProject.mockReturnValueOnce(opened.promise);
    void session.openProject("Interview.kadr");
    await settle();
    void session.closeProject();
    backend.renameProject.mockImplementation(() => {
      asked.push("rename");
      return Promise.resolve("Holidays.kadr");
    });
    const renaming = session.renameProject("Interview.kadr", "Holidays");
    await settle();
    expect(asked).toEqual([]);
    opened.resolve(projectView());
    expect(await renaming).toBe(true);
    expect(asked).toEqual(["close", "rename"]);
  });

  it("says that a sound still downloading was not added", async () => {
    const session = await sessionWithMusic();
    const download = pendingAnswer<EditResponse>();
    backend.addFoundSound.mockReturnValueOnce(download.promise);
    session.soundFinder.toggleAdding({ id: "music", title: "Epic Unease", kind: "music" } as FoundSound);
    await settle();
    await session.closeProject();
    expect(session.view).toBeNull();
    expect(session.notice).toBe(translate("home.oneFileNotAdded", { name: "Interview" }));
    // What the back end answers, once it has stopped it.
    download.reject({ code: "superseded", details: "", fileName: null });
    await settle();
    expect(session.failure).toBeNull();
  });

  it("says at once which added files are lost, and only once", async () => {
    const session = await sessionWithMusic();
    const pickers = heldBackPickers();
    const adding = session.addMedia();
    pickers[0]?.say({ copied: 3, total: 20 });
    await session.closeProject();
    const words = translate("home.filesNotAdded", { count: 20, name: "Interview" });
    expect(session.view).toBeNull();
    expect(session.isBusy).toBe(false);
    expect(session.notice).toBe(words);

    const shown = session.noticesShown;
    pickers[0]?.say({ copied: 20, total: 20 });
    pickers[0]?.answer.resolve({ names: ["a.mp4"], failedCount: 19, noSpaceCount: 0 });
    await adding;
    expect(backend.addMediaFiles).not.toHaveBeenCalled();
    expect(session.loading).toBeNull();
    expect(session.noticesShown).toBe(shown);
  });

  it("does not say on the home screen what was refused in the editor", async () => {
    const session = await sessionWithAProject();
    session.failure = "This change is not possible here.";
    await session.closeProject();
    expect(session.view).toBeNull();
    expect(session.failure).toBeNull();
  });

  it("does not say on the home screen what an undo answered meanwhile undid", async () => {
    const session = await sessionWithMusic();
    session.view = { ...projectWithMusic(2), undoLabel: "Split clip" };
    const undone = pendingAnswer<ProjectView>();
    backend.undo.mockReturnValue(undone.promise);
    const undoing = session.undo();
    const leaving = session.closeProject();
    undone.resolve({ ...projectWithMusic(3), redoLabel: "Split clip" });
    let saidMeanwhile: string | null = null;
    backend.closeProject.mockImplementation(async () => {
      saidMeanwhile = session.notice;
    });
    await Promise.all([undoing, leaving]);
    expect(saidMeanwhile).toBe(translate("editor.undone", { step: translateUndoLabel("Split clip") }));
    expect(session.view).toBeNull();
    expect(session.notice).toBeNull();
  });

  it("adds the files whose copies ended before the project was left, then closes it without a word", async () => {
    const session = await sessionWithMusic();
    const added = pendingAnswer<MediaAdded>();
    backend.addMediaFiles.mockImplementation(() => {
      asked.push("add");
      return added.promise;
    });
    const pickers = heldBackPickers();
    const adding = session.addMedia();
    pickers[0]?.say({ copied: 2, total: 2 });
    pickers[0]?.answer.resolve({ names: ["a.mp4", "b.mp4"], failedCount: 0, noSpaceCount: 0 });
    await settle();
    const leaving = session.closeProject();
    await settle();
    expect(asked).toEqual(["add"]);
    added.resolve({
      view: projectWithMusic(2),
      outcome: { createdClipIds: [40], notices: [] },
      leftOut: [],
    } as unknown as MediaAdded);
    await Promise.all([adding, leaving]);
    expect(asked).toEqual(["add", "close"]);
    expect(session.view).toBeNull();
    expect(session.selectedClipId).toBeNull();
    expect(session.notice).toBeNull();
  });

  it("says which files are missing, or why none could be added, even when the project is being left", async () => {
    const leaveWhileAdding = async (end: (added: ReturnType<typeof pendingAnswer<MediaAdded>>) => void) => {
      const session = await sessionWithMusic();
      const added = pendingAnswer<MediaAdded>();
      backend.addMediaFiles.mockReturnValueOnce(added.promise);
      backend.pickSeveral.mockResolvedValueOnce({ names: ["a.mp4", "b.mp4"], failedCount: 0, noSpaceCount: 0 });
      const adding = session.addMedia();
      await settle();
      const leaving = session.closeProject();
      end(added);
      await Promise.all([adding, leaving]);
      expect(session.view).toBeNull();
      return session;
    };

    const outcome = { createdClipIds: [40], notices: [] };
    const left = await leaveWhileAdding((added) =>
      added.resolve({ view: projectWithMusic(2), outcome, leftOut: ["b.mp4"] } as unknown as MediaAdded),
    );
    expect(left.notice).toBe(translate("editor.oneFileLeftOut"));

    const failed = await leaveWhileAdding((added) => added.reject(new Error("unreadable")));
    expect(failed.failure).toContain("unreadable");
  });

  it("says music is lost once it is known, wherever the user is then, and nothing when none was chosen", async () => {
    const session = await sessionWithMusic();
    backend.openProject.mockResolvedValue(projectView(1, 9));
    const words = translate("home.oneFileNotAdded", { name: "Interview" });
    const leaveWhileChoosing = async () => {
      const picked = pendingAnswer<string | null>();
      backend.pickMedia.mockReturnValueOnce(picked.promise);
      const adding = session.addMusic();
      await session.closeProject();
      expect(session.notice).toBeNull();
      return { picked, adding };
    };

    const chosen = await leaveWhileChoosing();
    const opening = session.openProject("Other.kadr");
    chosen.picked.resolve("song.mp3");
    await Promise.all([chosen.adding, opening]);
    expect(session.view?.openingIdentity).toBe(9);
    expect(session.notice).toBe(words);
    // In another project's editor, where a notice would fade.
    expect(session.isNoticeKept).toBe(true);
    expect(backend.addMediaFiles).not.toHaveBeenCalled();

    // Known while the project is still being closed: said once it is.
    const closed = pendingAnswer<void>();
    backend.closeProject.mockReturnValueOnce(closed.promise);
    backend.pickMedia.mockResolvedValueOnce("song.mp3");
    const adding = session.addMusic();
    const leaving = session.closeProject();
    await settle();
    closed.resolve();
    await Promise.all([adding, leaving]);
    expect(session.view).toBeNull();
    expect(session.notice).toBe(words);

    await session.openProject("Other.kadr");
    const failed = await leaveWhileChoosing();
    failed.picked.reject(new Error("no space left"));
    await failed.adding;
    expect(session.notice).toBe(words);

    await session.openProject("Other.kadr");
    const cancelled = await leaveWhileChoosing();
    cancelled.picked.resolve(null);
    await cancelled.adding;
    expect(session.notice).toBeNull();
  });
});

describe("notices", () => {
  it("count the same words shown twice as two notices, so each one gets its moment", async () => {
    const session = await sessionWithAProject();
    const shownBefore = session.noticesShown;
    session.notice = "Undone: change the speed";
    session.notice = "Undone: change the speed";
    session.notice = null;
    expect(session.noticesShown).toBe(shownBefore + 2);
    expect(session.notice).toBeNull();
  });

  it("stay until they are closed when they say that files are missing, and fade otherwise", async () => {
    const session = await sessionWithAProject();
    session.notice = "Undone: change the speed";
    expect(session.isNoticeKept).toBe(false);

    backend.pickSeveral.mockResolvedValue({ names: ["a.mp4", "b.mp4"], failedCount: 1, noSpaceCount: 0 });
    backend.addMediaFiles.mockResolvedValue({
      view: projectView(2),
      outcome: { createdClipIds: [], notices: [] },
      leftOut: [],
    } as unknown as MediaAdded);
    await session.addMedia();
    expect(session.notice).toBe(translate("editor.oneFileLeftOut"));
    expect(session.isNoticeKept).toBe(true);

    // Something else said takes its place, and fades as usual.
    session.notice = "Undone: add files";
    expect(session.isNoticeKept).toBe(false);
  });

  it("come back from the edit that asked for them, and a refused one says why", async () => {
    const session = await sessionWithAProject();
    const notices = [{ type: "transitionsApplied", cutCount: 2, heldFrameCutCount: 0, skippedCutCount: 1 }];
    backend.applyEdit.mockResolvedValue({
      view: projectView(2),
      outcome: { createdClipIds: [], notices },
    } as unknown as EditResponse);
    const request: EditRequest = { type: "removeTransitionsAtEveryCut", trackId: 1 };

    expect(await session.editForNotices(request, 7)).toEqual(notices);
    expect(backend.applyEdit).toHaveBeenCalledWith(request, 7);
    expect(session.view?.revision).toBe(2);

    backend.applyEdit.mockRejectedValue(new Error("refused"));
    expect(await session.editForNotices(request, 7)).toBeNull();
    expect(session.failure).not.toBeNull();
  });
});

describe("the Sound and Speed sheets", () => {
  /** The project with a sound on a sound lane (track 7, clip 9) under its video. */
  function viewWithASound(revision: number): ProjectView {
    const view = projectView(revision);
    return {
      ...view,
      tracks: [
        ...view.tracks,
        {
          id: 7,
          kind: "audio",
          name: "Audio",
          isMuted: false,
          hasSound: true,
          isHidden: false,
          subtitleStyle: null,
          clips: [{ id: 9, trackId: 7, kind: "audio", startTicks: 0, durationTicks: 705_600_000 * 3 }],
        },
      ],
    } as ProjectView;
  }

  it("send a main-track clip's speed with its later clips following, a sound's without", async () => {
    const session = await sessionWithAProject();
    backend.applyEdit.mockResolvedValue({ view: viewWithASound(2), outcome: { createdClipIds: [] } } as unknown as EditResponse);
    session.settings.open("speed", 3);
    await session.settings.setSpeed(2);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "setClipSpeed", clipId: 3, speed: 2, movesLaterClips: true }, 7);
    session.settings.open("speed", 9);
    await session.settings.setSpeedCurve("hero");
    expect(backend.applyEdit).toHaveBeenLastCalledWith(
      { type: "setClipSpeedCurve", clipId: 9, preset: "hero", movesLaterClips: false },
      7,
    );
  });

  it("close when another project opens, and send nothing for it", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    backend.openProject.mockResolvedValue(projectView(1, 8));
    await session.openProject("Other.kadr");
    expect(session.settings.sheet).toBeNull();
    backend.applyEdit.mockClear();
    await session.settings.setVolume(50);
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  it("even out the loudness in the background and say what it did", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    const answer = pendingAnswer<NormalizeLoudnessResponse>();
    backend.normalizeClipLoudness.mockReturnValue(answer.promise);
    const running = session.settings.evenOutLoudness();
    expect(backend.normalizeClipLoudness).toHaveBeenCalledWith([3], -14, 7, expect.any(Function));
    const onProgress = backend.normalizeClipLoudness.mock.calls[0]?.[3];
    onProgress?.(0.5);
    expect(session.settings.loudness).toEqual({ phase: "measuring", fraction: 0.5 });
    answer.resolve({
      view: projectView(2),
      report: {
        clips: [{ clipId: 3, loudnessLufs: -22, volumeFactor: 2.5, loudnessAfterLufs: -14, isLimitedByMaximumVolume: false }],
        changedClipCount: 1,
      },
    });
    await running;
    expect(session.settings.loudness).toEqual({ phase: "idle" });
    expect(session.notice).toBe(translate("sound.evenedOut"));
    expect(session.view?.revision).toBe(2);
  });

  it("stop measuring when the sheet closes, and ignore the late answer", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    const answer = pendingAnswer<NormalizeLoudnessResponse>();
    backend.normalizeClipLoudness.mockReturnValue(answer.promise);
    backend.stopLoudnessMeasure.mockResolvedValue(undefined);
    const running = session.settings.evenOutLoudness();
    session.settings.close();
    expect(backend.stopLoudnessMeasure).toHaveBeenCalled();
    answer.reject({ code: "superseded", details: "stopped" });
    await running;
    expect(session.failure).toBeNull();
    expect(session.notice).toBeNull();
  });

  it("select the extracted sound on its lane and close the sheet", async () => {
    const session = await sessionWithAProject();
    session.select(3);
    session.settings.open("sound", 3);
    backend.applyEdit.mockResolvedValue({ view: viewWithASound(2), outcome: { createdClipIds: [9] } } as unknown as EditResponse);
    await session.settings.extractSound();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "extractAudio", clipId: 3 }, 7);
    expect(session.selectedClipId).toBe(9);
    expect(session.selectedAudioClip?.clip.id).toBe(9);
    expect(session.settings.sheet).toBeNull();
  });

  it("stop finding beats when the sound is extracted: no step comes after it", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    const beats = pendingAnswer<ProjectView>();
    backend.detectClipBeats.mockReturnValue(beats.promise);
    backend.stopBeatDetection.mockResolvedValue(undefined);
    const detecting = session.settings.analyses.detectBeats();
    backend.applyEdit.mockResolvedValue({ view: viewWithASound(2), outcome: { createdClipIds: [9] } } as unknown as EditResponse);
    await session.settings.extractSound();
    expect(backend.stopBeatDetection).toHaveBeenCalledTimes(1);
    beats.reject({ code: "superseded", details: "stopped" });
    await detecting;
    expect(session.failure).toBeNull();
    expect(session.notice).toBe(translate("sound.extracted"));
  });

  it("bring the playhead onto their clip", async () => {
    const session = new EditorSession();
    const opened = viewWithASound(1);
    const clip = opened.tracks[1]?.clips[0];
    if (clip) {
      clip.startTicks = 705_600_000 * 4;
    }
    backend.openProject.mockResolvedValue(opened);
    await session.openProject("Interview.kadr");
    session.settings.open("sound", 9);
    expect(session.playheadTicks).toBe(705_600_000 * 4);
    session.settings.close();
    session.seek(705_600_000 * 5);
    session.settings.open("sound", 9);
    expect(session.playheadTicks).toBe(705_600_000 * 5);
  });
});

describe("the Sound sheet's silences and beats", () => {
  const SECOND = 705_600_000;
  const PLAN: SilencePlan = {
    cuts: [
      { startTicks: 2 * SECOND, endTicks: 3 * SECOND },
      { startTicks: 6 * SECOND, endTicks: 7 * SECOND },
    ],
    removedTicks: 2 * SECOND,
    wholeClipIsSilent: false,
  };

  it("find the silences, then cut them out in one edit and say how much is gone", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    const answer = pendingAnswer<SilencePlan>();
    backend.findClipSilences.mockReturnValue(answer.promise);
    const searching = session.settings.analyses.setShortestSilence(1);
    expect(backend.findClipSilences).toHaveBeenCalledWith(
      3,
      { thresholdInDecibels: -40, minimumSilenceInSeconds: 1, keptPauseInSeconds: 0.2 },
      7,
      expect.any(Function),
    );
    backend.findClipSilences.mock.calls[0]?.[3](0.25);
    expect(session.settings.analyses.silences).toEqual({ phase: "searching", fraction: 0.25 });
    answer.resolve(PLAN);
    await searching;
    expect(session.settings.analyses.cuts).toEqual(PLAN.cuts);

    backend.applyEdit.mockResolvedValue({ view: projectView(2), outcome: { createdClipIds: [] } } as unknown as EditResponse);
    await session.settings.analyses.cutSilences();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "removeSilences", clipId: 3, cuts: PLAN.cuts }, 7);
    expect(session.notice).toBe(translate("sound.silencesCut", { count: 2, seconds: "2" }));
    expect(session.settings.analyses.silences).toEqual({ phase: "idle" });
  });

  it("say a single silence in the singular", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    backend.findClipSilences.mockResolvedValue({ ...PLAN, cuts: PLAN.cuts.slice(0, 1), removedTicks: SECOND });
    await session.settings.analyses.findSilences();
    backend.applyEdit.mockResolvedValue({ view: projectView(2), outcome: { createdClipIds: [] } } as unknown as EditResponse);
    await session.settings.analyses.cutSilences();
    expect(session.notice).toBe(translate("sound.silenceCut", { seconds: "1" }));
  });

  it("send no cuts found before the clip changed", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    backend.findClipSilences.mockResolvedValue(PLAN);
    await session.settings.analyses.findSilences();
    // An undo trims the clip while the sheet is open.
    const trimmed = projectView(2);
    const clip = trimmed.tracks[0]?.clips[0];
    if (clip) {
      clip.durationTicks = 5 * SECOND;
    }
    backend.applyEdit.mockResolvedValue({ view: trimmed, outcome: { createdClipIds: [] } } as unknown as EditResponse);
    await session.edit({ type: "removeBeats", clipId: 3 });
    backend.applyEdit.mockClear();
    expect(session.settings.analyses.cuts).toBeNull();
    await session.settings.analyses.cutSilences();
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  it("stop the search when the sheet closes, and ignore its late answer", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    const answer = pendingAnswer<SilencePlan>();
    backend.findClipSilences.mockReturnValue(answer.promise);
    backend.stopSilenceSearch.mockResolvedValue(undefined);
    const searching = session.settings.analyses.findSilences();
    session.settings.close();
    expect(backend.stopSilenceSearch).toHaveBeenCalled();
    answer.resolve(PLAN);
    await searching;
    expect(session.settings.analyses.silences).toEqual({ phase: "idle" });
  });

  it("mark the beats found and say how many, then forget them in one edit", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    const withBeats = projectView(2);
    const clip = withBeats.tracks[0]?.clips[0];
    if (clip) {
      clip.beats = { tempoBpm: 120.4, beatTicks: [0, SECOND / 2, SECOND], strengths: [1, 0.5, 0.8] };
    }
    backend.detectClipBeats.mockResolvedValue(withBeats);
    await session.settings.analyses.detectBeats();
    expect(backend.detectClipBeats).toHaveBeenCalledWith(3, 7, expect.any(Function));
    expect(session.view?.revision).toBe(2);
    expect(session.notice).toBe(translateDesktopText("beats.found", { count: 3, tempo: 120 }));
    expect(session.settings.analyses.beats).toEqual({ phase: "idle" });

    backend.applyEdit.mockResolvedValue({ view: projectView(3), outcome: { createdClipIds: [] } } as unknown as EditResponse);
    await session.settings.analyses.forgetBeats();
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "removeBeats", clipId: 3 }, 7);
  });

  it("show no beats' answer that came after a stop", async () => {
    const session = await sessionWithAProject();
    session.settings.open("sound", 3);
    const answer = pendingAnswer<ProjectView>();
    backend.detectClipBeats.mockReturnValue(answer.promise);
    backend.stopBeatDetection.mockResolvedValue(undefined);
    const detecting = session.settings.analyses.detectBeats();
    await session.settings.analyses.stopBeats();
    answer.reject({ code: "superseded", details: "stopped" });
    await detecting;
    expect(session.failure).toBeNull();
    expect(session.notice).toBeNull();
    expect(session.settings.analyses.beats).toEqual({ phase: "idle" });
  });

  it("show the beats marked just before a stop, without a word, but never reopen a closed project", async () => {
    const session = await sessionWithAProject();
    backend.stopBeatDetection.mockResolvedValue(undefined);
    backend.closeProject.mockResolvedValue(undefined);
    session.settings.open("sound", 3);
    const landed = pendingAnswer<ProjectView>();
    backend.detectClipBeats.mockReturnValue(landed.promise);
    const detecting = session.settings.analyses.detectBeats();
    session.settings.close();
    landed.resolve(projectView(2));
    await detecting;
    expect(session.view?.revision).toBe(2);
    expect(session.notice).toBeNull();

    session.settings.open("sound", 3);
    const late = pendingAnswer<ProjectView>();
    backend.detectClipBeats.mockReturnValue(late.promise);
    const second = session.settings.analyses.detectBeats();
    await session.closeProject();
    late.resolve(projectView(3));
    await second;
    expect(session.view).toBeNull();
  });
});

describe("subtitles by hand", () => {
  /** The project with a subtitle track (track 5) holding cue 11. */
  function viewWithACue(revision: number, openingIdentity = 7): ProjectView {
    const view = projectView(revision, openingIdentity);
    return {
      ...view,
      tracks: [
        ...view.tracks,
        {
          id: 5,
          kind: "subtitle",
          name: "Subtitles",
          isMuted: false,
          hasSound: false,
          isHidden: false,
          subtitleStyle: {
            fontFamily: "Inter",
            fontSize: 64,
            isBold: true,
            letterCase: "asTyped",
            textColor: "#FFFFFFFF",
            backdrop: "outline",
            placement: "bottom",
          },
          clips: [{ id: 11, trackId: 5, kind: "subtitle", startTicks: 0, durationTicks: 705_600_000, cueText: "Hello" }],
        },
      ],
    } as unknown as ProjectView;
  }

  it("add a cue at the playhead, select it and open its words", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    session.seek(705_600_000 * 2);
    backend.applyEdit.mockResolvedValue({ view: viewWithACue(2), outcome: { createdClipIds: [11] } } as unknown as EditResponse);
    await session.subtitleTools.addHere();
    expect(backend.applyEdit).toHaveBeenLastCalledWith(
      {
        type: "addSubtitleCue",
        startTicks: session.playheadTicks,
        trackId: null,
        text: translateDesktopText("subtitles.newCueText"),
      },
      7,
    );
    expect(session.transcription.phase).toBe("closed");
    expect(session.selectedCue?.cue.id).toBe(11);
    expect(session.cueWords?.clipId).toBe(11);
  });

  it("open the words of the cue already there instead of being refused a second one", async () => {
    const session = await sessionWithAProject();
    backend.applyEdit.mockResolvedValue({ view: viewWithACue(2), outcome: { createdClipIds: [11] } } as unknown as EditResponse);
    session.seek(0);
    await session.subtitleTools.addHere();
    session.closeCueWords();
    backend.applyEdit.mockClear();

    await session.openSubtitles();
    session.seek(705_600_000 / 2);
    await session.subtitleTools.addHere();
    expect(backend.applyEdit).not.toHaveBeenCalled();
    expect(session.transcription.phase).toBe("closed");
    expect(session.cueWords?.clipId).toBe(11);
  });

  it("import the .srt file the user chose, and select its first cue", async () => {
    const session = await sessionWithAProject();
    await session.openSubtitles();
    backend.pickMedia.mockResolvedValue("talk.srt");
    backend.importSubtitleFile.mockResolvedValue({
      view: viewWithACue(2),
      outcome: { createdClipIds: [11] },
    } as unknown as EditResponse);
    await session.subtitleTools.importFile();
    expect(backend.pickMedia).toHaveBeenCalledWith("subtitles");
    expect(backend.importSubtitleFile).toHaveBeenCalledWith("talk.srt", 7);
    expect(session.selectedCue?.cue.id).toBe(11);
    expect(session.transcription.phase).toBe("closed");
    expect(session.notice).toBe(translate("subtitles.imported", { count: 1 }));
  });

  it("say why when the .srt file could not be copied, and wait for nothing more", async () => {
    const session = await sessionWithAProject();
    backend.pickMedia.mockRejectedValue({ code: "mediaUnreadable", details: "the chosen file could not be copied" });
    await session.subtitleTools.importFile();
    expect(session.failure).toBe(translate("editor.fileUnreadable"));
    expect(session.isBusy).toBe(false);
    expect(backend.importSubtitleFile).not.toHaveBeenCalled();
  });

  it("change only the style setting touched, for the track the sheet was opened on", async () => {
    const session = await sessionWithAProject();
    backend.applyEdit.mockResolvedValue({ view: viewWithACue(2), outcome: { createdClipIds: [] } } as unknown as EditResponse);
    await session.edit({ type: "removeBeats", clipId: 3 });
    session.subtitleTools.openStyle(5);
    await session.subtitleTools.setPlacement("top");
    expect(backend.applyEdit).toHaveBeenLastCalledWith(
      { type: "setSubtitleStyle", trackId: 5, changes: { placement: "top" } },
      7,
    );
    backend.applyEdit.mockClear();
    // The track already draws white letters, in bold.
    await session.subtitleTools.setTextColor("#ffffff");
    await session.subtitleTools.setBold(true);
    expect(backend.applyEdit).not.toHaveBeenCalled();
    await session.subtitleTools.setTextColor("#FFD400");
    expect(backend.applyEdit).toHaveBeenLastCalledWith(
      { type: "setSubtitleStyle", trackId: 5, changes: { textColor: "#FFD400FF" } },
      7,
    );
  });

  it("close the style sheet when another project opens", async () => {
    const session = await sessionWithAProject();
    backend.applyEdit.mockResolvedValue({ view: viewWithACue(2), outcome: { createdClipIds: [] } } as unknown as EditResponse);
    await session.edit({ type: "removeBeats", clipId: 3 });
    session.subtitleTools.openStyle(5);
    expect(session.subtitleTools.styleTrack?.id).toBe(5);
    backend.openProject.mockResolvedValue(viewWithACue(1, 8));
    await session.openProject("Other.kadr");
    expect(session.subtitleTools.styleTrackId).toBeNull();
  });
});

describe("the home screen's projects", () => {
  const listed = (name: string): ProjectSummary => ({ fileName: `${name}.kadr`, name, savedAtMilliseconds: 1 });

  beforeEach(() => {
    backend.appFacts.mockResolvedValue({ canPickVideos: true, canShare: true, mediaFolder: "Media" });
    backend.listMediaVideos.mockResolvedValue([]);
  });

  it("are listed again once one is renamed or deleted", async () => {
    const session = new EditorSession();
    backend.renameProject.mockResolvedValue("Holidays.kadr");
    backend.listProjects.mockResolvedValue([listed("Holidays")]);
    expect(await session.renameProject("IMG_1234.kadr", "Holidays")).toBe(true);
    expect(backend.renameProject).toHaveBeenCalledWith("IMG_1234.kadr", "Holidays");
    expect(session.projects.map((project) => project.name)).toEqual(["Holidays"]);

    backend.deleteProject.mockResolvedValue(undefined);
    backend.listProjects.mockResolvedValue([]);
    expect(await session.deleteProject("Holidays.kadr")).toBe(true);
    expect(session.projects).toEqual([]);
    expect(session.failure).toBeNull();
  });

  it("stay as they are, with the reason shown, when the name is taken", async () => {
    const session = new EditorSession();
    backend.renameProject.mockRejectedValue({ code: "projectNameTaken", details: "taken", fileName: "Holidays" });
    expect(await session.renameProject("IMG_1234.kadr", "Holidays")).toBe(false);
    expect(session.failure).toContain("“Holidays”");
    expect(session.isBusy).toBe(false);
    expect(backend.listProjects).not.toHaveBeenCalled();
  });
});

// The editor's automatic subtitles, export choice (decision records 0125 and
// 0126), subtitle cues on the timeline (phase 9i) and blur tool (phase 9j,
// decision record 0140), with the back end mocked: what is asked of it, and
// what the sheets show.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type {
  NormalizeLoudnessResponse,
  BlurShapeChoice,
  ClipOverlay,
  EditRequest,
  EditResponse,
  ExportEvent,
  ExportFormats,
  ExportStarted,
  ProjectView,
  SourceRegion,
  SpeechModelsView,
  TrackedBlurView,
  TrackingEvent,
  TranscribedSubtitles,
  Transcript,
  TranscriptionProgress,
  TranscriptionSettings,
} from "$desktop/api/types";

import type { MediaPlacement, MobileExportChoices, MobileExportFormat, PickedKind } from "../api/editorBackend";
import { translate } from "../i18n/translate";

const backend = vi.hoisted(() => ({
  openProject: vi.fn<(fileName: string) => Promise<ProjectView>>(),
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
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
  getExportFormats: vi.fn<() => Promise<ExportFormats>>(),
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
  pickMedia: vi.fn<(kind: PickedKind) => Promise<string | null>>(),
  addMediaFile:
    vi.fn<(fileName: string, placement: MediaPlacement, openingIdentity: number | null) => Promise<EditResponse>>(),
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
  backend.getExportFormats.mockResolvedValue({ videoCodecs: [], soundFormats: [] });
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

    await session.retimeSelectedCue({ startTicks: SECOND / 2, endTicks: 3 * SECOND });
    expect(session.selectedClipId).toBe(20);
  });

  it("move only the edge a finger moved, and nothing when it did not move", async () => {
    const session = await sessionWithCues();
    session.select(20);
    await session.retimeSelectedCue({ startTicks: SECOND / 2, endTicks: 3 * SECOND });
    expect(backend.applyEdit).toHaveBeenCalledWith(
      { type: "setSubtitleCue", clipId: 20, changes: { startTicks: SECOND / 2 } },
      7,
    );
    backend.applyEdit.mockClear();
    await session.retimeSelectedCue({ startTicks: SECOND, endTicks: 3 * SECOND });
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
  backend.addMediaFile.mockResolvedValue(answer);
  return session;
}

describe("adding media and music", () => {
  it("inserts a chosen video or photo at the cut nearest the playhead, and selects it", async () => {
    const session = await sessionWithMusic();
    session.seek(3 * SECOND);
    backend.pickMedia.mockResolvedValue("IMG_1.jpg");
    await session.addMedia();
    expect(backend.pickMedia).toHaveBeenCalledWith("visual");
    expect(backend.addMediaFile).toHaveBeenCalledWith("IMG_1.jpg", { kind: "insertedBefore", clipId: 4 }, 7);
    expect(session.selectedClipId).toBe(40);
  });

  it("starts chosen music at the playhead, on a new lane when the one there is taken", async () => {
    const session = await sessionWithMusic();
    session.seek(2 * SECOND);
    backend.pickMedia.mockResolvedValue("song.mp3");
    await session.addMusic();
    expect(backend.pickMedia).toHaveBeenCalledWith("sound");
    expect(backend.addMediaFile).toHaveBeenCalledWith("song.mp3", { kind: "at", trackId: null, startTicks: 2 * SECOND }, 7);
  });

  it("adds nothing when the picker is closed", async () => {
    const session = await sessionWithMusic();
    backend.pickMedia.mockResolvedValue(null);
    await session.addMedia();
    expect(backend.addMediaFile).not.toHaveBeenCalled();
    expect(session.failure).toBeNull();
  });

  it("moves, trims, cuts and deletes a sound without touching the rest of its lane", async () => {
    const session = await sessionWithMusic();
    session.select(30);
    expect(session.selectedAudioClip?.clip.id).toBe(30);
    expect(session.selectedClip).toBeNull();
    await session.moveSelectedAudioClip(2 * SECOND);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "moveClip", clipId: 30, trackId: 5, startTicks: 2 * SECOND }, 7);
    await session.trimSelectedAudioClip("end", { startTicks: SECOND, endTicks: 3 * SECOND });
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

  it("reorders the main track in one step, and mutes every sound at once", async () => {
    const session = await sessionWithMusic();
    await session.reorderClip(4, 0);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "moveClipInTrackOrder", clipId: 4, newPlace: 0 }, 7);
    expect(session.selectedClipId).toBe(4);
    backend.applyEdit.mockClear();
    await session.reorderClip(3, 0);
    expect(backend.applyEdit).not.toHaveBeenCalled();

    expect(session.isAllMuted).toBe(false);
    await session.setAllMuted(true);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "setAllTracksMuted", isMuted: true }, 7);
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
});

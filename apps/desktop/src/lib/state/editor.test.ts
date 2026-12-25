import { beforeEach, describe, expect, it, vi } from "vitest";

import type { EditNotice, EditRequest, EditResponse, ProjectView, TranscribedSubtitles } from "../api/types";
import { secondsToTicks } from "../time/ticks";

const backend = vi.hoisted(() => ({
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
  chooseClipLutFile:
    vi.fn<(clipId: number, filePath: string, openingIdentity: number | null) => Promise<EditResponse>>(),
  chooseReadyLook: vi.fn<(clipId: number, lookId: string, openingIdentity: number | null) => Promise<EditResponse>>(),
  importSubtitleFile: vi.fn<(filePath: string) => Promise<EditResponse>>(),
  addTranscribedSubtitles: vi.fn<(subtitles: TranscribedSubtitles) => Promise<EditResponse>>(),
  undo: vi.fn<(openingIdentity: number | null, revision: number | null) => Promise<ProjectView>>(),
  redo: vi.fn<(openingIdentity: number | null) => Promise<ProjectView>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));

import type { ToastAction } from "./toasts.svelte";

const { editor } = await import("./editor.svelte");
const { translations } = await import("../i18n/i18n.svelte");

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

/** The opening of the project the tests show (Claude may open another). */
const OPENING = 1;

function viewAt(revision: number, undoLabel: string | null = null, openingIdentity = OPENING): ProjectView {
  return {
    openingIdentity,
    revision,
    name: "Test",
    filePath: "C:/Test.kadr",
    saveFailure: null,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    adoptsFirstVideoFormat: false,
    durationTicks: 0,
    media: [],
    tracks: [],
    undoLabel,
    redoLabel: null,
  } as unknown as ProjectView;
}

function answer(view: ProjectView): EditResponse {
  return { view, outcome: { createdClipIds: [], notices: [] } };
}

const ALIGN_LEFT: EditRequest = { type: "setClipText", clipId: 7, changes: { alignment: "left" } };
const NEW_WORDS: EditRequest = { type: "setClipText", clipId: 7, changes: { text: "Bonjour" } };

/** Lets every promise callback already due run. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 10; turn += 1) {
    await Promise.resolve();
  }
}

describe("editor changes", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(viewAt(1));
  });

  it("selects the copies of duplicated clips, and the freeze frame made", async () => {
    backend.applyEdit
      .mockResolvedValueOnce({ view: viewAt(2), outcome: { createdClipIds: [11, 12], notices: [] } })
      .mockResolvedValueOnce({ view: viewAt(3), outcome: { createdClipIds: [13], notices: [] } });

    await editor.duplicateClips([7, 8]);
    expect(backend.applyEdit).toHaveBeenLastCalledWith({ type: "duplicateClips", clipIds: [7, 8] }, OPENING);
    expect(editor.selectedClipIds).toEqual([11, 12]);

    await editor.freezeFrame(7, 1000, 2000, OPENING);
    expect(backend.applyEdit).toHaveBeenLastCalledWith(
      { type: "freezeFrame", clipId: 7, timeTicks: 1000, durationTicks: 2000 },
      OPENING,
    );
    expect(editor.selectedClipIds).toEqual([13]);
  });

  it("asks for a selection before duplicating nothing", async () => {
    await editor.duplicateClips([]);
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  it("sends an edit only once the one before it is answered", async () => {
    const first = pendingAnswer<EditResponse>();
    const second = pendingAnswer<EditResponse>();
    backend.applyEdit.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstEdit = editor.edit(NEW_WORDS);
    const secondEdit = editor.edit(ALIGN_LEFT);
    await settle();
    expect(backend.applyEdit.mock.calls).toEqual([[NEW_WORDS, OPENING]]);

    first.resolve(answer(viewAt(2)));
    await settle();
    expect(backend.applyEdit.mock.calls).toEqual([
      [NEW_WORDS, OPENING],
      [ALIGN_LEFT, OPENING],
    ]);
    expect(editor.view?.revision).toBe(2);

    second.resolve(answer(viewAt(3)));
    await Promise.all([firstEdit, secondEdit]);
    expect(editor.view?.revision).toBe(3);
  });

  it("still sends the next edit after a refused one", async () => {
    backend.applyEdit
      .mockRejectedValueOnce({ code: "editRefused", details: "clip 7 does not exist", fileName: null })
      .mockResolvedValueOnce(answer(viewAt(2)));

    const created = await Promise.all([editor.edit(NEW_WORDS), editor.edit(ALIGN_LEFT)]);

    expect(created).toEqual([[], []]);
    expect(backend.applyEdit.mock.calls).toEqual([
      [NEW_WORDS, OPENING],
      [ALIGN_LEFT, OPENING],
    ]);
    expect(toasts.show).toHaveBeenCalledWith(expect.objectContaining({ tone: "error" }));
    expect(editor.view?.revision).toBe(2);
  });

  it("sends a chosen LUT file only once the edit before it is answered", async () => {
    const strength = pendingAnswer<EditResponse>();
    const LUT_STRENGTH: EditRequest = { type: "setClipLut", clipId: 7, changes: { strength: 0.4 } };
    backend.applyEdit.mockReturnValueOnce(strength.promise);
    backend.chooseClipLutFile.mockResolvedValueOnce(answer(viewAt(3)));

    const changing = editor.edit(LUT_STRENGTH);
    const choosing = editor.chooseLutFile(7, "C:/Looks/teal.cube");
    await settle();
    expect(backend.chooseClipLutFile).not.toHaveBeenCalled();

    strength.resolve(answer(viewAt(2)));
    await Promise.all([changing, choosing]);
    expect(backend.chooseClipLutFile).toHaveBeenCalledWith(7, "C:/Looks/teal.cube", OPENING);
    expect(editor.view?.revision).toBe(3);
  });

  it("explains an unreadable LUT file and still sends the next edit", async () => {
    backend.chooseClipLutFile.mockRejectedValueOnce({
      code: "lutUnreadable",
      details: "line 4: expected three numbers",
      fileName: "broken.cube",
    });
    backend.applyEdit.mockResolvedValueOnce(answer(viewAt(2)));

    await Promise.all([editor.chooseLutFile(7, "C:/Looks/broken.cube"), editor.edit(ALIGN_LEFT)]);

    expect(toasts.show).toHaveBeenCalledWith(
      expect.objectContaining({ tone: "error", message: expect.stringContaining("broken.cube") }),
    );
    expect(backend.applyEdit.mock.calls).toEqual([[ALIGN_LEFT, OPENING]]);
    expect(editor.view?.revision).toBe(2);
  });

  it("sends a request to the project it was made on, after Claude opened another", async () => {
    // An inspector made on this project; Claude opens another one, and a
    // field sends its value as the inspector closes, or a chosen LUT arrives.
    const madeOn = editor.shownOpeningIdentity();
    editor.showProject(viewAt(1, null, OPENING + 1));
    backend.applyEdit.mockRejectedValueOnce({ code: "projectChanged", details: "another project", fileName: null });
    backend.chooseClipLutFile.mockRejectedValueOnce({ code: "projectChanged", details: "another project", fileName: null });

    await editor.edit(ALIGN_LEFT, madeOn);
    await editor.chooseLutFile(7, "C:/Looks/teal.cube", madeOn);

    expect(backend.applyEdit.mock.calls).toEqual([[ALIGN_LEFT, OPENING]]);
    expect(backend.chooseClipLutFile).toHaveBeenCalledWith(7, "C:/Looks/teal.cube", OPENING);
    // Gestures made now go to the project shown.
    backend.applyEdit.mockResolvedValueOnce(answer(viewAt(2, null, OPENING + 1)));
    await editor.edit(NEW_WORDS);
    expect(backend.applyEdit.mock.calls[1]).toEqual([NEW_WORDS, OPENING + 1]);
  });

  it("names the blurs a transition made show frames they never analysed", async () => {
    const view = viewAt(2);
    view.tracks = [
      { clips: [{ id: 7, name: "interview.mp4", trackedBlurs: [{ effectId: 3 }, { effectId: 4 }] }] },
    ] as unknown as ProjectView["tracks"];
    backend.applyEdit.mockResolvedValueOnce({
      view,
      outcome: {
        createdClipIds: [],
        notices: [{ type: "blurFramesNeverAnalysedShown", blurs: [{ clipId: 7, effectId: 4 }] }],
      },
    });

    const language = translations.language;
    translations.language = "en";
    try {
      await editor.edit({ type: "setEdgeTransition", clipId: 7, edge: "end", changes: {} });
    } finally {
      translations.language = language;
    }

    // As the Blur section numbers them, and pointed to the red stretches.
    expect(toasts.show).toHaveBeenCalledWith(
      expect.objectContaining({
        tone: "info",
        message: expect.stringMatching(/Blur 2 of “interview\.mp4”.*never analysed.*Shift\+B/),
      }),
    );
  });

  it("replaces the last 'frames never analysed' notice rather than stack another", async () => {
    // Each arrow key in the transition's length field is one edit, and each
    // makes the blur show a few more frames it never analysed.
    for (const { revision, seconds } of [
      { revision: 2, seconds: 0.6 },
      { revision: 3, seconds: 0.7 },
      { revision: 4, seconds: 0.8 },
    ]) {
      const view = viewAt(revision);
      view.tracks = [
        { clips: [{ id: 7, name: "interview.mp4", trackedBlurs: [{ effectId: 3 }] }] },
      ] as unknown as ProjectView["tracks"];
      backend.applyEdit.mockResolvedValueOnce({
        view,
        outcome: {
          createdClipIds: [],
          notices: [{ type: "blurFramesNeverAnalysedShown", blurs: [{ clipId: 7, effectId: 3 }] }],
        },
      });
      const durationTicks = secondsToTicks(seconds);
      await editor.edit({ type: "setEdgeTransition", clipId: 7, edge: "start", changes: { durationTicks } });
    }

    // Notices of one group replace each other (toasts.svelte.ts).
    const groups = toasts.show.mock.calls.map(([toast]) => (toast as { group?: string }).group);
    expect(groups).toHaveLength(3);
    expect(groups[0]).toEqual(expect.any(String));
    expect(new Set(groups).size).toBe(1);
  });

  it("keeps a 'frames never analysed' notice about other blurs beside the last one", async () => {
    // A fade at the cut after A, then, within the first card's 5 s, one at
    // the cut after C: each card names another clip's blur.
    for (const { revision, clipId } of [
      { revision: 2, clipId: 7 },
      { revision: 3, clipId: 9 },
    ]) {
      const view = viewAt(revision);
      view.tracks = [
        {
          clips: [
            { id: 7, name: "A.mp4", trackedBlurs: [{ effectId: 3 }] },
            { id: 9, name: "C.mp4", trackedBlurs: [{ effectId: 5 }] },
          ],
        },
      ] as unknown as ProjectView["tracks"];
      backend.applyEdit.mockResolvedValueOnce({
        view,
        outcome: {
          createdClipIds: [],
          notices: [
            { type: "blurFramesNeverAnalysedShown", blurs: [{ clipId, effectId: clipId === 7 ? 3 : 5 }] },
          ],
        },
      });
      await editor.edit({ type: "setEdgeTransition", clipId: clipId + 1, edge: "start", changes: {} });
    }

    const groups = toasts.show.mock.calls.map(([toast]) => (toast as { group?: string }).group);
    expect(groups).toHaveLength(2);
    expect(groups[0]).not.toBe(groups[1]);
  });

  it("finds a clip only in the opening it was asked for", () => {
    const view = viewAt(1);
    view.tracks = [{ clips: [{ id: 7 }] }] as unknown as ProjectView["tracks"];
    editor.showProject(view);
    expect(editor.clipOfOpening(OPENING, 7)?.id).toBe(7);
    expect(editor.clipOfOpening(OPENING + 1, 7)).toBeUndefined();
    expect(editor.clipOfOpening(OPENING, 8)).toBeUndefined();
  });

  it("undoes only after the edit made before it is answered, and names that edit", async () => {
    const edit = pendingAnswer<EditResponse>();
    backend.applyEdit.mockReturnValueOnce(edit.promise);
    backend.undo.mockResolvedValueOnce(viewAt(3));

    const editing = editor.edit(ALIGN_LEFT);
    const undoing = editor.undo();
    await settle();
    expect(backend.undo).not.toHaveBeenCalled();

    edit.resolve(answer(viewAt(2, "changeText")));
    await Promise.all([editing, undoing]);
    expect(backend.undo).toHaveBeenCalledOnce();
    expect(editor.view?.revision).toBe(3);
    expect(toasts.show).toHaveBeenCalledWith(expect.objectContaining({ tone: "info", group: "history" }));
  });

  it("sends gestures for the project they were made on, and keeps showing the one Claude opened", async () => {
    const projectChanged = {
      code: "projectChanged",
      details: "the change was made on another project than the one now open",
      fileName: null,
    };
    const edit = pendingAnswer<EditResponse>();
    backend.applyEdit.mockReturnValueOnce(edit.promise).mockRejectedValueOnce(projectChanged);
    backend.undo.mockRejectedValueOnce(projectChanged);

    // Two gestures and an undo on the project shown; they wait for the first.
    const editing = editor.edit(NEW_WORDS);
    const queued = editor.edit(ALIGN_LEFT);
    const undoing = editor.undo();
    // Claude opens another project before the others are sent.
    editor.showProject(viewAt(1, "Claude: Add text", 2));

    // The first was applied to its project, whose answer comes late.
    edit.resolve(answer(viewAt(2)));
    await Promise.all([editing, queued, undoing]);
    expect(backend.applyEdit.mock.calls).toEqual([
      [NEW_WORDS, OPENING],
      [ALIGN_LEFT, OPENING],
    ]);
    expect(backend.undo).toHaveBeenCalledWith(OPENING, null);
    expect(toasts.show).toHaveBeenCalledWith(expect.objectContaining({ tone: "error" }));
    expect(editor.view?.openingIdentity).toBe(2);
    expect(editor.view?.revision).toBe(1);
  });
});

describe("the Undo of a notice announcing the user's own step", () => {
  /** `view` with clip 7 on its only track. */
  function withClip7(view: ProjectView): ProjectView {
    view.tracks = [{ id: 1, clips: [{ id: 7, name: "interview.mp4" }] }] as unknown as ProjectView["tracks"];
    return view;
  }

  /** The Undo of the last notice shown. */
  function lastNoticeUndo(): ToastAction | undefined {
    return toasts.show.mock.calls.at(-1)?.[0].action;
  }

  /**
   * Checks that `action` undoes only the step on top at revision 2 of the
   * opening shown: it hides once another step is on top or another project is
   * shown, and a click already on its way names that step to the back end, which
   * then refuses to undo the other one.
   */
  async function expectToUndoOnlyTheStepAtRevision2(action: ToastAction | undefined): Promise<void> {
    expect(action?.isAvailable?.()).toBe(true);

    // Claude changes the project within the notice's 8 s.
    editor.acceptView(withClip7(viewAt(3, "Claude: Split clip 7")));
    expect(action?.isAvailable?.()).toBe(false);
    backend.undo.mockRejectedValueOnce({ code: "undoStepNotLast", details: "revision 2, now 3", fileName: null });
    action?.run();
    await settle();
    expect(backend.undo).toHaveBeenCalledWith(OPENING, 2);

    // Claude opens another project, whose step on top has the same revision.
    editor.showProject(viewAt(2, "Claude: Add text", OPENING + 1));
    expect(action?.isAvailable?.()).toBe(false);
  }

  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(withClip7(viewAt(1)));
  });

  it("'Clips deleted' undoes the deletion only", async () => {
    backend.applyEdit.mockResolvedValueOnce(answer(viewAt(2, "removeClips")));

    await editor.deleteClips([7]);

    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "removeClips", clipIds: [7], closeGaps: false }, OPENING);
    await expectToUndoOnlyTheStepAtRevision2(lastNoticeUndo());
  });

  it("'Clips deleted and gaps closed' (Shift+Delete) undoes that step only", async () => {
    backend.applyEdit.mockResolvedValueOnce(answer(viewAt(2, "removeClipsAndCloseGaps")));

    await editor.deleteClips([7], true);

    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "removeClips", clipIds: [7], closeGaps: true }, OPENING);
    await expectToUndoOnlyTheStepAtRevision2(lastNoticeUndo());
  });

  it("'Silences shortened' undoes the silence removal only", async () => {
    backend.applyEdit.mockResolvedValueOnce(answer(withClip7(viewAt(2, "removeSilences"))));
    const cuts = [{ startTicks: 30_000, endTicks: 60_000 }];

    expect(await editor.removeSilences(7, cuts, 30_000, OPENING)).toBe(true);

    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "removeSilences", clipId: 7, cuts }, OPENING);
    await expectToUndoOnlyTheStepAtRevision2(lastNoticeUndo());
  });

  it("offers no Undo when the deletion or the silence removal was refused", async () => {
    const refused = { code: "editRefused", details: "clip 7 does not exist", fileName: null };
    backend.applyEdit.mockRejectedValueOnce(refused).mockRejectedValueOnce(refused);

    await editor.deleteClips([7]);
    expect(await editor.removeSilences(7, [{ startTicks: 0, endTicks: 30_000 }], 30_000, OPENING)).toBe(false);

    expect(toasts.show).toHaveBeenCalledTimes(2);
    expect(toasts.show).not.toHaveBeenCalledWith(expect.objectContaining({ action: expect.anything() }));
  });

  /** Each notice an edit's answer brings with Undo, and how the edit is sent, answered `response`. */
  const NOTICES_WITH_UNDO: Array<{ notice: EditNotice; send: (response: EditResponse) => Promise<unknown> }> = [
    {
      notice: { type: "formatAdopted", mediaName: "interview.mp4", width: 1080, height: 1920 },
      send: (response) => {
        backend.applyEdit.mockResolvedValueOnce(response);
        return editor.edit({ type: "addMediaAtEnd", mediaId: 1 });
      },
    },
    {
      notice: { type: "transitionsApplied", cutCount: 3, heldFrameCutCount: 0, skippedCutCount: 0 },
      send: (response) => {
        backend.applyEdit.mockResolvedValueOnce(response);
        return editor.edit({
          type: "applyTransitionToCuts",
          source: { type: "edge", clipId: 7, edge: "end" },
          scope: { type: "wholeTimeline" },
        });
      },
    },
    {
      notice: { type: "settingsCopied", setting: "look", clipCount: 3, changedClipCount: 1 },
      send: (response) => {
        backend.applyEdit.mockResolvedValueOnce(response);
        return editor.edit({ type: "copySettingsToClips", clipId: 7, setting: "look" });
      },
    },
    {
      notice: { type: "mediaReplaced", removedEffectCount: 1, wasShortened: true },
      send: (response) => {
        backend.applyEdit.mockResolvedValueOnce(response);
        return editor.edit({ type: "replaceClipMedia", clipId: 7, mediaId: 2 });
      },
    },
    {
      notice: { type: "subtitlesImported", cueCount: 12, warnings: [] },
      send: (response) => {
        backend.importSubtitleFile.mockResolvedValueOnce(response);
        return editor.importSubtitleFile("C:/Talk.srt");
      },
    },
    {
      notice: { type: "subtitlesTranscribed", cueCount: 12, language: "en" },
      send: (response) => {
        backend.addTranscribedSubtitles.mockResolvedValueOnce(response);
        return editor.addTranscribedSubtitles({
          cues: [],
          language: "en",
          range: { startTicks: 0, endTicks: 300_000 },
          trackId: null,
          soundLayout: "",
          openingIdentity: OPENING,
        });
      },
    },
  ];

  it.each(NOTICES_WITH_UNDO)("$notice.type undoes its edit only", async ({ notice, send }) => {
    await send({ view: withClip7(viewAt(2, "someStep")), outcome: { createdClipIds: [], notices: [notice] } });

    await expectToUndoOnlyTheStepAtRevision2(lastNoticeUndo());
  });

  it("is not offered when the other clips were like this one already: the last step is another", async () => {
    const notice: EditNotice = { type: "settingsCopied", setting: "look", clipCount: 3, changedClipCount: 0 };
    backend.applyEdit.mockResolvedValueOnce({
      view: withClip7(viewAt(2, "changeColor")),
      outcome: { createdClipIds: [], notices: [notice] },
    });

    await editor.edit({ type: "copySettingsToClips", clipId: 7, setting: "look" });

    expect(toasts.show).toHaveBeenCalledOnce();
    expect(lastNoticeUndo()).toBeUndefined();
  });
});

describe("a look's tile", () => {
  /** A project whose clip 7 has the look of `file`, or none. */
  function withLook(revision: number, file: string | null): ProjectView {
    const colorLut = file && { filePath: `C:/looks/${file}.cube` };
    return { ...viewAt(revision), tracks: [{ id: 1, clips: [{ id: 7, colorLut }] }] } as unknown as ProjectView;
  }

  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(withLook(1, null));
  });

  it("clicked just after another one is the look kept", async () => {
    backend.chooseReadyLook.mockResolvedValueOnce(answer(withLook(2, "kadr-look-night")));
    backend.applyEdit.mockResolvedValueOnce(answer(withLook(3, null)));

    // The clip still shows no look when *None* is clicked.
    await Promise.all([editor.chooseLookTile(7, "night", OPENING), editor.chooseLookTile(7, "none", OPENING)]);

    expect(backend.chooseReadyLook).toHaveBeenCalledWith(7, "night", OPENING);
    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "removeClipLut", clipId: 7 }, OPENING);
  });

  it("clicked twice, or once its project was left, sends nothing more", async () => {
    backend.chooseReadyLook.mockResolvedValueOnce(answer(withLook(2, "kadr-look-night")));
    await Promise.all([editor.chooseLookTile(7, "night", OPENING), editor.chooseLookTile(7, "night", OPENING)]);
    await editor.chooseLookTile(7, "deep", OPENING + 1);

    expect(backend.chooseReadyLook).toHaveBeenCalledOnce();
    expect(toasts.show).not.toHaveBeenCalled();
  });
});

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipView, EditRequest, EditResponse, ProjectView, TransitionView } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";
import type { PlayedStretch } from "./playback.svelte";

const backend = vi.hoisted(() => ({
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));
const playback = vi.hoisted(() => ({
  isPlaying: false,
  isStarting: false,
  isShowingStretch: false,
  pause: vi.fn(),
  playStretch: vi.fn<(stretch: PlayedStretch) => Promise<void>>(() => Promise.resolve()),
}));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));
vi.mock("./playback.svelte", () => ({ playback }));

const { editor } = await import("./editor.svelte");
const { libraryTiles } = await import("./libraryTiles.svelte");

const SECOND = TICKS_PER_SECOND;
const OPENING = 1;

function clip(id: number, startSeconds: number, links: { previous?: number; next?: number; entry?: TransitionView }): ClipView {
  return {
    id,
    trackId: 1,
    kind: "video",
    startTicks: startSeconds * SECOND,
    durationTicks: 4 * SECOND,
    text: null,
    transitions: {
      canHaveTransitions: true,
      entry: links.entry ?? null,
      exit: null,
      previousClipId: links.previous ?? null,
      nextClipId: links.next ?? null,
      heldFrameTicks: 0,
    },
  } as unknown as ClipView;
}

const title = (id: number, text: string): ClipView =>
  ({ ...clip(id, 1, {}), trackId: 2, kind: "text", text: { text }, textAnimations: null }) as unknown as ClipView;

/** Clips 1, 2 and 3 side by side (cuts at 4 and 8 s), and the title 9. */
function project(entries: Record<number, TransitionView> = {}, openingIdentity = OPENING, revision = 1): ProjectView {
  return {
    openingIdentity,
    revision,
    name: "p",
    filePath: `p${openingIdentity}.kadr`,
    durationTicks: 12 * SECOND,
    media: [],
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    tracks: [
      { id: 2, kind: "video", isHidden: false, clips: [title(9, "Bonjour")] },
      {
        id: 1,
        kind: "video",
        isHidden: false,
        clips: [
          clip(1, 0, { next: 2 }),
          clip(2, 4, { previous: 1, next: 3, entry: entries[2] }),
          clip(3, 8, { previous: 2, entry: entries[3] }),
        ],
      },
    ],
  } as unknown as ProjectView;
}

const transition = (kind: TransitionView["kind"]): TransitionView => ({ kind, direction: null, durationTicks: SECOND / 2 });
const requests = (): EditRequest[] => backend.applyEdit.mock.calls.map(([request]) => request);

/** The back end's answer to every edit from now on. */
function answerWith(view: ProjectView, createdClipIds: number[] = []): void {
  backend.applyEdit.mockResolvedValue({ view, outcome: { createdClipIds, notices: [] } } as unknown as EditResponse);
}

beforeEach(() => {
  vi.clearAllMocks();
  playback.isPlaying = false;
  playback.isShowingStretch = false;
  editor.showProject(project());
  editor.selectedClipIds = [];
  editor.clipToFocusForText = null;
  editor.seek(0);
});

describe("a transition tile", () => {
  it("sets the transition at the cut nearest to the playhead, then plays it there", async () => {
    editor.seek(7 * SECOND);
    answerWith(project({ 3: transition("slide") }, OPENING, 2));
    await libraryTiles.chooseTransition("slide");

    expect(backend.applyEdit.mock.calls).toEqual([
      [{ type: "setEdgeTransition", clipId: 3, edge: "start", changes: { kind: "slide" } }, OPENING],
    ]);
    const stretch = playback.playStretch.mock.calls[0]?.[0];
    expect(stretch?.startTicks).toBeLessThan(8 * SECOND);
    expect(stretch?.endTicks).toBeGreaterThan(8.5 * SECOND);
    expect(stretch?.restTicks).toBeGreaterThanOrEqual(8 * SECOND);
    expect(stretch?.restTicks).toBeLessThan(8.5 * SECOND);
  });

  it("goes to the selected clip's cut before the playhead's", async () => {
    editor.seek(7 * SECOND);
    editor.selectedClipIds = [2];
    answerWith(project({ 2: transition("fade") }, OPENING, 2));
    await libraryTiles.chooseTransition("fade");
    expect(requests()).toMatchObject([{ clipId: 2, edge: "start" }]);
  });

  it("only plays again the transition that is already there", async () => {
    editor.showProject(project({ 2: transition("fade") }));
    await libraryTiles.chooseTransition("fade");
    expect(requests()).toEqual([]);
    expect(playback.playStretch).toHaveBeenCalledTimes(1);
  });

  it("plays nothing when the back end refuses it", async () => {
    backend.applyEdit.mockRejectedValue({ code: "editRefused", details: "too short", fileName: null });
    await libraryTiles.chooseTransition("fade");
    expect(toasts.show).toHaveBeenCalled();
    expect(playback.playStretch).not.toHaveBeenCalled();
  });

  it("plays only the last one of two quick clicks", async () => {
    backend.applyEdit.mockImplementation((request) => {
      const kind = request.type === "setEdgeTransition" ? request.changes.kind : undefined;
      const entries: Record<number, TransitionView> = kind ? { 2: transition(kind) } : {};
      const view = project(entries, OPENING, kind === "zoom" ? 3 : 2);
      return Promise.resolve({ view, outcome: { createdClipIds: [], notices: [] } } as unknown as EditResponse);
    });
    await Promise.all([libraryTiles.chooseTransition("fade"), libraryTiles.chooseTransition("zoom")]);
    expect(requests()).toHaveLength(2);
    expect(playback.playStretch).toHaveBeenCalledTimes(1);
  });

  it("plays nothing in the project opened meanwhile", async () => {
    backend.applyEdit.mockImplementation(() => {
      editor.showProject(project({ 2: transition("fade") }, 2));
      return Promise.reject({ code: "projectChanged", details: "", fileName: null });
    });
    await libraryTiles.chooseTransition("fade");
    expect(playback.playStretch).not.toHaveBeenCalled();
  });

  it("does nothing without two clips side by side", async () => {
    editor.showProject({ ...project(), tracks: [] } as ProjectView);
    expect(libraryTiles.cut).toBeNull();
    await libraryTiles.chooseTransition("fade");
    expect(requests()).toEqual([]);
  });
});

describe("the cut shown", () => {
  /** The project with another track above: clips 11 and 12, whose cut is at 4.4 s. */
  function projectWithTwoTracks(entries: Record<number, TransitionView> = {}, revision = 1): ProjectView {
    const view = project(entries, OPENING, revision);
    const above = [clip(11, 0.4, { next: 12 }), clip(12, 4.4, { previous: 11, entry: entries[12] })];
    const track = { id: 3, kind: "video", isHidden: false, clips: above.map((shown) => ({ ...shown, trackId: 3 })) };
    return { ...view, tracks: [track, ...view.tracks] } as unknown as ProjectView;
  }

  it("stays the same while styles are tried, even with another track's cut nearer to where the last one rests", async () => {
    editor.showProject(projectWithTwoTracks());
    editor.seek(4 * SECOND);
    // As the real one does: the playhead rests in the middle of the transition.
    playback.playStretch.mockImplementation((stretch) => {
      playback.isShowingStretch = true;
      editor.seek(stretch.restTicks);
      return Promise.resolve();
    });
    answerWith(projectWithTwoTracks({ 2: transition("zoom") }, 2));
    await libraryTiles.chooseTransition("zoom");
    expect(editor.playheadTicks).toBeGreaterThan(4.2 * SECOND);
    expect(libraryTiles.cut?.after.id).toBe(2);
    await libraryTiles.chooseTransition("spin");
    expect(requests()).toMatchObject([{ clipId: 2 }, { clipId: 2 }]);

    // Moved by the person, the playhead says which cut again.
    playback.isShowingStretch = false;
    editor.seek(4.5 * SECOND);
    expect(libraryTiles.cut?.after.id).toBe(12);
  });

  it("is the one nearest to the playhead while the project plays too", () => {
    playback.isPlaying = true;
    editor.playheadTicks = 7 * SECOND;
    expect(libraryTiles.cut?.after.id).toBe(3);
    editor.playheadTicks = 3 * SECOND;
    expect(libraryTiles.cut?.after.id).toBe(2);
  });

  it("goes to every cut only once it has a transition, and there is another cut", () => {
    expect(libraryTiles.canApplyToEveryCut).toBe(false);
    editor.showProject(project({ 2: transition("fade") }, OPENING, 2));
    expect(libraryTiles.canApplyToEveryCut).toBe(true);
  });
});

describe("a text tile", () => {
  it("adds a text at the playhead, selected, its field ready to type", async () => {
    editor.seek(5 * SECOND);
    answerWith(project({}, OPENING, 2), [9]);
    await libraryTiles.chooseText({ kind: "template", id: "bold_caption" });
    expect(requests()).toEqual([
      { type: "addTextTemplate", startTicks: 5 * SECOND, text: expect.any(String), templateId: "bold_caption" },
    ]);
    expect(editor.selectedClipIds).toEqual([9]);
    expect(editor.clipToFocusForText).toBe(9);
  });

  it("gives its look to the selected title, whose words and selection stay", async () => {
    editor.selectedClipIds = [9];
    answerWith(project({}, OPENING, 2));
    await libraryTiles.chooseText({ kind: "template", id: "impact" });
    await libraryTiles.chooseText({ kind: "effect", id: "Neon" });
    expect(requests()).toEqual([
      { type: "applyTextTemplate", clipId: 9, templateId: "impact" },
      { type: "applyTextEffect", clipId: 9, effectId: "Neon" },
    ]);
    expect(editor.selectedClipIds).toEqual([9]);
    // Trying looks one after the other must not take the focus away from the tiles.
    expect(editor.clipToFocusForText).toBeNull();
  });

  it("adds one with a video selected, or several titles", async () => {
    answerWith(project({}, OPENING, 2), [9]);
    editor.selectedClipIds = [2];
    await libraryTiles.chooseText({ kind: "effect", id: "Neon" });
    editor.selectedClipIds = [9, 2];
    await libraryTiles.chooseText({ kind: "effect", id: "Neon" });
    expect(requests().map((request) => request.type)).toEqual(["addTextEffect", "addTextEffect"]);
  });

  it("adds one text for clicks made before it came, and can add another after", async () => {
    answerWith(project({}, OPENING, 2), [9]);
    const first = libraryTiles.chooseText({ kind: "template", id: "impact" });
    await libraryTiles.chooseText({ kind: "template", id: "bold_caption" });
    await first;
    expect(requests()).toMatchObject([{ templateId: "impact" }]);

    editor.selectedClipIds = [];
    backend.applyEdit.mockRejectedValue({ code: "editRefused", details: "", fileName: null });
    await libraryTiles.chooseText({ kind: "template", id: "impact" });
    await libraryTiles.chooseText({ kind: "template", id: "impact" });
    expect(requests()).toHaveLength(3);
  });

  it("selects nothing when the back end refuses", async () => {
    backend.applyEdit.mockRejectedValue({ code: "editRefused", details: "", fileName: null });
    await libraryTiles.chooseText({ kind: "template", id: "impact" });
    expect(editor.selectedClipIds).toEqual([]);
    expect(editor.clipToFocusForText).toBeNull();
  });
});

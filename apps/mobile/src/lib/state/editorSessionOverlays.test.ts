// Overlays in the editor's session (decision record 0157), with the back end
// mocked: what is asked of it when files are laid over the main video, and what
// becomes of the selection and the playhead.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipView, EditRequest, EditResponse, ProjectView } from "$desktop/api/types";

import type { MediaAdded, MediaPlacement, PickedFiles } from "../api/editorBackend";
import { translate } from "../i18n/translate";

const backend = vi.hoisted(() => ({
  openProject: vi.fn<(fileName: string) => Promise<ProjectView>>(),
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
  pickSeveral: vi.fn<() => Promise<PickedFiles>>(),
  addMediaFiles:
    vi.fn<(fileNames: string[], placement: MediaPlacement, openingIdentity: number | null) => Promise<MediaAdded>>(),
}));
vi.mock("../api/editorBackend", () => backend);
vi.mock("../api/mobileBackend", () => ({ fetchTimedPreviewFrame: () => new Promise(() => undefined) }));

const { EditorSession } = await import("./editorSession.svelte");
const { ClipMenuTool } = await import("./clipMenuTool.svelte");

const SECOND = 705_600_000;

function clip(id: number, trackId: number, kind: ClipView["kind"], start: number, end: number): ClipView {
  const constant = { value: 1, keyframes: [] };
  return {
    id,
    trackId,
    kind,
    name: `clip ${id}`,
    hasPicture: true,
    startTicks: start * SECOND,
    durationTicks: (end - start) * SECOND,
    volume: constant,
    opacity: constant,
    positionX: constant,
    positionY: constant,
    scale: constant,
    rotation: constant,
    effects: [],
    blurs: [],
  } as unknown as ClipView;
}

/** Two main clips of 5 s, with `overlays` on a track above them. */
function projectWith(overlays: ClipView[], revision = 1, main = [clip(3, 1, "video", 0, 5), clip(4, 1, "video", 5, 10)]): ProjectView {
  const track = (id: number, clips: ClipView[]) => ({
    id,
    kind: "video",
    name: "Video",
    isMuted: false,
    hasSound: false,
    isHidden: false,
    subtitleStyle: null,
    clips,
  });
  return {
    openingIdentity: 7,
    revision,
    name: "Interview",
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: SECOND * 10,
    media: [],
    tracks: overlays.length > 0 ? [track(6, overlays), track(1, main)] : [track(1, main)],
    undoLabel: null,
    redoLabel: null,
  } as unknown as ProjectView;
}

function answer(view: ProjectView, createdClipIds: number[] = []): EditResponse {
  return { view, outcome: { createdClipIds, notices: [] } } as unknown as EditResponse;
}

async function sessionWith(view: ProjectView) {
  const session = new EditorSession();
  backend.openProject.mockResolvedValue(view);
  await session.openProject("Interview.kadr");
  return session;
}

beforeEach(() => {
  vi.resetAllMocks();
});

describe("laying files over the main video", () => {
  it("places them from the playhead and selects the first one", async () => {
    const session = await sessionWith(projectWith([]));
    session.seek(2 * SECOND);
    backend.pickSeveral.mockResolvedValue({ names: ["a.mp4", "b.jpg"], failedCount: 0, noSpaceCount: 0 });
    const added = projectWith([clip(20, 6, "video", 2, 4), clip(21, 6, "image", 4, 9)], 2);
    backend.addMediaFiles.mockResolvedValue({ ...answer(added, [20, 21]), leftOut: [] });

    await session.addOverlay();
    expect(backend.addMediaFiles).toHaveBeenCalledWith(["a.mp4", "b.jpg"], { kind: "overlay", startTicks: 2 * SECOND }, 7);
    expect(session.selectedOverlay?.clip.id).toBe(20);
    expect(session.selectedClip).toBeNull();
  });

  it("asks for a video first when the main track has none, and opens no picker", async () => {
    const session = await sessionWith(projectWith([], 1, []));
    await session.addOverlay();
    expect(session.notice).toBe(translate("overlay.addVideoFirst"));
    expect(backend.pickSeveral).not.toHaveBeenCalled();
  });
});

describe("a selected overlay", () => {
  const overlays = () => [clip(20, 6, "video", 2, 4), clip(21, 6, "image", 4, 9)];

  it("comes under the playhead, and stays selected when the project changes", async () => {
    const session = await sessionWith(projectWith(overlays()));
    session.select(21);
    expect(session.playheadTicks).toBe(4 * SECOND);

    backend.applyEdit.mockResolvedValue(answer(projectWith(overlays(), 2)));
    await session.edit({ type: "setAllTracksMuted", isMuted: true });
    expect(session.selectedOverlay?.clip.id).toBe(21);

    // Gone from the project, it is not selected any more.
    backend.applyEdit.mockResolvedValue(answer(projectWith([clip(20, 6, "video", 2, 4)], 3)));
    await session.edit({ type: "setAllTracksMuted", isMuted: false });
    expect(session.selectedClipId).toBeNull();
  });

  it("is cut alone, only with the playhead inside it", async () => {
    const session = await sessionWith(projectWith(overlays()));
    session.select(20);
    expect(session.canSplit).toBe(false);
    session.seek(3 * SECOND);
    expect(session.canSplit).toBe(true);
    backend.applyEdit.mockResolvedValue(answer(projectWith([...overlays(), clip(22, 6, "video", 3, 4)], 2), [22]));
    await session.splitAtPlayhead();
    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "splitClips", clipIds: [20], timeTicks: 3 * SECOND }, 7);
    expect(session.selectedOverlay?.clip.id).toBe(22);
  });

  it("is deleted with its lane, the main video staying as it is", async () => {
    const session = await sessionWith(projectWith(overlays()));
    session.select(20);
    backend.applyEdit.mockResolvedValue(answer(projectWith([clip(21, 6, "image", 4, 9)], 2)));
    await session.deleteSelected();
    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "removeOverlay", clipId: 20 }, 7);
    expect(session.selectedClipId).toBeNull();
  });

  it("goes into the video at the cut nearest the playhead, and stays selected", async () => {
    const session = await sessionWith(projectWith(overlays()));
    session.select(20);
    session.seek(3 * SECOND);
    const main = [clip(3, 1, "video", 0, 5), clip(20, 1, "video", 5, 7), clip(4, 1, "video", 7, 12)];
    backend.applyEdit.mockResolvedValue(answer(projectWith([clip(21, 6, "image", 4, 9)], 2, main)));
    await session.moveOverlayToVideo(20);
    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "moveOverlayToMain", clipId: 20, beforeClipId: 4 }, 7);
    expect(session.selectedClip?.id).toBe(20);
    expect(session.playheadTicks).toBe(5 * SECOND);
  });

  it("is copied, slowed and reset with requests of its own, a main clip as before", async () => {
    const session = await sessionWith(projectWith(overlays()));
    backend.applyEdit.mockImplementation(async () => answer(projectWith(overlays(), 2), []));
    const asked = () => backend.applyEdit.mock.calls.map(([request]) => request);
    const useEveryTool = async (clipId: number) => {
      backend.applyEdit.mockClear();
      session.select(clipId);
      session.clipMenu.open(clipId);
      await session.clipMenu.duplicate();
      session.settings.open("speed", clipId);
      await session.settings.setSpeed(0.5);
      await session.settings.setSpeedCurve("hero");
      session.settings.close();
      session.picture.open("frame");
      await session.picture.resetFrame();
      session.picture.close();
      return asked();
    };
    expect(await useEveryTool(20)).toEqual([
      { type: "duplicateOverlay", clipId: 20 },
      { type: "setOverlaySpeed", clipId: 20, speed: 0.5 },
      { type: "setOverlaySpeedCurve", clipId: 20, preset: "hero" },
      { type: "resetOverlayPicture", clipId: 20 },
    ]);
    expect(await useEveryTool(3)).toEqual([
      { type: "duplicateClips", clipIds: [3] },
      { type: "setClipSpeed", clipId: 3, speed: 0.5, movesLaterClips: true },
      { type: "setClipSpeedCurve", clipId: 3, preset: "hero", movesLaterClips: true },
      { type: "resetClipPicture", clipId: 3 },
    ]);
  });

  it("is offered no background, which would hide the main video, unless it has one", async () => {
    const withFill = { ...clip(21, 6, "image", 4, 9), backgroundFill: { kind: "blurredCopy" } } as unknown as ClipView;
    const session = await sessionWith(projectWith([clip(20, 6, "video", 2, 4), withFill]));
    session.select(20);
    session.picture.open("background");
    expect(session.picture.tabs).not.toContain("background");
    expect(session.picture.tab).toBe("color");
    for (const clipId of [21, 3]) {
      session.select(clipId);
      session.picture.open("background");
      expect(session.picture.tab).toBe("background");
    }
  });

  it("is offered no freeze frame, which would move the main video's subtitles", async () => {
    const session = await sessionWith(projectWith(overlays()));
    const menu = new ClipMenuTool(session);
    menu.open(20);
    expect(menu.canFreeze).toBe(false);
    expect(menu.canReplace && menu.canMirror).toBe(true);
    menu.open(3);
    expect(menu.canFreeze).toBe(true);
  });
});

describe("a main clip moved on top", () => {
  it("stays selected, with the playhead brought onto it", async () => {
    const session = await sessionWith(projectWith([]));
    session.select(4);
    session.seek(7 * SECOND);
    // The last clip comes back to end with the video.
    backend.applyEdit.mockResolvedValue(answer(projectWith([clip(4, 6, "video", 0, 5)], 2, [clip(3, 1, "video", 0, 5)])));
    await session.moveClipOnTop(4);
    expect(backend.applyEdit).toHaveBeenCalledWith({ type: "moveClipToOverlay", clipId: 4 }, 7);
    expect(session.selectedOverlay?.clip.id).toBe(4);
    expect(session.playheadTicks).toBe(0);
    expect(session.notice).toBeNull();
  });

  it("says when its subtitles went, as it is still heard", async () => {
    const session = await sessionWith(projectWith([]));
    session.select(4);
    const response = answer(projectWith([clip(4, 6, "video", 0, 5)], 2, [clip(3, 1, "video", 0, 5)]));
    response.outcome.notices = [{ type: "subtitlesRemoved", cueCount: 2 }];
    backend.applyEdit.mockResolvedValue(response);
    await session.moveClipOnTop(4);
    expect(session.notice).toBe(translate("overlay.subtitlesRemoved"));
  });
});

import { afterAll, beforeEach, expect, it, vi } from "vitest";

import type {
  AddFoundSoundRequest,
  EditResponse,
  FoundSound,
  ProjectSoundCredits,
  ProjectView,
  SoundAdditionProgress,
} from "../api/types";

const backend = vi.hoisted(() => ({
  searchSounds: vi.fn(() => Promise.resolve()),
  addFoundSound:
    vi.fn<
      (request: AddFoundSoundRequest, onProgress: (progress: SoundAdditionProgress) => void) => Promise<EditResponse>
    >(),
  stopSoundWork: vi.fn(() => Promise.resolve()),
  projectSoundCredits: vi.fn<(openingIdentity: number) => Promise<ProjectSoundCredits>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn(), dismissGroup: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));
vi.mock("./playback.svelte", () => ({ playback: { pause: vi.fn() }, previewGainOf: () => 1 }));

/** What has the focus: nothing, the Sounds tab, or something else of the page. */
const page = { body: {}, activeElement: null as unknown };
const inSoundsTab = { closest: () => ({}) };
const inInspector = { closest: () => null };
vi.stubGlobal("document", page);
const clock = vi.spyOn(performance, "now");
afterAll(() => vi.unstubAllGlobals());

const { editor } = await import("./editor.svelte");
const { soundSearch } = await import("./soundSearch.svelte");
const { soundCredits } = await import("./soundCredits.svelte");

const OPENING = 4;

function viewAt(revision: number, openingIdentity = OPENING, clipIds: number[] = []): ProjectView {
  return {
    openingIdentity,
    revision,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 1000,
    media: [],
    tracks: [{ clips: clipIds.map((id) => ({ id })) }],
    undoLabel: "addFoundSound",
    redoLabel: null,
  } as unknown as ProjectView;
}

const MUSIC = { id: "music", title: "Epic Unease", use: "credit", durationSeconds: 38 } as FoundSound;
const EFFECT = { ...MUSIC, id: "effect", use: "free" } as FoundSound;

function pendingAddition() {
  let resolve: (response: EditResponse) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  let report: (progress: SoundAdditionProgress) => void = () => undefined;
  backend.addFoundSound.mockImplementationOnce((_, onProgress) => {
    report = onProgress;
    return new Promise((onResolve, onReject) => {
      resolve = onResolve;
      reject = onReject;
    });
  });
  return {
    add: () => resolve({ view: viewAt(1, OPENING, [1, 2, 7]), outcome: { createdClipIds: [7], notices: [] } }),
    fail: (code: string) => reject({ code, details: "", fileName: null }),
    report: (receivedBytes: number, totalBytes: number | null) => report({ receivedBytes, totalBytes }),
  };
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  vi.clearAllMocks();
  editor.showProject(viewAt(0, OPENING, [1, 2]));
  editor.playheadTicks = 500;
  editor.selectedClipIds = [1];
  page.activeElement = inSoundsTab;
  clock.mockReturnValue(1_000);
});

/** A moment later: a click now is not the second of a double click. */
function waitABit(): void {
  clock.mockReturnValue(clock() + 1_000);
}

it("adds a sound at the playhead, selects it and speaks of the credit owed", async () => {
  const addition = pendingAddition();
  soundSearch.toggleAdding(MUSIC);
  editor.playheadTicks = 900;
  expect(backend.addFoundSound.mock.calls[0]?.[0]).toEqual({
    soundId: "music",
    startTicks: 500,
    openingIdentity: OPENING,
  });
  addition.report(30, 120);
  expect(soundSearch.additions["music"]).toMatchObject({ sound: MUSIC, progress: 0.25, hasStopped: false });
  addition.report(30, null);
  expect(soundSearch.additions["music"]?.progress).toBeNull();
  addition.add();
  await settled();
  expect(soundSearch.additions).toEqual({});
  expect(editor.selectedClipIds).toEqual([7]);
  expect(toasts.show).toHaveBeenCalledOnce();
  // An event may come after the answer.
  addition.report(120, 120);
  expect(soundSearch.additions).toEqual({});
});

it("says nothing more for a sound that asks for no credit", async () => {
  const addition = pendingAddition();
  soundSearch.toggleAdding(EFFECT);
  addition.add();
  await settled();
  expect(editor.selectedClipIds).toEqual([7]);
  expect(toasts.show).not.toHaveBeenCalled();
});

it("leaves alone what the user does while the sound comes", async () => {
  const busy: Array<[string, () => void, number[]]> = [
    ["typing in the inspector", () => (page.activeElement = inInspector), [1]],
    ["working on another clip", () => (editor.selectedClipIds = [2]), [2]],
    ["nothing selected any more", () => (editor.selectedClipIds = []), []],
  ];
  for (const [what, doSomething, selected] of busy) {
    editor.showProject(viewAt(0, OPENING, [1, 2]));
    editor.selectedClipIds = [1];
    page.activeElement = inSoundsTab;
    toasts.show.mockClear();
    const addition = pendingAddition();
    soundSearch.toggleAdding(EFFECT);
    doSomething();
    addition.add();
    await settled();
    expect(editor.selectedClipIds, what).toEqual(selected);
    // It is said to be there, with a way back.
    expect(toasts.show, what).toHaveBeenCalledOnce();
    expect(toasts.show.mock.calls[0]?.[0]).toMatchObject({ tone: "success", action: expect.anything() });
  }
});

it("offers to go on when the download stopped, wherever the user is", async () => {
  let addition = pendingAddition();
  soundSearch.toggleAdding(MUSIC);
  addition.fail("soundDownloadStopped");
  await settled();
  expect(soundSearch.additions["music"]).toMatchObject({ progress: null, hasStopped: true });
  const notice = toasts.show.mock.calls[0]?.[0];
  expect(notice.message).toContain(MUSIC.title);
  expect(notice.action.isAvailable()).toBe(true);

  // It goes on to where it was asked for, not to where the playhead is now.
  addition = pendingAddition();
  editor.playheadTicks = 900;
  notice.action.run();
  expect(toasts.dismissGroup).toHaveBeenLastCalledWith(notice.group);
  expect(backend.addFoundSound.mock.calls[1]?.[0]).toMatchObject({ soundId: "music", startTicks: 500 });
  expect(notice.action.isAvailable()).toBe(false);
  addition.fail("soundDownloadStopped");
  await settled();
  soundSearch.giveUpAdding("music");
  expect(soundSearch.additions).toEqual({});
  expect(backend.stopSoundWork).not.toHaveBeenCalledWith({ type: "adding", soundId: "music" });
});

it("explains the other failures", async () => {
  const addition = pendingAddition();
  soundSearch.toggleAdding(MUSIC);
  addition.fail("soundRefused");
  await settled();
  expect(soundSearch.additions).toEqual({});
  expect(toasts.show).toHaveBeenCalledOnce();
});

it("stops a download, and forgets what it still sends", async () => {
  const addition = pendingAddition();
  soundSearch.toggleAdding(MUSIC);
  waitABit();
  soundSearch.toggleAdding(MUSIC);
  expect(backend.stopSoundWork).toHaveBeenCalledWith({ type: "adding", soundId: "music" });
  addition.report(30, 120);
  addition.fail("superseded");
  await settled();
  expect(soundSearch.additions).toEqual({});
  expect(toasts.show).not.toHaveBeenCalled();
});

it("takes a double click for one click", async () => {
  const addition = pendingAddition();
  soundSearch.toggleAdding(EFFECT);
  soundSearch.toggleAdding(EFFECT);
  expect(backend.addFoundSound).toHaveBeenCalledOnce();
  expect(backend.stopSoundWork).not.toHaveBeenCalledWith({ type: "adding", soundId: "effect" });
  addition.add();
  await settled();
  expect(editor.selectedClipIds).toEqual([7]);
});

it("adds a sound again just after its download was stopped", async () => {
  const stopped = pendingAddition();
  soundSearch.toggleAdding(EFFECT);
  waitABit();
  soundSearch.toggleAdding(EFFECT);
  const second = pendingAddition();
  soundSearch.toggleAdding(EFFECT);
  await settled();
  // The back end still holds the first: it would refuse the second.
  expect(backend.addFoundSound).toHaveBeenCalledOnce();
  expect(soundSearch.additions["effect"]).toMatchObject({ progress: 0, hasStopped: false });
  stopped.fail("superseded");
  await settled();
  expect(backend.addFoundSound).toHaveBeenCalledTimes(2);
  second.add();
  await settled();
  expect(soundSearch.additions).toEqual({});
  expect(editor.selectedClipIds).toEqual([7]);
});

it("shows nothing of a sound asked for in a project left since", async () => {
  const addition = pendingAddition();
  soundSearch.toggleAdding(MUSIC);
  editor.showProject(viewAt(0, OPENING + 1));
  expect(soundSearch.additions).toEqual({});
  addition.add();
  await settled();
  expect(editor.view?.openingIdentity).toBe(OPENING + 1);
  expect(editor.selectedClipIds).toEqual([]);
  expect(toasts.show).not.toHaveBeenCalled();
});

it("keeps the last answer about the credits, and none of a project left", async () => {
  let answerFirst: (credits: ProjectSoundCredits) => void = () => undefined;
  backend.projectSoundCredits.mockImplementationOnce(() => new Promise((resolve) => (answerFirst = resolve)));
  backend.projectSoundCredits.mockResolvedValueOnce({ text: "by A", soundCount: 1 });
  const first = soundCredits.refresh();
  await soundCredits.refresh();
  answerFirst({ text: null, soundCount: 0 });
  await first;
  expect(soundCredits.text).toBe("by A");
  editor.showProject(viewAt(0, OPENING + 1));
  expect(soundCredits.text).toBeNull();
});

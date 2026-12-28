import { afterAll, beforeEach, expect, it, vi } from "vitest";

import type { AddVideoSoundRequest, EditResponse, ProjectView, VideoLinkView, VideoSoundProgress } from "../api/types";

const backend = vi.hoisted(() => ({
  searchSounds: vi.fn(() => Promise.resolve()),
  readVideoLink: vi.fn<(text: string) => Promise<VideoLinkView | null>>(),
  addVideoSound:
    vi.fn<
      (request: AddVideoSoundRequest, onProgress: (progress: VideoSoundProgress) => void) => Promise<EditResponse>
    >(),
  stopSoundWork: vi.fn(() => Promise.resolve()),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn(), dismissGroup: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));
vi.mock("./playback.svelte", () => ({ playback: { pause: vi.fn() }, previewGainOf: () => 1 }));

const page = { body: {}, activeElement: null as unknown, querySelector: vi.fn<() => unknown>() };
vi.stubGlobal("document", page);
afterAll(() => vi.unstubAllGlobals());

const { editor } = await import("./editor.svelte");
const { soundSearch } = await import("./soundSearch.svelte");
const { videoSounds } = await import("./videoSounds.svelte");

const OPENING = 4;
const LINK = "https://youtu.be/aqz-KE-bpKQ";
const SOUND_ID = "youtube:aqz-KE-bpKQ";
const FILE = "D:\\Films\\Trip - Sounds\\Song - Me.mp3";

function viewAt(revision: number, openingIdentity = OPENING, clipIds: number[] = []): ProjectView {
  return {
    openingIdentity,
    revision,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 1000,
    media: [{ id: 3, filePath: FILE }],
    tracks: [{ clips: clipIds.map((id) => ({ id, mediaId: 3 })) }],
    undoLabel: "addFoundSound",
    redoLabel: null,
  } as unknown as ProjectView;
}

function pendingAddition() {
  let resolve: (response: EditResponse) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  let report: (progress: VideoSoundProgress) => void = () => undefined;
  backend.addVideoSound.mockImplementationOnce((_, onProgress) => {
    report = onProgress;
    return new Promise((onResolve, onReject) => {
      resolve = onResolve;
      reject = onReject;
    });
  });
  return {
    add: () => resolve({ view: viewAt(1, OPENING, [1, 7]), outcome: { createdClipIds: [7], notices: [] } }),
    fail: (code: string) => reject({ code, details: "", fileName: null }),
    report: (progress: VideoSoundProgress) => report(progress),
  };
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const lastRequest = () => backend.addVideoSound.mock.calls.at(-1)?.[0];

beforeEach(async () => {
  vi.clearAllMocks();
  editor.showProject(viewAt(0, OPENING + 1));
  editor.showProject(viewAt(0, OPENING, [1]));
  editor.playheadTicks = 500;
  editor.selectedClipIds = [1];
  page.activeElement = null;
  page.querySelector.mockReturnValue({});
  backend.readVideoLink.mockResolvedValue({ soundId: SOUND_ID, toolDownloadBytes: null });
  soundSearch.type("");
  soundSearch.type(LINK);
  await settled();
});

it("reads a link instead of searching for it", async () => {
  expect(videoSounds.typed).toEqual({ text: LINK, video: { soundId: SOUND_ID, toolDownloadBytes: null } });
  soundSearch.search();
  soundSearch.chooseKind("effects");
  expect(backend.searchSounds).not.toHaveBeenCalled();
  expect(backend.readVideoLink).toHaveBeenCalledOnce();

  backend.readVideoLink.mockResolvedValue(null);
  soundSearch.type("https://example.com/song");
  await settled();
  expect(videoSounds.typed?.video).toBeNull();
  soundSearch.search("rain");
  expect(videoSounds.typed).toBeNull();
  expect(backend.searchSounds).toHaveBeenCalledOnce();
  soundSearch.chooseKind("music");
});

it("adds the sound at the playhead, then says where its file is", async () => {
  const addition = pendingAddition();
  const added = soundSearch.addVideo();
  await settled();
  editor.playheadTicks = 900;
  expect(lastRequest()).toEqual({ link: LINK, startTicks: 500, openingIdentity: OPENING, tool: "asItIs" });
  addition.report({ type: "found", title: "Song", needsCredit: false });
  addition.report({ type: "converting", fraction: 0.5 });
  expect(videoSounds.additions[SOUND_ID]).toMatchObject({
    title: "Song",
    progress: { type: "converting", fraction: 0.5 },
    failure: null,
  });
  addition.add();
  await added;
  expect(videoSounds.additions).toEqual({});
  expect(editor.selectedClipIds).toEqual([7]);
  expect(soundSearch.query).toBe("");
  const message = String(toasts.show.mock.calls[0]?.[0].message);
  expect(message).toContain("Song");
  expect(message).toContain("Trip - Sounds");
  // An event may come after the answer.
  addition.report({ type: "converting", fraction: 1 });
  expect(videoSounds.additions).toEqual({});
});

it("leaves the selection to someone who went on working", async () => {
  const addition = pendingAddition();
  const added = soundSearch.addVideo();
  await settled();
  editor.selectedClipIds = [];
  soundSearch.type("rain");
  addition.add();
  await added;
  expect(editor.selectedClipIds).toEqual([]);
  expect(soundSearch.query).toBe("rain");
});

it("downloads the programs only from the button that says so", async () => {
  backend.readVideoLink.mockResolvedValue({ soundId: SOUND_ID, toolDownloadBytes: 24_000_000 });
  soundSearch.type("");
  soundSearch.type(LINK);
  await settled();
  const addition = pendingAddition();
  const added = soundSearch.addVideo();
  await settled();
  expect(lastRequest()?.tool).toBe("mayDownload");
  addition.fail("videoToolRefused");
  await added;
  expect(videoSounds.additions[SOUND_ID]?.failure?.code).toBe("videoToolRefused");
  // Said in the card: no notice repeats it.
  expect(toasts.show).not.toHaveBeenCalled();
});

it("puts the link back in the field when trying again needs a download", async () => {
  const addition = pendingAddition();
  const failed = soundSearch.addVideo();
  await settled();
  soundSearch.type("rain");
  addition.fail("soundSearchOffline");
  await failed;
  const left = videoSounds.additions[SOUND_ID]!;
  backend.addVideoSound.mockClear();
  backend.readVideoLink.mockResolvedValue({ soundId: SOUND_ID, toolDownloadBytes: 24_000_000 });
  await soundSearch.retryVideo(left);
  await settled();
  // The card is there again, with the button that says what is downloaded.
  expect(soundSearch.query).toBe(LINK);
  expect(videoSounds.typed?.video?.toolDownloadBytes).toBe(24_000_000);
  expect(backend.addVideoSound).not.toHaveBeenCalled();

  soundSearch.type("rain");
  backend.readVideoLink.mockResolvedValue({ soundId: SOUND_ID, toolDownloadBytes: null });
  const second = pendingAddition();
  const added = soundSearch.retryVideo(left);
  await settled();
  expect(lastRequest()?.tool).toBe("asItIs");
  second.add();
  await added;
  expect(videoSounds.additions).toEqual({});
});

it("offers the latest yt-dlp when the one there does not read the video", async () => {
  const first = pendingAddition();
  const failed = soundSearch.addVideo();
  await settled();
  first.fail("videoToolOutdated");
  await failed;
  editor.playheadTicks = 900;
  const second = pendingAddition();
  const added = soundSearch.addVideo();
  await settled();
  // Where it was asked for.
  expect(lastRequest()).toMatchObject({ tool: "update", startTicks: 500 });
  second.add();
  await added;
  expect(videoSounds.additions).toEqual({});
});

it("says why it failed when the tab is closed", async () => {
  page.querySelector.mockReturnValue(null);
  const addition = pendingAddition();
  const added = soundSearch.addVideo();
  await settled();
  addition.fail("videoUnavailable");
  await added;
  expect(toasts.show).toHaveBeenCalledOnce();
});

it("stops, and asks again only once the back end let go", async () => {
  const first = pendingAddition();
  const stopped = soundSearch.addVideo();
  await settled();
  videoSounds.giveUp(SOUND_ID);
  expect(videoSounds.additions).toEqual({});
  expect(backend.stopSoundWork).toHaveBeenCalledWith({ type: "adding", soundId: SOUND_ID });
  const second = pendingAddition();
  const added = soundSearch.addVideo();
  await settled();
  expect(backend.addVideoSound).toHaveBeenCalledOnce();
  first.fail("superseded");
  await stopped;
  await settled();
  expect(backend.addVideoSound).toHaveBeenCalledTimes(2);
  expect(videoSounds.additions[SOUND_ID]?.failure).toBeNull();
  second.add();
  await added;
});

it("forgets everything when the project is left", async () => {
  const addition = pendingAddition();
  const added = soundSearch.addVideo();
  await settled();
  editor.showProject(viewAt(0, OPENING + 1, [1]));
  expect(videoSounds.additions).toEqual({});
  addition.fail("superseded");
  await added;
  expect(toasts.show).not.toHaveBeenCalled();
});

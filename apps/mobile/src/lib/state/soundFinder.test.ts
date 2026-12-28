// *Music and sounds* on the phone: what a tap adds, what is heard, and what a
// sound that lands does to the screen. The back end and the player are the test's.

import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";

import type {
  AddFoundSoundRequest,
  AddVideoSoundRequest,
  EditResponse,
  FoundSound,
  ProjectView,
  SoundAdditionProgress,
  SoundSearchEvent,
  SoundSearchRequest,
  SoundWork,
  VideoLinkView,
  VideoSoundProgress,
} from "$desktop/api/types";
import { soundNoticesFor } from "$desktop/sounds/soundSearch";

const backend = vi.hoisted(() => ({
  searchSounds: vi.fn<(request: SoundSearchRequest, onEvent: (event: SoundSearchEvent) => void) => Promise<void>>(),
  listenToSound: vi.fn<(soundId: string) => Promise<ArrayBuffer>>(),
  addFoundSound:
    vi.fn<
      (request: AddFoundSoundRequest, onProgress: (progress: SoundAdditionProgress) => void) => Promise<EditResponse>
    >(),
  readVideoLink: vi.fn<(text: string) => Promise<VideoLinkView | null>>(),
  addVideoSound:
    vi.fn<
      (request: AddVideoSoundRequest, onProgress: (progress: VideoSoundProgress) => void) => Promise<EditResponse>
    >(),
  stopSoundWork: vi.fn<(work: SoundWork) => Promise<void>>(),
}));
const hapticTick = vi.hoisted(() => vi.fn());

vi.mock("../api/editorBackend", () => backend);
vi.mock("../gestures/haptics", () => ({ hapticTick }));

/** The page's player, silent: what it plays, and whether it was stopped. */
const players: FakeAudio[] = [];
class FakeAudio extends EventTarget {
  src = "";
  volume = 1;
  currentTime = 0;
  duration = 10;
  isPaused = true;

  constructor() {
    super();
    players.push(this);
  }

  play(): Promise<void> {
    this.isPaused = false;
    return Promise.resolve();
  }

  pause(): void {
    this.isPaused = true;
  }

  removeAttribute(): void {
    this.src = "";
  }
}
vi.stubGlobal("Audio", FakeAudio);
const clock = vi.spyOn(performance, "now");
afterAll(() => vi.unstubAllGlobals());

const { SoundFinder } = await import("./soundFinder.svelte");
const { translateDesktopText } = await import("../i18n/translate");

const SECOND = 705_600_000;
const OPENING = 4;
const NEW_CLIP = 7;
const MUSIC = {
  id: "music",
  title: "Epic Unease",
  author: "Kevin MacLeod",
  kind: "music",
  use: "credit",
  durationSeconds: 38,
} as FoundSound;
const EFFECT = { ...MUSIC, id: "effect", title: "Door", kind: "effects", use: "free" } as FoundSound;

function viewAt(revision: number, openingIdentity = OPENING): ProjectView {
  return {
    openingIdentity,
    revision,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 10 * SECOND,
    tracks: [],
  } as unknown as ProjectView;
}

/** An editor at rest on a ten-second project, at two seconds. */
function editorAtRest() {
  const host = {
    view: viewAt(0) as ProjectView | null,
    playheadTicks: 2 * SECOND,
    isPlaying: false,
    selectedClipId: null as number | null,
    isWorkingOnClip: false,
    notice: null as string | null,
    failure: null as string | null,
    pause: vi.fn(),
    select: vi.fn((clipId: number | null) => {
      host.selectedClipId = clipId;
    }),
    addMusic: vi.fn(() => Promise.resolve()),
    acceptAnalysisView: vi.fn((view: ProjectView) => {
      host.view = view;
    }),
  };
  const finder = new SoundFinder(host);
  finder.open();
  return { host, finder };
}

/** An addition whose end and progress the test decides. */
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
  const landAtOnce = () => resolve({ view: viewAt(1), outcome: { createdClipIds: [NEW_CLIP], notices: [] } });
  return {
    land: () => {
      waitABit();
      landAtOnce();
    },
    landAtOnce,
    fail: (code: string) => reject({ code, details: "", fileName: null }),
    report: (receivedBytes: number, totalBytes: number | null) => report({ receivedBytes, totalBytes }),
  };
}

/** A search whose answers the test gives. */
function pendingSearch() {
  let send: (event: SoundSearchEvent) => void = () => undefined;
  let end: () => void = () => undefined;
  backend.searchSounds.mockImplementationOnce((_, onEvent) => {
    send = onEvent;
    return new Promise((resolve) => (end = resolve));
  });
  return { send: (event: SoundSearchEvent) => send(event), end: () => end() };
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

/** A moment later: a tap now is not the second of a double tap. */
function waitABit(): void {
  clock.mockReturnValue(clock() + 1_000);
}

beforeEach(() => {
  vi.clearAllMocks();
  players.length = 0;
  clock.mockReturnValue(1_000);
  backend.searchSounds.mockResolvedValue(undefined);
  backend.stopSoundWork.mockResolvedValue(undefined);
  backend.listenToSound.mockResolvedValue(new ArrayBuffer(8));
});

describe("looking for sounds", () => {
  it("shows what is sent before any search, then the rows as they come", async () => {
    const { finder } = editorAtRest();
    expect(soundNoticesFor(finder.results).showsPrivacy).toBe(true);
    const search = pendingSearch();
    finder.search("épique");
    await settled();
    expect(backend.searchSounds.mock.calls[0]?.[0]).toEqual({ query: "épique", kind: "music", showsRestricted: false, page: 1 });
    expect(finder.results.isSearching).toBe(true);
    search.send({ type: "results", sounds: [MUSIC] });
    expect(finder.results.sounds).toEqual([MUSIC]);
    search.send({ type: "done", hasMore: true, mayBeKnownSong: false });
    expect(finder.results).toMatchObject({ isSearching: false, hasMore: true, trouble: null });
  });

  it("says that there is no connection, or that one site is silent, beside what the others found", () => {
    const { finder } = editorAtRest();
    const search = pendingSearch();
    finder.search("rain");
    search.send({ type: "sourceFailed", source: "wikimediaCommons", reason: "busy", details: "" });
    search.send({ type: "results", sounds: [EFFECT] });
    expect(finder.results).toMatchObject({ trouble: "sourceSilent", sounds: [EFFECT] });
    search.send({ type: "sourceFailed", source: "internetArchive", reason: "offline", details: "" });
    expect(finder.results.trouble).toBe("offline");
  });

  it("ignores what an earlier search still sends", () => {
    const { finder } = editorAtRest();
    const first = pendingSearch();
    finder.search("rain");
    const second = pendingSearch();
    finder.chooseKind("effects");
    first.send({ type: "results", sounds: [MUSIC] });
    expect(finder.results.sounds).toEqual([]);
    second.send({ type: "results", sounds: [EFFECT] });
    expect(finder.results).toMatchObject({ kind: "effects", query: "rain", sounds: [EFFECT] });
  });

  it("keeps its list when opened again, and forgets it with the project", () => {
    const { finder } = editorAtRest();
    const search = pendingSearch();
    finder.search("rain");
    search.send({ type: "results", sounds: [EFFECT] });
    finder.close();
    finder.open();
    expect(finder.results.sounds).toEqual([EFFECT]);
    finder.forget();
    expect(finder).toMatchObject({ isOpen: false, query: "" });
    expect(finder.results.sounds).toEqual([]);
  });

  it("gives the phone's own sounds to the file picker", () => {
    const { host, finder } = editorAtRest();
    finder.chooseFromPhone();
    expect(finder.isOpen).toBe(false);
    expect(host.addMusic).toHaveBeenCalledOnce();
  });
});

describe("listening to sounds", () => {
  it("plays one at a time, the project paused", async () => {
    const { host, finder } = editorAtRest();
    host.pause.mockClear();
    finder.toggleListening(MUSIC);
    expect(finder.listening).toMatchObject({ soundId: "music", state: "loading" });
    await settled();
    expect(host.pause).toHaveBeenCalledOnce();
    expect(finder.listening).toMatchObject({ soundId: "music", state: "playing" });
    finder.toggleListening(EFFECT);
    await settled();
    expect(players.map((player) => player.isPaused)).toEqual([true, false]);
    finder.toggleListening(EFFECT);
    expect(finder.listening).toBeNull();
    expect(players.every((player) => player.isPaused)).toBe(true);
  });

  it("stops when the sheet closes, the app is left or the sound is added", async () => {
    const endings: Array<[string, (finder: InstanceType<typeof SoundFinder>) => void]> = [
      ["the sheet closes", (finder) => finder.close()],
      ["the app is left", (finder) => finder.stopListening()],
      ["another project", (finder) => finder.forget()],
      ["it is added", (finder) => finder.toggleAdding(MUSIC)],
      ["other words", (finder) => finder.type("rain")],
    ];
    for (const [what, end] of endings) {
      players.length = 0;
      pendingAddition();
      const { finder } = editorAtRest();
      finder.toggleListening(MUSIC);
      await settled();
      end(finder);
      expect(finder.listening, what).toBeNull();
      expect(players[0]?.isPaused, what).toBe(true);
      finder.forget();
      backend.addFoundSound.mockReset();
    }
  });

  it("says so when a sound cannot be heard, and nothing when another took its place", async () => {
    const { host, finder } = editorAtRest();
    backend.listenToSound.mockRejectedValueOnce({ code: "soundSourceBusy", details: "", fileName: null });
    finder.toggleListening(MUSIC);
    await settled();
    expect(finder.listening).toBeNull();
    expect(host.failure).toBe(translateDesktopText("error.soundSourceBusy"));
  });
});

describe("adding a sound", () => {
  it("puts it where the playhead was at the tap, closes the sheet and selects it", async () => {
    const { host, finder } = editorAtRest();
    const addition = pendingAddition();
    finder.toggleAdding(EFFECT);
    expect(backend.addFoundSound.mock.calls[0]?.[0]).toEqual({
      soundId: "effect",
      startTicks: 2 * SECOND,
      openingIdentity: OPENING,
    });
    expect(finder.isDownloading).toBe(true);
    addition.report(30, 120);
    expect(finder.additions["effect"]?.progress).toBe(0.25);
    expect(finder.downloadFraction).toBe(0.25);
    addition.report(30, null);
    expect(finder.downloadFraction).toBeNull();
    addition.land();
    await settled();
    expect(finder).toMatchObject({ isOpen: false, isDownloading: false, additions: {} });
    expect(host.select).toHaveBeenCalledWith(NEW_CLIP);
    expect(hapticTick).toHaveBeenCalledOnce();
    expect(host.notice).toBeNull();
    // An event may come after the answer.
    addition.report(120, 120);
    expect(finder.additions).toEqual({});
  });

  it("says that the author must be credited", async () => {
    const { host, finder } = editorAtRest();
    const addition = pendingAddition();
    finder.toggleAdding(MUSIC);
    addition.land();
    await settled();
    expect(host.notice).toBe(translateDesktopText("sounds.addedWithCredit"));
  });

  it("starts music with the video when everything has played, and an effect where it is asked", async () => {
    const lastFrame = 10 * SECOND - SECOND / 30;
    const { host, finder } = editorAtRest();
    host.playheadTicks = lastFrame;
    pendingAddition();
    finder.toggleAdding(MUSIC);
    pendingAddition();
    finder.toggleAdding(EFFECT);
    expect(backend.addFoundSound.mock.calls.map(([request]) => request.startTicks)).toEqual([0, lastFrame]);
  });

  it("leaves the screen alone when the user turned to something else", async () => {
    const turns: Array<[string, (host: ReturnType<typeof editorAtRest>["host"], finder: InstanceType<typeof SoundFinder>) => void]> = [
      ["the list scrolled", (_, finder) => finder.noteTouch()],
      ["another sound listened to", (_, finder) => finder.toggleListening(MUSIC)],
      ["other words", (_, finder) => finder.type("rain")],
      ["the sheet closed", (_, finder) => finder.close()],
      ["the playhead moved", (host) => (host.playheadTicks = 5 * SECOND)],
      ["a clip selected", (host) => (host.selectedClipId = 3)],
      ["a sheet open on a clip", (host) => (host.isWorkingOnClip = true)],
      ["the video playing", (host) => (host.isPlaying = true)],
    ];
    for (const [what, turn] of turns) {
      const { host, finder } = editorAtRest();
      const addition = pendingAddition();
      finder.toggleAdding(EFFECT);
      turn(host, finder);
      const wasOpen = finder.isOpen;
      addition.land();
      await settled();
      expect(host.view?.revision, what).toBe(1);
      expect(host.select, what).not.toHaveBeenCalled();
      expect(finder.isOpen, what).toBe(wasOpen);
      expect(host.notice, what).toBe(translateDesktopText("sounds.added", { title: EFFECT.title }));
      finder.forget();
    }
  });

  it("takes a double tap for one tap, and a later one as a wish to stop", async () => {
    const { host, finder } = editorAtRest();
    const addition = pendingAddition();
    finder.toggleAdding(MUSIC);
    finder.toggleAdding(MUSIC);
    expect(backend.addFoundSound).toHaveBeenCalledOnce();
    expect(finder.isDownloading).toBe(true);
    waitABit();
    finder.toggleAdding(MUSIC);
    expect(backend.stopSoundWork).toHaveBeenCalledWith({ type: "adding", soundId: "music" });
    addition.fail("superseded");
    await settled();
    expect(finder.additions).toEqual({});
    expect(host.failure).toBeNull();
    expect(host.notice).toBeNull();
  });

  it("stays open until a double tap is over, for a sound already on the phone", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout"] });
    try {
      const { host, finder } = editorAtRest();
      const addition = pendingAddition();
      finder.toggleAdding(EFFECT);
      addition.landAtOnce();
      await vi.advanceTimersByTimeAsync(499);
      expect(host.view?.revision).toBe(1);
      expect(finder.isOpen).toBe(true);
      // The second tap: it neither stops the sound nor adds it again.
      finder.toggleAdding(EFFECT);
      await vi.advanceTimersByTimeAsync(1);
      expect(finder.isOpen).toBe(false);
      expect(host.select).toHaveBeenCalledWith(NEW_CLIP);
      expect(backend.addFoundSound).toHaveBeenCalledOnce();
      expect(backend.stopSoundWork).not.toHaveBeenCalledWith({ type: "adding", soundId: "effect" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("stops a download once for a double tap on its ring", () => {
    const { finder } = editorAtRest();
    pendingAddition();
    finder.toggleAdding(EFFECT);
    waitABit();
    finder.toggleAdding(EFFECT);
    finder.toggleAdding(EFFECT);
    expect(finder.additions).toEqual({});
    expect(backend.addFoundSound).toHaveBeenCalledOnce();
  });

  it("adds a sound again only once the back end let go of it", async () => {
    const { finder } = editorAtRest();
    const stopped = pendingAddition();
    finder.toggleAdding(EFFECT);
    waitABit();
    finder.toggleAdding(EFFECT);
    const second = pendingAddition();
    waitABit();
    finder.toggleAdding(EFFECT);
    await settled();
    expect(backend.addFoundSound).toHaveBeenCalledOnce();
    stopped.fail("superseded");
    await settled();
    expect(backend.addFoundSound).toHaveBeenCalledTimes(2);
    second.land();
    await settled();
    expect(finder.isOpen).toBe(false);
  });

  it("goes on after a download stopped, to where the sound was asked for", async () => {
    const { host, finder } = editorAtRest();
    const addition = pendingAddition();
    finder.toggleAdding(MUSIC);
    finder.close();
    addition.fail("soundDownloadStopped");
    await settled();
    expect(host.notice).toBe(translateDesktopText("sounds.downloadStoppedNotice", { title: MUSIC.title }));
    expect(finder.isDownloading).toBe(false);
    // Another list is shown meanwhile: the sound keeps a row of its own.
    expect(finder.additionsWithoutRow).toMatchObject([{ sound: MUSIC, hasStopped: true }]);
    host.playheadTicks = 0;
    pendingAddition();
    finder.open();
    waitABit();
    finder.toggleAdding(MUSIC);
    expect(backend.addFoundSound.mock.calls[1]?.[0].startTicks).toBe(2 * SECOND);
    expect(finder.additions["music"]).toMatchObject({ hasStopped: false });
  });

  it("says that a download stopped with the sheet open too: its row may be scrolled away", async () => {
    const { host, finder } = editorAtRest();
    const addition = pendingAddition();
    finder.toggleAdding(MUSIC);
    addition.fail("soundDownloadStopped");
    await settled();
    expect(finder.isOpen).toBe(true);
    expect(host.notice).toBe(translateDesktopText("sounds.downloadStoppedNotice", { title: MUSIC.title }));
  });

  it("starts with the video when it was cut before the moment asked, once the download goes on", async () => {
    for (const sound of [MUSIC, EFFECT]) {
      const { host, finder } = editorAtRest();
      const addition = pendingAddition();
      finder.toggleAdding(sound);
      addition.fail("soundDownloadStopped");
      await settled();
      host.view = { ...viewAt(1), durationTicks: SECOND };
      waitABit();
      pendingAddition();
      finder.toggleAdding(sound);
      expect(backend.addFoundSound.mock.lastCall?.[0].startTicks, sound.id).toBe(0);
      finder.forget();
    }
  });

  it("explains a sound refused, and forgets one that no longer has its project", async () => {
    const { host, finder } = editorAtRest();
    const refused = pendingAddition();
    finder.toggleAdding(MUSIC);
    refused.fail("soundRefused");
    await settled();
    expect(host.failure).toBe(translateDesktopText("error.soundRefused"));
    expect(finder.additions).toEqual({});

    host.failure = null;
    const left = pendingAddition();
    waitABit();
    finder.toggleAdding(MUSIC);
    finder.forget();
    left.fail("superseded");
    await settled();
    expect(host.failure).toBeNull();
    expect(finder.isDownloading).toBe(false);
  });
});

describe("the link of a video", () => {
  const LINK = "https://youtu.be/aqz-KE-bpKQ?si=shared";
  const SOUND_ID = "youtube:aqz-KE-bpKQ";

  /** The addition of a video whose end and progress the test decides. */
  function pendingVideo() {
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
      land: () => resolve({ view: viewAt(1), outcome: { createdClipIds: [NEW_CLIP], notices: [] } }),
      fail: (code: string) => reject({ code, details: "", fileName: null }),
      report: (progress: VideoSoundProgress) => report(progress),
    };
  }

  /** The sheet with the link in its field, known for what it is. */
  async function linkTyped() {
    const atRest = editorAtRest();
    atRest.finder.type(LINK);
    await settled();
    return atRest;
  }

  const lastRequest = () => backend.addVideoSound.mock.lastCall?.[0];

  beforeEach(() => {
    // An addition stopped before it was asked for leaves its answer to the next test.
    backend.addVideoSound.mockReset();
    backend.readVideoLink.mockResolvedValue({ soundId: SOUND_ID, toolDownloadBytes: null });
  });

  it("is no search, and is sent to nobody", async () => {
    const { finder } = await linkTyped();
    finder.search();
    expect(finder.videos.typed).toEqual({ text: LINK, video: { soundId: SOUND_ID, toolDownloadBytes: null } });
    expect(backend.searchSounds).not.toHaveBeenCalled();
    expect(backend.addVideoSound).not.toHaveBeenCalled();
    finder.search("rain");
    expect(finder.videos.typed).toBeNull();
    expect(backend.searchSounds).toHaveBeenCalledOnce();
  });

  it("takes the place of what was found", async () => {
    const { finder } = editorAtRest();
    const search = pendingSearch();
    finder.search("rain");
    search.send({ type: "results", sounds: [EFFECT] });
    finder.type(LINK);
    expect(finder.results).toMatchObject({ query: "", sounds: [], isSearching: false });
  });

  it("adds its sound where the playhead is, and turns to it when it lands", async () => {
    const { host, finder } = await linkTyped();
    const video = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    await settled();
    expect(lastRequest()).toEqual({ link: LINK, startTicks: 2 * SECOND, openingIdentity: OPENING, tool: "asItIs" });
    expect(finder).toMatchObject({ downloadCount: 1, downloadFraction: null });
    video.report({ type: "found", title: "Song", needsCredit: false });
    video.report({ type: "downloading", receivedBytes: 50, totalBytes: 100 });
    expect(finder.downloadFraction).toBe(0.25);
    video.report({ type: "converting", fraction: 0.5 });
    expect(finder.downloadFraction).toBe(0.75);
    waitABit();
    video.land();
    await settled();
    expect(host.select).toHaveBeenCalledWith(NEW_CLIP);
    expect(hapticTick).toHaveBeenCalledOnce();
    expect(finder).toMatchObject({ isOpen: false, isDownloading: false, query: "" });
    expect(finder.videos).toMatchObject({ typed: null, additions: {} });
    // Its clip is there, chosen: nothing more to say.
    expect(host.notice).toBeNull();
  });

  it("says that a video under a free licence owes a credit", async () => {
    const { host, finder } = await linkTyped();
    const video = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    await settled();
    video.report({ type: "found", title: "Bunny", needsCredit: true });
    waitABit();
    video.land();
    await settled();
    expect(host.notice).toBe(translateDesktopText("sounds.addedWithCredit"));
  });

  it("only says that it is there when the user went on with something else", async () => {
    const { host, finder } = await linkTyped();
    const video = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    await settled();
    video.report({ type: "found", title: "Song", needsCredit: false });
    finder.type("rain");
    waitABit();
    video.land();
    await settled();
    expect(host.select).not.toHaveBeenCalled();
    expect(finder).toMatchObject({ isOpen: true, query: "rain" });
    expect(host.notice).toBe(translateDesktopText("sounds.added", { title: "Song" }));
  });

  it("does not take the end of a double tap for a wish to stop", async () => {
    const { finder } = await linkTyped();
    pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    finder.giveUpVideo(SOUND_ID);
    expect(finder.isDownloading).toBe(true);
    waitABit();
    finder.giveUpVideo(SOUND_ID);
    expect(finder.isDownloading).toBe(false);
    await settled();
    // Stopped before it was asked for.
    expect(backend.addVideoSound).not.toHaveBeenCalled();
    expect(backend.stopSoundWork).toHaveBeenLastCalledWith({ type: "adding", soundId: SOUND_ID });
  });

  it("keeps why it failed beside the button that tries again, where it was asked for", async () => {
    const { host, finder } = await linkTyped();
    const first = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    await settled();
    first.fail("soundSearchOffline");
    await settled();
    expect(finder.videos.additions[SOUND_ID]?.failure?.code).toBe("soundSearchOffline");
    expect(host.failure).toBeNull();
    // Another search: the video keeps a row of its own.
    expect(finder.videos.withoutCard).toEqual([]);
    finder.type("rain");
    expect(finder.videos.withoutCard).toHaveLength(1);
    host.playheadTicks = 0;
    waitABit();
    const second = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    await settled();
    expect(lastRequest()?.startTicks).toBe(2 * SECOND);
    expect(finder.isDownloading).toBe(true);
    second.fail("superseded");
    await settled();
    expect(finder.videos.additions).toEqual({});
    expect(host.failure).toBeNull();
  });

  it("says why it failed while other sounds are looked for: its row may be scrolled away", async () => {
    const { host, finder } = await linkTyped();
    const video = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    await settled();
    finder.type("rain");
    video.fail("soundSearchOffline");
    await settled();
    expect(host.failure).not.toBeNull();
    expect(finder.videos.withoutCard).toHaveLength(1);
  });

  it("says why it failed when the sheet is closed", async () => {
    const { host, finder } = await linkTyped();
    const video = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    finder.close();
    await settled();
    video.fail("videoUnavailable");
    await settled();
    expect(host.failure).toBe(translateDesktopText("error.videoUnavailable"));
  });

  it("is forgotten with its project, whatever still comes", async () => {
    const { host, finder } = await linkTyped();
    const video = pendingVideo();
    finder.addVideo(SOUND_ID, LINK);
    await settled();
    host.view = viewAt(0, OPENING + 1);
    finder.forget();
    expect(finder.videos).toMatchObject({ typed: null, additions: {} });
    video.fail("superseded");
    await settled();
    expect(host).toMatchObject({ failure: null, notice: null });
    expect(host.select).not.toHaveBeenCalled();
  });
});

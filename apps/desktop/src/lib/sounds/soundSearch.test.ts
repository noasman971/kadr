import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { FoundSound, SoundSearchEvent, SoundSearchRequest } from "../api/types";
import { englishMessages } from "../i18n/messages.en";
import { frenchMessages } from "../i18n/messages.fr";
import {
  LAST_EVENTS_DELAY_IN_MILLISECONDS,
  noSoundResults,
  NOTHING_FOUND_MESSAGES,
  resultsAfter,
  searchableWords,
  SEARCH_DELAY_IN_MILLISECONDS,
  shortAuthorName,
  SOUND_SUGGESTIONS,
  soundLengthText,
  soundNoticesFor,
  SoundSearcher,
  type SoundResults,
} from "./soundSearch";

function sound(id: string): FoundSound {
  return {
    id,
    title: `Title ${id}`,
    author: "Someone",
    durationSeconds: 65,
    sizeBytes: null,
    kind: "music",
    tags: [],
    use: "credit",
    licenceName: "CC BY 4.0",
    licenceUrl: "https://creativecommons.org/licenses/by/4.0/",
    pageUrl: "https://archive.org/details/x",
    source: "internetArchive",
  };
}

const DONE: SoundSearchEvent = { type: "done", hasMore: false, mayBeKnownSong: false };

interface AskedSearch {
  request: SoundSearchRequest;
  send: (event: SoundSearchEvent) => void;
  end: () => void;
  fail: (error: unknown) => void;
}

function searcherOnBench() {
  const asked: AskedSearch[] = [];
  let hasStopped: () => void = () => undefined;
  const stop = vi.fn(() => new Promise<void>((resolve) => (hasStopped = resolve)));
  let shown: SoundResults = noSoundResults("music");
  const searcher = new SoundSearcher(
    (request, onEvent) =>
      new Promise((end, fail) => {
        asked.push({ request, send: onEvent, end, fail });
      }),
    stop,
    (results) => (shown = results),
  );
  return { asked, stop, hasStopped: () => hasStopped(), searcher, shown: () => shown, ids: () => shown.sounds.map((found) => found.id) };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("when a search starts", () => {
  it("waits for the last letter", () => {
    const { asked, searcher } = searcherOnBench();
    searcher.searchSoon("lo", "music", false);
    vi.advanceTimersByTime(SEARCH_DELAY_IN_MILLISECONDS - 1);
    searcher.searchSoon("lofi", "music", false);
    vi.advanceTimersByTime(SEARCH_DELAY_IN_MILLISECONDS - 1);
    expect(asked).toHaveLength(0);
    vi.advanceTimersByTime(1);
    expect(asked.map((search) => search.request)).toEqual([
      { query: "lofi", kind: "music", showsRestricted: false, page: 1 },
    ]);
  });

  it("starts at once with Enter, and not a second time after", () => {
    const { asked, searcher } = searcherOnBench();
    searcher.searchSoon("rain", "effects", false);
    searcher.searchNow("rain", "effects", true);
    vi.runAllTimers();
    expect(asked).toHaveLength(1);
    expect(asked[0]?.request).toMatchObject({ kind: "effects", showsRestricted: true });
  });

  it("needs two letters, and empties the list below", () => {
    const { asked, stop, searcher, shown } = searcherOnBench();
    searcher.searchNow("rain", "music", false);
    asked[0]?.send({ type: "results", sounds: [sound("a")] });
    searcher.searchSoon("r", "music", false);
    vi.runAllTimers();
    expect(asked).toHaveLength(1);
    expect(shown()).toEqual(noSoundResults("music"));
    expect(stop).toHaveBeenCalledOnce();
  });

  it("waits until the back end has stopped the one before", async () => {
    const { asked, hasStopped, searcher } = searcherOnBench();
    searcher.searchNow("rain", "music", false);
    searcher.searchNow("r", "music", false);
    searcher.searchNow("piano", "music", false);
    await vi.advanceTimersByTimeAsync(0);
    expect(asked).toHaveLength(1);
    hasStopped();
    await vi.advanceTimersByTimeAsync(0);
    expect(asked[1]?.request.query).toBe("piano");
  });

  it("reads the words without the spaces around", () => {
    expect(searchableWords("  piano   triste ")).toBe("piano triste");
    expect(searchableWords(" a ")).toBeNull();
    expect(searchableWords("   ")).toBeNull();
  });
});

describe("what a search shows", () => {
  it("ignores what an earlier search still sends", () => {
    const { asked, searcher, ids, shown } = searcherOnBench();
    searcher.searchNow("lofi", "music", false);
    searcher.searchNow("piano", "music", false);
    asked[1]?.send({ type: "results", sounds: [sound("b")] });
    asked[0]?.send({ type: "results", sounds: [sound("a")] });
    asked[0]?.send(DONE);
    expect(ids()).toEqual(["b"]);
    expect(shown().isSearching).toBe(true);
  });

  it("only adds rows under those shown, and none twice", () => {
    const { asked, searcher, ids } = searcherOnBench();
    searcher.searchNow("lofi", "music", false);
    asked[0]?.send({ type: "results", sounds: [sound("c"), sound("a")] });
    asked[0]?.send({ type: "results", sounds: [sound("b"), sound("a")] });
    expect(ids()).toEqual(["c", "a", "b"]);
    asked[0]?.send({ type: "done", hasMore: true, mayBeKnownSong: false });
    searcher.showMore();
    expect(asked[1]?.request.page).toBe(2);
    expect(ids()).toEqual(["c", "a", "b"]);
    asked[1]?.send({ type: "results", sounds: [sound("d")] });
    asked[1]?.send(DONE);
    searcher.showMore();
    expect(asked).toHaveLength(2);
    expect(ids()).toEqual(["c", "a", "b", "d"]);
  });

  it("takes events that come after the answer of the search", async () => {
    const { asked, searcher, ids, shown } = searcherOnBench();
    searcher.searchNow("lofi", "music", false);
    asked[0]?.end();
    await vi.advanceTimersByTimeAsync(LAST_EVENTS_DELAY_IN_MILLISECONDS - 1);
    asked[0]?.send({ type: "results", sounds: [sound("a")] });
    asked[0]?.send(DONE);
    expect(ids()).toEqual(["a"]);
    expect(shown().isSearching).toBe(false);
    await vi.runAllTimersAsync();
    expect(asked).toHaveLength(1);
  });

  it("asks again for a search that the one before it ended, and never waits for ever", async () => {
    const { asked, searcher, shown } = searcherOnBench();
    searcher.searchNow("lofi", "music", false);
    asked[0]?.end();
    await vi.runAllTimersAsync();
    expect(asked[1]?.request).toEqual(asked[0]?.request);
    expect(shown().isSearching).toBe(true);
    asked[1]?.end();
    await vi.runAllTimersAsync();
    expect(asked).toHaveLength(2);
    expect(shown().isSearching).toBe(false);
  });

  it("ends when the search itself fails", async () => {
    const { asked, searcher, shown } = searcherOnBench();
    searcher.searchNow("lofi", "music", false);
    asked[0]?.fail(new Error("gone"));
    await vi.runAllTimersAsync();
    expect(shown()).toMatchObject({ isSearching: false, trouble: "sourceSilent" });
  });
});

describe("the sentences around the rows", () => {
  const searched: SoundResults = { ...noSoundResults("music"), query: "lofi", isSearching: false };

  it("says what is sent before the first search only", () => {
    expect(soundNoticesFor(noSoundResults("music"))).toEqual({
      showsPrivacy: true,
      showsNothingFound: false,
      knownSongs: null,
    });
    expect(soundNoticesFor(searched).showsPrivacy).toBe(false);
  });

  it("speaks of known songs at the end, or first when nothing is found for the name of one", () => {
    expect(soundNoticesFor(searched).knownSongs).toBe("bottom");
    const song = { ...searched, mayBeKnownSong: true };
    expect(soundNoticesFor(song).knownSongs).toBe("top");
    // Rows shown never move.
    expect(soundNoticesFor({ ...song, sounds: [sound("a")] }).knownSongs).toBe("bottom");
    expect(soundNoticesFor({ ...searched, isSearching: true }).knownSongs).toBeNull();
    expect(soundNoticesFor({ ...searched, kind: "effects" }).knownSongs).toBeNull();
  });

  it("does not say that nothing exists without a connection", () => {
    const failed: SoundSearchEvent = { type: "sourceFailed", source: "incompetech", reason: "offline", details: "" };
    const busy: SoundSearchEvent = { ...failed, reason: "busy" };
    expect(soundNoticesFor(resultsAfter(searched, busy)).showsNothingFound).toBe(true);
    const offline = resultsAfter(resultsAfter(searched, failed), busy);
    expect(offline.trouble).toBe("offline");
    expect(soundNoticesFor(offline)).toMatchObject({ showsNothingFound: false, knownSongs: null });
  });
});

it("writes lengths as people read them", () => {
  expect(soundLengthText(185.4)).toBe("3:05");
  expect(soundLengthText(0.3)).toBe("0:01");
  expect(soundLengthText(59.8)).toBe("1:00");
  expect(soundLengthText(null)).toBe("");
});

it("names an author in few words", () => {
  expect(shortAuthorName("Kevin MacLeod (incompetech.com)")).toBe("Kevin MacLeod");
  expect(shortAuthorName("USC Sound Effects Library")).toBe("USC Sound Effects Library");
  expect(shortAuthorName("(unknown)")).toBe("(unknown)");
});

it("has every suggestion in both languages", () => {
  const keys = [...SOUND_SUGGESTIONS.music, ...SOUND_SUGGESTIONS.effects, ...Object.values(NOTHING_FOUND_MESSAGES)];
  for (const key of keys) {
    expect(englishMessages[key]).toBeTruthy();
    expect(frenchMessages[key]).toBeTruthy();
  }
});

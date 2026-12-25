// Searching for music and sound effects (docs/ux.md, "Music and sounds"; decision record
// 0156): when a search starts, which answers count, and what the list shows.
// The phone's app imports this file too: no package, no component, no store.

import type { FoundSound, SoundKind, SoundSearchEvent, SoundSearchRequest, SoundUse } from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

/** How long after the last letter a search starts. */
export const SEARCH_DELAY_IN_MILLISECONDS = 400;
/** Shorter words find anything. */
export const SHORTEST_QUERY_LENGTH = 2;

/** One-tap searches: the words shown are the words searched. */
export const SOUND_SUGGESTIONS: Record<SoundKind, readonly MessageKey[]> = {
  music: [
    "sounds.chip.lofi",
    "sounds.chip.hipHop",
    "sounds.chip.epic",
    "sounds.chip.sadPiano",
    "sounds.chip.happy",
    "sounds.chip.electro",
    "sounds.chip.ambient",
  ],
  effects: [
    "sounds.chip.applause",
    "sounds.chip.whoosh",
    "sounds.chip.laughter",
    "sounds.chip.thunder",
    "sounds.chip.rain",
    "sounds.chip.explosion",
  ],
};

/** What each licence asks, in one or two words. */
export const SOUND_USE_LABELS: Record<SoundUse, MessageKey> = {
  free: "sounds.use.free",
  credit: "sounds.use.credit",
  nonCommercial: "sounds.use.nonCommercial",
  shareAlike: "sounds.use.shareAlike",
  nonCommercialShareAlike: "sounds.use.nonCommercialShareAlike",
};

/** Whether using the sound asks to name its author. */
export function needsCredit(sound: FoundSound): boolean {
  return sound.use !== "free";
}

/** A length such as "3:05"; a sound under a second is not "0:00". */
export function soundLengthText(seconds: number | null): string {
  if (seconds === null) {
    return "";
  }
  const wholeSeconds = Math.max(1, Math.round(seconds));
  return `${Math.floor(wholeSeconds / 60)}:${String(wholeSeconds % 60).padStart(2, "0")}`;
}

/** What a search has given so far. */
export interface SoundResults {
  /** The words searched, or "" before any search. */
  query: string;
  kind: SoundKind;
  /** In the order they came: a row never moves under the pointer. */
  sounds: FoundSound[];
  isSearching: boolean;
  hasMore: boolean;
  /** Whether the words look like the name of a known song. */
  mayBeKnownSong: boolean;
  /** Why some results may be missing. */
  trouble: "offline" | "sourceSilent" | null;
}

/** The list before any search. */
export function noSoundResults(kind: SoundKind): SoundResults {
  return {
    query: "",
    kind,
    sounds: [],
    isSearching: false,
    hasMore: false,
    mayBeKnownSong: false,
    trouble: null,
  };
}

/** `results` once `event` has come. */
export function resultsAfter(results: SoundResults, event: SoundSearchEvent): SoundResults {
  switch (event.type) {
    case "results": {
      const known = new Set(results.sounds.map((sound) => sound.id));
      const added = event.sounds.filter((sound) => !known.has(sound.id));
      return { ...results, sounds: [...results.sounds, ...added] };
    }
    case "sourceFailed":
      return {
        ...results,
        // No connection explains a silent site too: it is the one to say.
        trouble: event.reason === "offline" ? "offline" : (results.trouble ?? "sourceSilent"),
      };
    case "done":
      return { ...results, isSearching: false, hasMore: event.hasMore, mayBeKnownSong: event.mayBeKnownSong };
  }
}

/** The words that start a search, or `null` when there are too few letters. */
export function searchableWords(typed: string): string | null {
  const words = typed.trim().replace(/\s+/g, " ");
  return [...words].length >= SHORTEST_QUERY_LENGTH ? words : null;
}

/**
 * Runs the searches of one list: starts them a moment after the last letter,
 * and ignores what an earlier one still sends.
 */
export class SoundSearcher {
  private results: SoundResults = noSoundResults("music");
  private page = 0;
  private showsRestricted = false;
  /** Numbers the searches: only the last one's answers are shown. */
  private searchNumber = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;

  /**
   * `ask` calls the back end; `stop` tells it that nobody waits any more;
   * `show` receives the list each time it changes.
   */
  constructor(
    private readonly ask: (request: SoundSearchRequest, onEvent: (event: SoundSearchEvent) => void) => Promise<void>,
    private readonly stop: () => void,
    private readonly show: (results: SoundResults) => void,
  ) {}

  /** Searches once the user stops typing; too few letters empty the list. */
  searchSoon(typed: string, kind: SoundKind, showsRestricted: boolean): void {
    this.cancelTimer();
    if (searchableWords(typed) === null) {
      this.clear(kind);
      return;
    }
    this.timer = setTimeout(() => this.searchNow(typed, kind, showsRestricted), SEARCH_DELAY_IN_MILLISECONDS);
  }

  /** Searches at once: Enter, a suggestion, another kind of sound. */
  searchNow(typed: string, kind: SoundKind, showsRestricted: boolean): void {
    this.cancelTimer();
    const words = searchableWords(typed);
    if (words === null) {
      this.clear(kind);
      return;
    }
    this.page = 1;
    this.showsRestricted = showsRestricted;
    this.results = { ...noSoundResults(kind), query: words };
    void this.askForPage();
  }

  /** Adds the next results under those there. */
  showMore(): void {
    if (this.results.hasMore && !this.results.isSearching) {
      this.page += 1;
      void this.askForPage();
    }
  }

  /** Empties the list and stops waiting. */
  clear(kind: SoundKind): void {
    this.cancelTimer();
    this.searchNumber += 1;
    if (this.results.isSearching) {
      this.stop();
    }
    this.results = noSoundResults(kind);
    this.show(this.results);
  }

  private async askForPage(): Promise<void> {
    this.searchNumber += 1;
    const searchNumber = this.searchNumber;
    const take = (event: SoundSearchEvent) => {
      if (searchNumber === this.searchNumber) {
        this.results = resultsAfter(this.results, event);
        this.show(this.results);
      }
    };
    this.results = { ...this.results, isSearching: true, hasMore: false, trouble: null };
    this.show(this.results);
    const { query, kind } = this.results;
    try {
      await this.ask({ query, kind, showsRestricted: this.showsRestricted, page: this.page }, take);
    } catch {
      take({ type: "sourceFailed", source: "internetArchive", reason: "busy", details: "" });
    }
    // The answer of a Tauri command may come before its last events: only a
    // search that failed ends here.
    if (searchNumber === this.searchNumber && this.results.trouble !== null && this.results.isSearching) {
      take({ type: "done", hasMore: false, mayBeKnownSong: this.results.mayBeKnownSong });
    }
  }

  private cancelTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }
}

/** Which sentences the list shows around the rows. */
export interface SoundNotices {
  /** Before any search: what is sent, and to whom. */
  showsPrivacy: boolean;
  showsNothingFound: boolean;
  /** Where to say that known songs cannot be provided. */
  knownSongs: "top" | "bottom" | null;
}

export function soundNoticesFor(results: SoundResults): SoundNotices {
  const hasSearched = results.query !== "";
  const isDone = hasSearched && !results.isSearching;
  const isEmpty = results.sounds.length === 0;
  let knownSongs: SoundNotices["knownSongs"] = null;
  if (isDone && results.kind === "music" && results.trouble !== "offline") {
    knownSongs = results.mayBeKnownSong ? "top" : "bottom";
  }
  return {
    showsPrivacy: !hasSearched,
    showsNothingFound: isDone && isEmpty && results.trouble !== "offline",
    knownSongs,
  };
}

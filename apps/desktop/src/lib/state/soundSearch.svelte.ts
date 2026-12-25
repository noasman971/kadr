// The library's *Sounds* tab (docs/ux.md, "Music and sounds"; decision record 0156):
// looking for music and sound effects on the internet, listening to one and
// adding it at the playhead.
//
// The back end fetches the file, then adds it only to the project it was asked
// for (`projectChanged` otherwise): editing goes on meanwhile. What the list
// showed stays when the tab is left and shown again.

import { backend } from "../api/backend";
import { isCommandError, type FoundSound, type SoundAdditionProgress, type SoundKind } from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { SoundListener, type Listening } from "../sounds/soundListener";
import { needsCredit, noSoundResults, SoundSearcher, type SoundResults } from "../sounds/soundSearch";
import { editor } from "./editor.svelte";
import { isSupersededError } from "./errors";
import { playback } from "./playback.svelte";
import { preferences } from "./preferences.svelte";
import { toasts } from "./toasts.svelte";

/** Notices about sounds replace each other. */
const SOUNDS_TOAST_GROUP = "sounds";

/** A sound being added to the project. */
export interface SoundAddition {
  /** 0 to 1, or `null` when the site does not say how large the file is. */
  progress: number | null;
  /** The download stopped in the middle: *Continue* goes on from there. */
  hasStopped: boolean;
}

class SoundSearch {
  /** The words in the field. */
  query = $state("");
  kind = $state<SoundKind>("music");
  /** Whether sounds of limited use are shown too. */
  showsRestricted = $state(false);
  results = $state.raw<SoundResults>(noSoundResults("music"));
  listening = $state.raw<Listening | null>(null);
  /** The sounds being added, by id. */
  additions = $state.raw<Readonly<Record<string, SoundAddition>>>({});

  /** The last addition of each sound: what an earlier one still sends is dropped. */
  private readonly additionNumbers = new Map<string, number>();
  private lastAdditionNumber = 0;

  private readonly searcher = new SoundSearcher(
    (request, onEvent) => backend.searchSounds(request, onEvent),
    () => void backend.stopSoundWork({ type: "search" }),
    (results) => (this.results = results),
  );

  private readonly listener = new SoundListener(
    (soundId) => backend.listenToSound(soundId),
    () => void backend.stopSoundWork({ type: "listening" }),
    (listening) => (this.listening = listening),
    (error) => this.explain(error),
  );

  constructor() {
    // The back end stops the downloads itself.
    editor.onProjectLeft(() => {
      this.listener.stop();
      this.additionNumbers.clear();
      this.additions = {};
    });
  }

  /** The field changed: searches a moment after the last letter. */
  type(query: string): void {
    this.query = query;
    this.listener.stop();
    this.searcher.searchSoon(query, this.kind, this.showsRestricted);
  }

  /** Searches at once: Enter, or a suggestion. */
  search(query: string = this.query): void {
    this.query = query;
    this.listener.stop();
    this.searcher.searchNow(query, this.kind, this.showsRestricted);
  }

  chooseKind(kind: SoundKind): void {
    if (kind !== this.kind) {
      this.kind = kind;
      this.search();
    }
  }

  showRestricted(isShown: boolean): void {
    this.showsRestricted = isShown;
    this.search();
  }

  showMore(): void {
    this.searcher.showMore();
  }

  /** Listens to `sound`, or stops it. */
  toggleListening(sound: FoundSound): void {
    if (this.listening?.soundId === sound.id) {
      this.listener.stop();
      return;
    }
    playback.pause();
    void this.listener.listen(sound.id, sound.durationSeconds, preferences.previewVolume);
  }

  stopListening(): void {
    this.listener.stop();
  }

  /** Adds `sound` at the playhead, or stops its download. */
  toggleAdding(sound: FoundSound): void {
    const addition = this.additions[sound.id];
    if (addition && !addition.hasStopped) {
      this.additionNumbers.delete(sound.id);
      this.setAddition(sound.id, null);
      void backend.stopSoundWork({ type: "adding", soundId: sound.id });
    } else {
      void this.add(sound);
    }
  }

  private async add(sound: FoundSound): Promise<void> {
    const openingIdentity = editor.shownOpeningIdentity();
    if (openingIdentity === null) {
      return;
    }
    const startTicks = editor.playheadTicks;
    this.listener.stop();
    this.lastAdditionNumber += 1;
    const additionNumber = this.lastAdditionNumber;
    this.additionNumbers.set(sound.id, additionNumber);
    this.setAddition(sound.id, { progress: 0, hasStopped: false });
    // Stopped, or the project left: what comes after is about nothing shown.
    const isCurrent = () => this.additionNumbers.get(sound.id) === additionNumber;
    try {
      const response = await backend.addFoundSound({ soundId: sound.id, startTicks, openingIdentity }, (progress) => {
        if (isCurrent()) {
          this.setAddition(sound.id, { progress: fractionOf(progress), hasStopped: false });
        }
      });
      editor.acceptView(response.view);
      if (!isCurrent()) {
        return;
      }
      this.setAddition(sound.id, null);
      editor.selectedClipIds = response.outcome.createdClipIds;
      if (needsCredit(sound)) {
        toasts.show({
          tone: "success",
          group: SOUNDS_TOAST_GROUP,
          message: t("sounds.addedWithCredit"),
          action: editor.undoActionFor(response.view),
        });
      }
    } catch (error) {
      if (!isCurrent()) {
        return;
      }
      const hasStopped = isCommandError(error) && error.code === "soundDownloadStopped";
      this.setAddition(sound.id, hasStopped ? { progress: null, hasStopped } : null);
      if (!hasStopped) {
        this.explain(error);
      }
    }
  }

  private setAddition(soundId: string, addition: SoundAddition | null): void {
    const { [soundId]: _, ...others } = this.additions;
    this.additions = addition === null ? others : { ...others, [soundId]: addition };
  }

  private explain(error: unknown): void {
    if (isSupersededError(error)) {
      return;
    }
    // The page's own player gives no command error: the sound was not readable.
    editor.showError(isCommandError(error) ? error : { code: "soundRefused", details: String(error), fileName: null });
  }
}

function fractionOf(progress: SoundAdditionProgress): number | null {
  return progress.totalBytes ? Math.min(1, progress.receivedBytes / progress.totalBytes) : null;
}

export const soundSearch = new SoundSearch();

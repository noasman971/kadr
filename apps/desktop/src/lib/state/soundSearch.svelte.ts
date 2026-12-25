// The library's *Sounds* tab (docs/ux.md, "Music and sounds"; decision record 0156):
// looking for music and sound effects on the internet, listening to one and
// adding it at the playhead.
//
// The back end fetches the file, then adds it only to the project it was asked
// for (`projectChanged` otherwise): editing goes on meanwhile. What the list
// showed stays when the tab is left and shown again.
//
// A sound lands seconds after it was asked for, while the user may be typing in
// the inspector or cutting clips: it takes the selection only if nothing else
// was done meanwhile (`isStillFollowed`), and a notice says that it is there.

import { backend } from "../api/backend";
import {
  isCommandError,
  type AddFoundSoundRequest,
  type EditResponse,
  type FoundSound,
  type SoundAdditionProgress,
  type SoundKind,
} from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { SoundListener, type Listening } from "../sounds/soundListener";
import { needsCredit, noSoundResults, SoundSearcher, type SoundResults } from "../sounds/soundSearch";
import { blurTool } from "./blurTool.svelte";
import { editor } from "./editor.svelte";
import { isSupersededError } from "./errors";
import { keyColorPicker } from "./keyColorPicker.svelte";
import { playback, previewGainOf } from "./playback.svelte";
import { preferences } from "./preferences.svelte";
import { toasts } from "./toasts.svelte";

/** Notices about sounds replace each other. */
const SOUNDS_TOAST_GROUP = "sounds";
/** The attribute of the *Sounds* tab: what has the focus in it follows the sound asked for. */
const SOUNDS_TAB_SELECTOR = "[data-sounds-tab]";
/** A second click this soon is the end of a double click, not a wish to stop. */
const DOUBLE_CLICK_IN_MILLISECONDS = 500;

/** A sound being added to the project. */
export interface SoundAddition {
  sound: FoundSound;
  /** Where it goes: the playhead when it was asked for. */
  startTicks: number;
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
  /** When each addition running was asked for. */
  private readonly additionStarts = new Map<string, number>();
  /**
   * The last call made for each sound. The back end refuses a sound that it is
   * still adding, even stopped: the next call waits for the end of this one.
   */
  private readonly additionCalls = new Map<string, Promise<unknown>>();

  private readonly searcher = new SoundSearcher(
    (request, onEvent) => backend.searchSounds(request, onEvent),
    () => backend.stopSoundWork({ type: "search" }),
    (results) => (this.results = results),
  );

  private readonly listener = new SoundListener(
    (soundId) => backend.listenToSound(soundId),
    () => backend.stopSoundWork({ type: "listening" }),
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
    void this.listener.listen(sound.id, sound.durationSeconds, listeningVolume());
  }

  /** Listens as loud as the preview, muted with it: call it when that changes. */
  followPreviewVolume(): void {
    this.listener.setVolume(listeningVolume());
  }

  stopListening(): void {
    this.listener.stop();
  }

  /**
   * Adds `sound` at the playhead, or stops its download. One that stopped by
   * itself goes on, to where it was asked for.
   */
  toggleAdding(sound: FoundSound): void {
    const addition = this.additions[sound.id];
    if (!addition || addition.hasStopped) {
      void this.add(sound, addition?.startTicks ?? editor.playheadTicks);
    } else if (performance.now() - (this.additionStarts.get(sound.id) ?? 0) >= DOUBLE_CLICK_IN_MILLISECONDS) {
      this.giveUpAdding(sound.id);
    }
  }

  /** Stops adding a sound, or forgets that its download stopped. */
  giveUpAdding(soundId: string): void {
    const isRunning = this.additions[soundId]?.hasStopped === false;
    this.endAddition(soundId, null);
    toasts.dismissGroup(stoppedNoticeOf(soundId));
    if (isRunning) {
      void backend.stopSoundWork({ type: "adding", soundId });
    }
  }

  private async add(sound: FoundSound, startTicks: number): Promise<void> {
    const openingIdentity = editor.shownOpeningIdentity();
    if (openingIdentity === null) {
      return;
    }
    const selectionBefore = editor.selectedClipIds;
    this.listener.stop();
    this.lastAdditionNumber += 1;
    const additionNumber = this.lastAdditionNumber;
    this.additionNumbers.set(sound.id, additionNumber);
    this.additionStarts.set(sound.id, performance.now());
    const showProgress = (progress: number | null) =>
      this.setAddition(sound.id, { sound, startTicks, progress, hasStopped: false });
    showProgress(0);
    toasts.dismissGroup(stoppedNoticeOf(sound.id));
    // Stopped, or the project left: what comes after is about nothing shown.
    const isCurrent = () => this.additionNumbers.get(sound.id) === additionNumber;
    try {
      const response = await this.callToAdd({ soundId: sound.id, startTicks, openingIdentity }, isCurrent, showProgress);
      if (response === null) {
        return;
      }
      const isFollowed = isStillFollowed(selectionBefore);
      editor.acceptView(response.view);
      if (!isCurrent()) {
        return;
      }
      this.endAddition(sound.id, null);
      if (isFollowed) {
        editor.selectedClipIds = response.outcome.createdClipIds;
      }
      if (needsCredit(sound) || !isFollowed) {
        toasts.show({
          tone: "success",
          group: SOUNDS_TOAST_GROUP,
          message: needsCredit(sound) ? t("sounds.addedWithCredit") : t("sounds.added", { title: sound.title }),
          action: editor.undoActionFor(response.view),
        });
      }
    } catch (error) {
      if (!isCurrent()) {
        return;
      }
      if (isCommandError(error) && error.code === "soundDownloadStopped") {
        this.endAddition(sound.id, { sound, startTicks, progress: null, hasStopped: true });
        this.offerToContinue(sound);
      } else {
        this.endAddition(sound.id, null);
        this.explain(error);
      }
    }
  }

  /** Asks the back end, once it has let go of the sound; `null` if stopped before. */
  private async callToAdd(
    request: AddFoundSoundRequest,
    isCurrent: () => boolean,
    showProgress: (progress: number | null) => void,
  ): Promise<EditResponse | null> {
    const callBefore = this.additionCalls.get(request.soundId);
    if (callBefore) {
      await callBefore;
      if (!isCurrent()) {
        return null;
      }
    }
    const call = backend.addFoundSound(request, (progress) => {
      if (isCurrent()) {
        showProgress(fractionOf(progress));
      }
    });
    const settled = call
      .catch(() => undefined)
      .then(() => {
        if (this.additionCalls.get(request.soundId) === settled) {
          this.additionCalls.delete(request.soundId);
        }
      });
    this.additionCalls.set(request.soundId, settled);
    return call;
  }

  /** The row that says so may be far: another search, another tab, the timeline. */
  private offerToContinue(sound: FoundSound): void {
    toasts.show({
      tone: "info",
      group: stoppedNoticeOf(sound.id),
      message: t("sounds.downloadStoppedNotice", { title: sound.title }),
      action: {
        label: t("sounds.continue"),
        run: () => this.toggleAdding(sound),
        isAvailable: () => this.additions[sound.id]?.hasStopped === true,
      },
    });
  }

  /** Nothing the call still sends counts: its last progress may come after its answer. */
  private endAddition(soundId: string, left: SoundAddition | null): void {
    this.additionNumbers.delete(soundId);
    this.setAddition(soundId, left);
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

/** The group of the notice saying that the download of a sound stopped. */
function stoppedNoticeOf(soundId: string): string {
  return `${SOUNDS_TOAST_GROUP}:${soundId}`;
}

/** As loud as the preview: muted means that nothing is heard, whatever plays. */
function listeningVolume(): number {
  return previewGainOf(preferences.previewVolume, preferences.isPreviewMuted);
}

/**
 * Whether the user did nothing but wait for the sound since `selectionBefore`:
 * selecting it would otherwise close the field being typed in, whose next
 * letters would become shortcuts, or the tool being used on another clip.
 */
function isStillFollowed(selectionBefore: readonly number[]): boolean {
  const focused = document.activeElement;
  const hasFocusElsewhere =
    focused !== null && focused !== document.body && focused.closest(SOUNDS_TAB_SELECTOR) === null;
  const selection = editor.selectedClipIds;
  return (
    !hasFocusElsewhere &&
    !blurTool.isActive &&
    !keyColorPicker.isActive &&
    selection.length === selectionBefore.length &&
    selection.every((clipId, index) => clipId === selectionBefore[index])
  );
}

function fractionOf(progress: SoundAdditionProgress): number | null {
  return progress.totalBytes ? Math.min(1, progress.receivedBytes / progress.totalBytes) : null;
}

export const soundSearch = new SoundSearch();

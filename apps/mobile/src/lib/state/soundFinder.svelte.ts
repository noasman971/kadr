// *Music and sounds* on the phone (decision record 0156): the sheet that looks for
// music and sound effects on the internet, plays them one at a time, and adds
// one where the playhead was at the tap. A sound of the phone's own is its first line.
//
// The searches, the listening and the rules are the desktop's
// (`$desktop/sounds/`), and so is the back end, which adds a sound only to the
// project it was asked for (`projectChanged` otherwise).
//
// A sound lands seconds after its tap. When nothing else was done meanwhile,
// the sheet closes on it, selected on its lane; otherwise a notice says that it is
// there, and nothing moves under the finger. Any touch of the sheet counts: a
// finger that scrolls the list is looking for another sound.

import {
  isCommandError,
  type AddFoundSoundRequest,
  type EditResponse,
  type FoundSound,
  type ProjectView,
  type SoundAdditionProgress,
  type SoundKind,
} from "$desktop/api/types";
import { SoundListener, type Listening } from "$desktop/sounds/soundListener";
import { needsCredit, noSoundResults, SoundSearcher, type SoundResults } from "$desktop/sounds/soundSearch";

import * as backend from "../api/editorBackend";
import { lastFrameStartOf } from "../editing/mainTrack";
import { hapticTick } from "../gestures/haptics";
import { describeEditorFailure, translateDesktopText } from "../i18n/translate";

/** A second tap this soon is the end of a double tap: never a wish of its own. */
const DOUBLE_TAP_IN_MILLISECONDS = 500;
/** As loud as the phone's own volume: the preview has none of its own here. */
const LISTENING_VOLUME = 1;

/** What the finder needs of the editor. */
export interface SoundFinderHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  readonly isPlaying: boolean;
  readonly selectedClipId: number | null;
  /** Whether a sheet, a panel or a finger is on a clip: the selection is not to be taken. */
  readonly isWorkingOnClip: boolean;
  notice: string | null;
  failure: string | null;
  pause(): void;
  select(clipId: number | null): void;
  /** Lets the user choose a sound of the phone, and adds it. */
  addMusic(): Promise<void>;
  acceptAnalysisView(view: ProjectView): void;
}

/** A sound being added to the project. */
export interface SoundAddition {
  sound: FoundSound;
  /** Where it goes: the playhead at the tap. */
  startTicks: number;
  /** 0 to 1, or `null` when the site does not say how large the file is. */
  progress: number | null;
  /** The download stopped in the middle: *Continue* goes on from there. */
  hasStopped: boolean;
}

/**
 * Where a sound asked for with the playhead at `playheadTicks` starts. The
 * phone's playhead stays on the last picture once everything has played: music
 * then starts with the video, as playing again does, rather than after it.
 */
export function startOfAddedSound(view: ProjectView, playheadTicks: number, kind: SoundKind): number {
  return kind === "music" && playheadTicks >= lastFrameStartOf(view) ? 0 : playheadTicks;
}

/**
 * Where a sound asked for at `askedTicks` starts when its download goes on. The
 * video may have been cut meanwhile: past its last picture, the sound starts with
 * it, as one that lands does (`start_still_in_video`, in the back end).
 */
export function startOfContinuedSound(view: ProjectView, askedTicks: number, kind: SoundKind): number {
  return askedTicks > lastFrameStartOf(view) ? 0 : startOfAddedSound(view, askedTicks, kind);
}

export class SoundFinder {
  /** Whether the sheet is open. */
  isOpen = $state(false);
  /** The words in the field. */
  query = $state("");
  kind = $state<SoundKind>("music");
  /** Whether sounds of limited use are shown too. */
  showsRestricted = $state(false);
  results = $state.raw<SoundResults>(noSoundResults("music"));
  listening = $state.raw<Listening | null>(null);
  /** The sounds being added, by id. */
  additions = $state.raw<Readonly<Record<string, SoundAddition>>>({});

  /** Counts what the user does here: a sound that lands knows whether it is still what they wait for. */
  private actionNumber = 0;
  /** The last addition of each sound: what an earlier one still sends is dropped. */
  private readonly additionNumbers = new Map<string, number>();
  private lastAdditionNumber = 0;
  /** When the button of each sound, its plus or its ring, was last tapped. */
  private readonly lastTaps = new Map<string, number>();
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

  constructor(private readonly host: SoundFinderHost) {}

  /** How many sounds are being downloaded. */
  get downloadCount(): number {
    return this.downloads.length;
  }

  /** The downloads under way, those that stopped by themselves left out. */
  private get downloads(): SoundAddition[] {
    return Object.values(this.additions).filter((addition) => !addition.hasStopped);
  }

  /** Whether a sound is being downloaded: the screen stays on. */
  get isDownloading(): boolean {
    return this.downloadCount > 0;
  }

  /** How far the downloads are together, 0 to 1; `null` when it cannot be told. */
  get downloadFraction(): number | null {
    const fractions = this.downloads.map((addition) => addition.progress);
    return fractions.length === 0 || fractions.includes(null)
      ? null
      : fractions.reduce<number>((sum, fraction) => sum + (fraction ?? 0), 0) / fractions.length;
  }

  /** The sounds being added that no row of the list shows any more. */
  get additionsWithoutRow(): SoundAddition[] {
    const shown = new Set(this.results.sounds.map((sound) => sound.id));
    return Object.values(this.additions).filter((addition) => !shown.has(addition.sound.id));
  }

  /** Opens the sheet, as it was left on this project. */
  open(): void {
    if (this.host.view) {
      this.actionNumber += 1;
      this.host.pause();
      this.isOpen = true;
    }
  }

  /** Closes the sheet: nothing is heard any more, and the downloads go on. */
  close(): void {
    this.actionNumber += 1;
    this.listener.stop();
    this.isOpen = false;
  }

  /** A finger on the open sheet: the user is doing something, if only scrolling the list. */
  noteTouch(): void {
    this.actionNumber += 1;
  }

  /** Another project, or none: the back end stops the downloads itself. */
  forget(): void {
    this.close();
    this.additionNumbers.clear();
    this.additions = {};
    this.query = "";
    this.showsRestricted = false;
    this.searcher.clear(this.kind);
  }

  /** *From my phone*: the file picker, as before the search was there. */
  chooseFromPhone(): void {
    this.close();
    void this.host.addMusic();
  }

  /** The field changed: searches a moment after the last letter. */
  type(query: string): void {
    this.query = query;
    this.turnToAnotherSearch();
    this.searcher.searchSoon(query, this.kind, this.showsRestricted);
  }

  /** Searches at once: the keyboard's key, or a suggestion. */
  search(query: string = this.query): void {
    this.query = query;
    this.turnToAnotherSearch();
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
    this.actionNumber += 1;
    this.searcher.showMore();
  }

  /** Listens to `sound`, or stops it: one at a time, and never over the project's own sound. */
  toggleListening(sound: FoundSound): void {
    this.actionNumber += 1;
    if (this.listening?.soundId === sound.id) {
      this.listener.stop();
      return;
    }
    this.host.pause();
    void this.listener.listen(sound.id, sound.durationSeconds, LISTENING_VOLUME);
  }

  stopListening(): void {
    this.listener.stop();
  }

  /**
   * Adds `sound` where the playhead is, or stops its download. One that stopped
   * by itself goes on, to where it was asked for. The second tap of a double tap
   * does nothing.
   */
  toggleAdding(sound: FoundSound): void {
    const view = this.host.view;
    const addition = this.additions[sound.id];
    if (!view || this.doubleTapLeft(sound.id) > 0) {
      return;
    }
    this.lastTaps.set(sound.id, performance.now());
    if (addition && !addition.hasStopped) {
      this.giveUpAdding(sound.id);
      return;
    }
    const startTicks = addition
      ? startOfContinuedSound(view, addition.startTicks, sound.kind)
      : startOfAddedSound(view, this.host.playheadTicks, sound.kind);
    void this.add(sound, startTicks, view.openingIdentity);
  }

  /** Stops adding a sound, or forgets that its download stopped. */
  giveUpAdding(soundId: string): void {
    this.actionNumber += 1;
    const isRunning = this.additions[soundId]?.hasStopped === false;
    this.endAddition(soundId, null);
    if (isRunning) {
      void backend.stopSoundWork({ type: "adding", soundId }).catch(() => undefined);
    }
  }

  /** How long a tap on the sound's button can still be the end of a double tap, in milliseconds. */
  private doubleTapLeft(soundId: string): number {
    const lastTap = this.lastTaps.get(soundId) ?? Number.NEGATIVE_INFINITY;
    return Math.max(0, lastTap + DOUBLE_TAP_IN_MILLISECONDS - performance.now());
  }

  private turnToAnotherSearch(): void {
    this.actionNumber += 1;
    this.listener.stop();
  }

  private async add(sound: FoundSound, startTicks: number, openingIdentity: number): Promise<void> {
    this.listener.stop();
    this.actionNumber += 1;
    const before = this.whatIsDone();
    this.lastAdditionNumber += 1;
    const additionNumber = this.lastAdditionNumber;
    this.additionNumbers.set(sound.id, additionNumber);
    const showProgress = (progress: number | null) =>
      this.setAddition(sound.id, { sound, startTicks, progress, hasStopped: false });
    showProgress(0);
    // Stopped, or the project left: what comes after is about nothing shown.
    const isCurrent = () => this.additionNumbers.get(sound.id) === additionNumber;
    try {
      const response = await this.callToAdd({ soundId: sound.id, startTicks, openingIdentity }, isCurrent, showProgress);
      if (response === null) {
        return;
      }
      this.host.acceptAnalysisView(response.view);
      // A file already on the phone lands at once: closed between the two taps of
      // a double tap, the sheet would leave the second one to what is under it.
      const waitInMilliseconds = this.doubleTapLeft(sound.id);
      if (waitInMilliseconds > 0) {
        await new Promise((resolve) => setTimeout(resolve, waitInMilliseconds));
      }
      if (isCurrent()) {
        const isFollowed = isSame(before, this.whatIsDone()) && !this.host.isWorkingOnClip && !this.host.isPlaying;
        this.endAddition(sound.id, null);
        this.land(sound, response.outcome.createdClipIds[0] ?? null, isFollowed);
      }
    } catch (error) {
      if (isCurrent()) {
        this.endInFailure(sound, startTicks, error);
      }
    }
  }

  /** Shows the sound just added, or says that it is there when the user turned to something else. */
  private land(sound: FoundSound, clipId: number | null, isFollowed: boolean): void {
    hapticTick();
    if (isFollowed) {
      this.close();
      this.host.select(clipId);
    }
    if (needsCredit(sound)) {
      this.host.notice = translateDesktopText("sounds.addedWithCredit");
    } else if (!isFollowed) {
      this.host.notice = translateDesktopText("sounds.added", { title: sound.title });
    }
  }

  private endInFailure(sound: FoundSound, startTicks: number, error: unknown): void {
    if (isCommandError(error) && error.code === "soundDownloadStopped") {
      this.endAddition(sound.id, { sound, startTicks, progress: null, hasStopped: true });
      // Said with the sheet open too: the list may be scrolled away from its row.
      this.host.notice = translateDesktopText("sounds.downloadStoppedNotice", { title: sound.title });
    } else {
      this.endAddition(sound.id, null);
      this.explain(error);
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

  /** What the user did last, to tell later whether they only waited since. */
  private whatIsDone(): WhatIsDone {
    const { selectedClipId, playheadTicks } = this.host;
    return { actionNumber: this.actionNumber, selectedClipId, playheadTicks };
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
    if (isCommandError(error) && error.code === "superseded") {
      return;
    }
    // The page's own player gives no command error: the sound was not readable.
    this.host.failure = describeEditorFailure(
      isCommandError(error) ? error : { code: "soundRefused", details: String(error), fileName: null },
    );
  }
}

interface WhatIsDone {
  actionNumber: number;
  selectedClipId: number | null;
  playheadTicks: number;
}

function isSame(before: WhatIsDone, now: WhatIsDone): boolean {
  return (
    before.actionNumber === now.actionNumber &&
    before.selectedClipId === now.selectedClipId &&
    before.playheadTicks === now.playheadTicks
  );
}

function fractionOf(progress: SoundAdditionProgress): number | null {
  return progress.totalBytes ? Math.min(1, progress.receivedBytes / progress.totalBytes) : null;
}

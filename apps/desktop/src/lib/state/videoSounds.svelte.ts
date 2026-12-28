// The sound of a YouTube video whose link is typed or pasted in the *Sounds* tab
// (docs/ux.md, "Music and sounds"; decision record 0161): what the link leads
// to, and the additions running.
//
// The back end does the work, for the project it was asked for only: editing
// goes on meanwhile. As a sound found on the internet, one that lands takes the
// selection only if nothing else was done since.

import { backend } from "../api/backend";
import {
  isCommandError,
  type CommandError,
  type EditResponse,
  type VideoLinkView,
  type VideoSoundProgress,
  type VideoToolChoice,
} from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { folderNameOf, holdsWebAddress } from "../sounds/videoLink";
import { editor } from "./editor.svelte";
import { isSupersededError } from "./errors";
import { isStillFollowed, SOUNDS_TAB_SELECTOR, SOUNDS_TOAST_GROUP } from "./soundLanding";
import { toasts } from "./toasts.svelte";

/** A video's sound being added, or that could not be. */
export interface VideoSoundAddition {
  soundId: string;
  link: string;
  /** None until the link is read. */
  title: string | null;
  /** Where it goes: the playhead when it was asked for. */
  startTicks: number;
  progress: VideoSoundProgress;
  /** Why it stopped by itself; `null` while it runs. */
  failure: CommandError | null;
}

/** A link being typed, and what it leads to. */
export interface TypedLink {
  text: string;
  /** `undefined` until it is known, `null` when it is not a YouTube video's. */
  video: VideoLinkView | null | undefined;
}

class VideoSounds {
  /** The link in the field of the *Sounds* tab; `null` when it holds words. */
  typed = $state.raw<TypedLink | null>(null);
  /** By the id of the sound. */
  additions = $state.raw<Readonly<Record<string, VideoSoundAddition>>>({});

  /** The last addition of each video: what an earlier one still sends is dropped. */
  private readonly additionNumbers = new Map<string, number>();
  private lastAdditionNumber = 0;
  /**
   * The last call made for each video. The back end refuses a video that it is
   * still adding, even stopped: the next call waits for the end of this one.
   */
  private readonly calls = new Map<string, Promise<unknown>>();

  constructor() {
    // The back end stops the additions itself.
    editor.onProjectLeft(() => {
      this.additionNumbers.clear();
      this.additions = {};
    });
  }

  /** Reads what is in the field. Returns whether it is a link, which is no search. */
  read(text: string): boolean {
    if (!holdsWebAddress(text)) {
      this.typed = null;
      return false;
    }
    if (this.typed?.text !== text) {
      this.typed = { text, video: undefined };
      void this.look(text);
    }
    return true;
  }

  /**
   * Adds the sound of the link in the field at the playhead; one that failed goes
   * where it was asked for. Resolves with whether it was added.
   */
  async addTyped(): Promise<boolean> {
    const video = this.typed?.video;
    if (!this.typed || !video) {
      return false;
    }
    const { text } = this.typed;
    const failed = this.additions[video.soundId];
    if (failed && !failed.failure) {
      return false;
    }
    const tool = video.toolDownloadBytes !== null ? "mayDownload" : toolChoiceAfter(failed);
    return this.add(video.soundId, text, failed?.startTicks ?? editor.playheadTicks, tool);
  }

  /** Whether the programs that read a link must be downloaded before trying again. */
  async needsDownload(addition: VideoSoundAddition): Promise<boolean> {
    try {
      const video = await backend.readVideoLink(addition.link);
      return video !== null && video.toolDownloadBytes !== null;
    } catch {
      // The addition itself says what is wrong.
      return false;
    }
  }

  /** Tries again a video whose sound could not be added. */
  retry(addition: VideoSoundAddition): Promise<boolean> {
    return this.add(addition.soundId, addition.link, addition.startTicks, toolChoiceAfter(addition));
  }

  /** Stops an addition, or forgets that it failed. */
  giveUp(soundId: string): void {
    const isRunning = this.additions[soundId]?.failure === null;
    this.end(soundId, null);
    if (isRunning) {
      void backend.stopSoundWork({ type: "adding", soundId });
      // What was being downloaded may be there or not.
      void this.lookAgain();
    }
  }

  private async add(soundId: string, link: string, startTicks: number, tool: VideoToolChoice): Promise<boolean> {
    const openingIdentity = editor.shownOpeningIdentity();
    if (openingIdentity === null) {
      return false;
    }
    const selectionBefore = editor.selectedClipIds;
    this.lastAdditionNumber += 1;
    const additionNumber = this.lastAdditionNumber;
    this.additionNumbers.set(soundId, additionNumber);
    // Stopped, or the project left: what comes after is about nothing shown.
    const isCurrent = () => this.additionNumbers.get(soundId) === additionNumber;
    let shown: VideoSoundAddition = {
      soundId,
      link,
      title: this.additions[soundId]?.title ?? null,
      startTicks,
      progress: { type: "readingLink" },
      failure: null,
    };
    let needsCredit = false;
    this.set(soundId, shown);
    const follow = (progress: VideoSoundProgress) => {
      if (!isCurrent()) {
        return;
      }
      if (progress.type === "found") {
        needsCredit = progress.needsCredit;
      }
      shown = { ...shown, title: progress.type === "found" ? progress.title : shown.title, progress };
      this.set(soundId, shown);
    };
    try {
      await this.calls.get(soundId);
      if (!isCurrent()) {
        return false;
      }
      const call = backend.addVideoSound({ link, startTicks, openingIdentity, tool }, follow);
      this.remember(soundId, call);
      const response = await call;
      const isFollowed = isStillFollowed(selectionBefore);
      editor.acceptView(response.view);
      if (!isCurrent()) {
        return false;
      }
      this.end(soundId, null);
      if (isFollowed) {
        editor.selectedClipIds = response.outcome.createdClipIds;
      }
      this.sayAdded(response, shown.title ?? "", needsCredit);
      return true;
    } catch (error) {
      if (isCurrent()) {
        this.fail(shown, error);
      }
      return false;
    } finally {
      // The programs may be there now, or gone.
      void this.lookAgain();
    }
  }

  private fail(addition: VideoSoundAddition, error: unknown): void {
    if (isSupersededError(error)) {
      this.end(addition.soundId, null);
      return;
    }
    const failure = isCommandError(error)
      ? error
      : { code: "internal" as const, details: String(error), fileName: null };
    // The tool is asked for again by the card itself.
    const isToolMissing = failure.code === "videoToolMissing";
    this.end(addition.soundId, isToolMissing ? null : { ...addition, failure });
    // The row says it, when it is in sight.
    if (isToolMissing || document.querySelector(SOUNDS_TAB_SELECTOR) === null) {
      editor.showError(failure);
    }
  }

  private sayAdded(response: EditResponse, title: string, needsCredit: boolean): void {
    const clip = response.view.tracks
      .flatMap((track) => track.clips)
      .find((clip) => response.outcome.createdClipIds.includes(clip.id));
    const media = response.view.media.find((media) => media.id === clip?.mediaId);
    toasts.show({
      tone: "success",
      group: SOUNDS_TOAST_GROUP,
      message: needsCredit
        ? t("sounds.addedWithCredit")
        : t("sounds.video.added", { title, folder: folderNameOf(media?.filePath ?? "") }),
      action: editor.undoActionFor(response.view),
    });
  }

  private remember(soundId: string, call: Promise<unknown>): void {
    const settled = call
      .catch(() => undefined)
      .then(() => {
        if (this.calls.get(soundId) === settled) {
          this.calls.delete(soundId);
        }
      });
    this.calls.set(soundId, settled);
  }

  /** Asks what the link in the field leads to; a later one takes its place. */
  private async look(text: string): Promise<void> {
    try {
      const video = await backend.readVideoLink(text);
      if (this.typed?.text === text) {
        this.typed = { text, video };
      }
    } catch (error) {
      editor.showError(error);
    }
  }

  private async lookAgain(): Promise<void> {
    if (this.typed) {
      await this.look(this.typed.text);
    }
  }

  /** Nothing the call still sends counts: its last progress may come after its answer. */
  private end(soundId: string, left: VideoSoundAddition | null): void {
    this.additionNumbers.delete(soundId);
    this.set(soundId, left);
  }

  private set(soundId: string, addition: VideoSoundAddition | null): void {
    const { [soundId]: _, ...others } = this.additions;
    this.additions = addition === null ? others : { ...others, [soundId]: addition };
  }
}

/** The latest yt-dlp when the one there may be too old; the user pressed a button that says so. */
function toolChoiceAfter(failed: VideoSoundAddition | undefined): VideoToolChoice {
  return failed?.failure?.code === "videoToolOutdated" ? "update" : "asItIs";
}

export const videoSounds = new VideoSounds();

// The sound of a YouTube video whose link is typed or pasted in the *Sounds* tab
// (docs/ux.md, "Music and sounds"; decision record 0161): what the link leads
// to, and the additions running.
//
// The back end does the work, for the project it was asked for only: editing
// goes on meanwhile. As a sound found on the internet, one that lands takes the
// selection only if nothing else was done since.

import { backend } from "../api/backend";
import type { EditResponse, VideoToolChoice } from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { folderNameOf } from "../sounds/videoLink";
import {
  TypedLinkReader,
  VideoSoundAdder,
  videoToolChoice,
  type TypedLink,
  type VideoSoundAddition,
  type VideoSoundAdditions,
} from "../sounds/videoSounds";
import { editor } from "./editor.svelte";
import { isStillFollowed, SOUNDS_TAB_SELECTOR, SOUNDS_TOAST_GROUP } from "./soundLanding";
import { toasts } from "./toasts.svelte";

class VideoSounds {
  /** The link in the field of the *Sounds* tab; `null` when it holds words. */
  typed = $state.raw<TypedLink | null>(null);
  additions = $state.raw<VideoSoundAdditions>({});

  private readonly reader = new TypedLinkReader(
    (text) => backend.readVideoLink(text),
    (typed) => (this.typed = typed),
    (error) => editor.showError(error),
  );
  private readonly adder = new VideoSoundAdder(
    (request, onProgress) => backend.addVideoSound(request, onProgress),
    (soundId) => backend.stopSoundWork({ type: "adding", soundId }),
    (additions) => (this.additions = additions),
  );

  constructor() {
    editor.onProjectLeft(() => this.adder.forget());
  }

  /** Reads what is in the field. Returns whether it is a link, which is no search. */
  read(text: string): boolean {
    return this.reader.read(text);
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
    const failed = this.additions[video.soundId];
    if (failed && !failed.failure) {
      return false;
    }
    const startTicks = failed?.startTicks ?? editor.playheadTicks;
    return this.add(video.soundId, this.typed.text, startTicks, videoToolChoice(video, failed));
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
    return this.add(addition.soundId, addition.link, addition.startTicks, videoToolChoice(null, addition));
  }

  /** Stops an addition, or forgets that it failed. */
  giveUp(soundId: string): void {
    if (this.adder.giveUp(soundId)) {
      // What was being downloaded may be there or not.
      void this.reader.lookAgain();
    }
  }

  private async add(soundId: string, link: string, startTicks: number, tool: VideoToolChoice): Promise<boolean> {
    const openingIdentity = editor.shownOpeningIdentity();
    if (openingIdentity === null) {
      return false;
    }
    const selectionBefore = editor.selectedClipIds;
    const outcome = await this.adder.add(soundId, { link, startTicks, openingIdentity, tool });
    // The programs may be there now, or gone.
    void this.reader.lookAgain();
    if (outcome.type === "failed") {
      // The row says it, when there is one in sight.
      if (!this.additions[soundId] || document.querySelector(SOUNDS_TAB_SELECTOR) === null) {
        editor.showError(outcome.failure);
      }
      return false;
    }
    const isFollowed = isStillFollowed(selectionBefore);
    if (outcome.response) {
      editor.acceptView(outcome.response.view);
    }
    if (outcome.type === "givenUp") {
      return false;
    }
    if (isFollowed) {
      editor.selectedClipIds = outcome.response.outcome.createdClipIds;
    }
    this.sayAdded(outcome.response, outcome.title, outcome.needsCredit);
    return true;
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
}

export const videoSounds = new VideoSounds();

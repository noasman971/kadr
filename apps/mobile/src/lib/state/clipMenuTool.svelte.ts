// The clip menu (phase 9n, decision record 0153): a long press on a clip of
// the touch timeline, released without moving, opens a sheet with Duplicate,
// Freeze frame, Replace and Mirror. Each is one undo step on the clip and the
// opening the menu was opened on; the sheet closes before its action runs.

import type { ClipView, EditNotice, EditRequest, EditResponse, ProjectView } from "$desktop/api/types";

import * as backend from "../api/editorBackend";
import { canFreeze, duplicateRequestOf, freezeFrameRequestAt, mirrorRequestOf, showsPicture } from "../editing/clipMenu";
import { clipOfView } from "../editing/cutMarks";
import { frameRateOf } from "../editing/mainTrack";
import { duplicateOverlayRequestOf, overlayOf } from "../editing/overlayLanes";
import { isOnMainTrack } from "../editing/soundAndSpeed";
import { translate } from "../i18n/translate";

/** What the menu needs of the editor. */
export interface ClipMenuHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  notice: string | null;
  pause(): void;
  select(clipId: number | null): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
  /** Sends the edit made of the view as the edits asked before it left it. */
  editInTurn(requestFor: (view: ProjectView) => EditRequest | null, openingIdentity: number | null): Promise<number[]>;
  sendChange(change: () => Promise<EditResponse | null>): Promise<number[]>;
  /** Has the user choose a file, the other edits going on meanwhile; `null` when none came. */
  whilePicking<Picked>(pick: () => Promise<Picked | null>): Promise<Picked | null>;
}

/** What a replaced video lost, as a sentence; `null` when it lost nothing. */
export function replacementNoticeOf(notices: EditNotice[]): string | null {
  for (const notice of notices) {
    if (notice.type === "mediaReplaced") {
      const count = notice.removedEffectCount;
      if (count > 0) {
        return translate(count === 1 ? "clipMenu.replacedOneEffectRemoved" : "clipMenu.replacedEffectsRemoved", { count });
      }
      if (notice.wasShortened) {
        return translate("clipMenu.replacedShorter");
      }
    }
  }
  return null;
}

export class ClipMenuTool {
  /** The clip the open menu is about; `null` while it is closed. */
  clipId = $state<number | null>(null);

  private openingIdentity: number | null = null;

  constructor(private readonly host: ClipMenuHost) {}

  /** The menu's clip, while it is in the opening the menu was opened on. */
  get clip(): ClipView | null {
    const view = this.host.view;
    if (!view || this.clipId === null || view.openingIdentity !== this.openingIdentity) {
      return null;
    }
    return clipOfView(view, this.clipId) ?? null;
  }

  get isOpen(): boolean {
    return this.clip !== null;
  }

  /** On the main track only: the subtitles make room for the picture held, as the later clips do. */
  get canFreeze(): boolean {
    const clip = this.clip;
    const view = this.host.view;
    return clip !== null && view !== null && canFreeze(clip) && isOnMainTrack(view, clip);
  }

  get canMirror(): boolean {
    const clip = this.clip;
    return clip !== null && showsPicture(clip);
  }

  get canReplace(): boolean {
    return this.clip?.kind === "video";
  }

  /** Opens the menu on clip `clipId`, which becomes the selection. */
  open(clipId: number): void {
    const view = this.host.view;
    if (!view || !clipOfView(view, clipId)) {
      return;
    }
    this.host.pause();
    this.host.select(clipId);
    this.clipId = clipId;
    this.openingIdentity = view.openingIdentity;
  }

  close(): void {
    this.clipId = null;
  }

  /** One copy, just after the clip (an overlay's stays over the main video); the copy is selected. */
  async duplicate(): Promise<void> {
    const clip = this.takeClip();
    const view = this.host.view;
    if (clip && view) {
      const request = overlayOf(view, clip.id) ? duplicateOverlayRequestOf(clip.id) : duplicateRequestOf(clip);
      const created = await this.host.edit(request, this.openingIdentity);
      if (created[0] !== undefined) {
        this.host.select(created[0]);
      }
    }
  }

  /** The picture at the playhead held for three seconds, after it; the freeze frame is selected. */
  async freeze(): Promise<void> {
    const clip = this.takeClip();
    const view = this.host.view;
    if (clip && view && canFreeze(clip)) {
      const request = freezeFrameRequestAt(clip, this.host.playheadTicks, frameRateOf(view));
      const created = await this.host.edit(request, this.openingIdentity);
      if (created[0] !== undefined) {
        this.host.select(created[0]);
      }
    }
  }

  async mirror(): Promise<void> {
    const clip = this.takeClip();
    if (clip && showsPicture(clip)) {
      await this.host.editInTurn((view) => {
        const mirrored = clipOfView(view, clip.id);
        return mirrored ? mirrorRequestOf(mirrored) : null;
      }, this.openingIdentity);
    }
  }

  /**
   * Another video from the phone in the clip's place: `mediaFileName` of
   * the media folder, or one chosen with the photo picker. A long video takes
   * a while to copy: the other edits go on meanwhile, and only the replacement
   * takes its turn (refused when the clip is gone by then).
   */
  async replace(mediaFileName: string | null = null): Promise<void> {
    const clip = this.takeClip();
    if (!clip || clip.kind !== "video") {
      return;
    }
    const openingIdentity = this.openingIdentity;
    const videoName = mediaFileName ?? (await this.host.whilePicking(() => backend.pickMedia("video")));
    if (videoName === null) {
      return;
    }
    let notices: EditNotice[] = [];
    await this.host.sendChange(async () => {
      const response = await backend.replaceClipVideo(clip.id, videoName, openingIdentity);
      notices = response?.outcome.notices ?? [];
      return response;
    });
    const notice = replacementNoticeOf(notices);
    if (notice) {
      this.host.notice = notice;
    }
  }

  /** The project was left (closed, or another opened). */
  forget(): void {
    this.clipId = null;
    this.openingIdentity = null;
  }

  /** The menu's clip, closing the menu: its action runs after. */
  private takeClip(): ClipView | null {
    const clip = this.clip;
    this.clipId = null;
    return clip;
  }
}

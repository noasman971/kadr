// The mobile title tool (phase 9l, decision record 0150): *Text* adds a title
// at the playhead once its words are typed; a selected title shows its box on
// the preview, where one finger moves it and two pinch it; its words, look,
// colour, size and animations change in sheets.
//
//   closed ── Text ──► newTitle ── Add ──► closed (the new title selected)
//   closed ── a title selected: Words / Style / Animation ──► words | style | animation ── close ──► closed
//
// A sheet keeps the title and the opening it was opened on: every request
// names them, never the selection or the view of the moment (a project
// opened meanwhile has clips of the same ids).

import type { ClipView, EditRequest, EditResponse, ProjectView, TitleOverlay, TitleStyle } from "$desktop/api/types";
import { findClip } from "$desktop/blur/blurTarget";
import { TextAnimationEdits, type ClipEditor } from "$desktop/state/textAnimationEdits";

import * as backend from "../api/editorBackend";
import { frameRateOf } from "../editing/mainTrack";
import {
  addTitleRequestAt,
  momentShowingTitle,
  titleOf,
  titleWordsRequestOf,
  type TitleOnTrack,
} from "../editing/titleLanes";
import { changedValues, type PictureValues } from "../gestures/pictureGestures";

/** What the tool needs of the editor. */
export interface TitleToolHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  readonly selectedClipId: number | null;
  select(clipId: number | null): void;
  seek(ticks: number): void;
  pause(): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
  /** Sends a change made by another command than `apply_edit`, in order with the edits. */
  sendChange(change: () => Promise<EditResponse>): Promise<number[]>;
}

export type TitleSheet = "closed" | "newTitle" | "words" | "style" | "animation";

/** The colours the style sheet offers, as `#RRGGBB`. */
export const TITLE_COLORS = ["#FFFFFF", "#111111", "#FFD400", "#FF3B30", "#FF8A00", "#34C759", "#00C7FF", "#5856D6", "#FF2D92"];

/** Font sizes the size slider reaches, as fractions of the canvas height. */
export const SMALLEST_TITLE_SIZE_FRACTION = 0.02;
export const LARGEST_TITLE_SIZE_FRACTION = 0.3;

export class TitleTool {
  sheet = $state<TitleSheet>("closed");
  /** The title the open sheet works on. */
  clipId = $state<number | null>(null);
  /** The selected title's box at the playhead; `null` when no title is selected or it does not show then. */
  overlay = $state<TitleOverlay | null>(null);

  private openingIdentity: number | null = null;
  /** Bumped by every box asked: older answers are dropped. */
  private overlayNumber = 0;

  constructor(private readonly host: TitleToolHost) {}

  /** The selected title, when the selection is one. */
  get selected(): TitleOnTrack | null {
    const view = this.host.view;
    const clipId = this.host.selectedClipId;
    return view && clipId !== null ? titleOf(view, clipId) : null;
  }

  /** The title the open sheet works on, while it is in the opening the sheet was opened on. */
  get title(): ClipView | null {
    const view = this.host.view;
    if (!view || this.clipId === null || view.openingIdentity !== this.openingIdentity) {
      return null;
    }
    const clip = findClip(view, this.clipId);
    return clip?.kind === "text" ? clip : null;
  }

  /** The animation edits of the sheet's title (the desktop's, through this editor). */
  get animations(): TextAnimationEdits | null {
    return this.clipId === null ? null : new TextAnimationEdits(this.editor(), this.openingIdentity, this.clipId);
  }

  /** Opens the sheet that types a new title's words. */
  openNewTitle(): void {
    if (!this.host.view) {
      return;
    }
    this.host.pause();
    this.clipId = null;
    this.openingIdentity = this.host.view.openingIdentity;
    this.sheet = "newTitle";
  }

  /** Adds a title of `words` in `style` at the playhead, selected afterwards. */
  async addTitle(words: string, style: TitleStyle): Promise<void> {
    const view = this.host.view;
    const opening = this.openingIdentity;
    this.sheet = "closed";
    const request = view ? addTitleRequestAt(this.host.playheadTicks, frameRateOf(view), words, style) : null;
    if (!request || view?.openingIdentity !== opening) {
      return;
    }
    const created = await this.host.edit(request, opening);
    if (created[0] !== undefined) {
      this.host.select(created[0]);
    }
  }

  /** Opens `sheet` on the selected title. */
  open(sheet: Exclude<TitleSheet, "closed" | "newTitle">): void {
    const view = this.host.view;
    const selected = this.selected;
    if (!view || !selected) {
      return;
    }
    this.host.pause();
    this.clipId = selected.title.id;
    this.openingIdentity = view.openingIdentity;
    this.sheet = sheet;
  }

  close(): void {
    this.sheet = "closed";
  }

  /** Gives the sheet's title the words `text` (nothing for the same or empty words) and closes the sheet. */
  async saveWords(text: string): Promise<void> {
    const title = this.title;
    this.sheet = "closed";
    const request = title ? titleWordsRequestOf(title, text) : null;
    if (request) {
      await this.host.edit(request, this.openingIdentity);
    }
  }

  /** Gives the sheet's title Kadr's built-in look `name` (one undo step). */
  async applyLook(name: string): Promise<void> {
    const clipId = this.clipId;
    const opening = this.openingIdentity;
    if (clipId !== null && this.title) {
      await this.host.sendChange(() => backend.applyTitleStyle(clipId, name, opening));
    }
  }

  async setColor(color: string): Promise<void> {
    const title = this.title;
    if (title?.text && title.text.color.slice(0, 7).toUpperCase() !== color.toUpperCase()) {
      await this.change({ color });
    }
  }

  /** Changes the font size, in canvas pixels. */
  async setFontSize(pixels: number): Promise<void> {
    const rounded = Math.max(1, Math.round(pixels));
    if (this.title?.text && rounded !== Math.round(this.title.text.fontSize)) {
      await this.change({ fontSize: rounded });
    }
  }

  async setBold(isBold: boolean): Promise<void> {
    if (this.title?.text && this.title.text.isBold !== isBold) {
      await this.change({ bold: isBold });
    }
  }

  /**
   * The selected title was selected: the playhead comes onto it when it is
   * elsewhere, so its box shows on the preview.
   */
  showSelected(): void {
    const view = this.host.view;
    const selected = this.selected;
    if (!view || !selected) {
      return;
    }
    const moment = momentShowingTitle(selected.title, this.host.playheadTicks, frameRateOf(view));
    if (moment !== null) {
      this.host.seek(moment);
    }
  }

  /** Asks again where the selected title is at the playhead (the playhead moved, or the project changed). */
  async refreshOverlay(): Promise<void> {
    const selected = this.selected;
    const number = ++this.overlayNumber;
    if (!selected) {
      this.overlay = null;
      return;
    }
    try {
      const overlay = await backend.getTitleOverlay(selected.title.id, this.host.playheadTicks);
      if (number === this.overlayNumber) {
        this.overlay = overlay;
      }
    } catch {
      if (number === this.overlayNumber) {
        this.overlay = null;
      }
    }
  }

  /**
   * A finger moved or pinched the selected title from `before` to `after`:
   * one undo step, a keyframe at the playhead for animated values.
   */
  async place(clipId: number, before: PictureValues, after: PictureValues): Promise<void> {
    const changes = changedValues(before, after);
    const view = this.host.view;
    if (changes.length === 0 || !view) {
      return;
    }
    await this.host.edit(
      { type: "setClipValues", clipId, changes, timeTicks: this.host.playheadTicks },
      view.openingIdentity,
    );
  }

  /** The project was left (closed, or another opened). */
  forget(): void {
    this.overlayNumber += 1;
    this.sheet = "closed";
    this.clipId = null;
    this.openingIdentity = null;
    this.overlay = null;
  }

  /** A new view: a sheet closes when its title is gone (deleted, or another opening shown). */
  viewChanged(): void {
    if (this.sheet !== "closed" && this.sheet !== "newTitle" && this.title === null) {
      this.sheet = "closed";
    }
    if (this.sheet === "newTitle" && this.host.view?.openingIdentity !== this.openingIdentity) {
      this.sheet = "closed";
    }
  }

  private async change(changes: Extract<EditRequest, { type: "setClipText" }>["changes"]): Promise<void> {
    if (this.clipId !== null) {
      await this.host.edit({ type: "setClipText", clipId: this.clipId, changes }, this.openingIdentity);
    }
  }

  /** This editor as the desktop's edits see one. */
  private editor(): ClipEditor {
    return {
      edit: (request, openingIdentity) => this.host.edit(request, openingIdentity),
      clipOfOpening: (openingIdentity, clipId) => {
        const view = this.host.view;
        return view && view.openingIdentity === openingIdentity ? findClip(view, clipId) : undefined;
      },
    };
  }
}

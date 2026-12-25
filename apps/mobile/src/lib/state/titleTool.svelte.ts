// The mobile title tool (phase 9l, decision records 0150 and 0155): one sheet
// for a title's words, template, font, style, lettering and animations. *Text*
// opens it with no title yet: the first word or the first choice adds one at
// the playhead, in one undo step. A selected title shows its box on the
// preview, where one finger moves it and two pinch it, sheet open or not.
//
// Words are tried out on the preview letter by letter, and sent once: when the
// field is left, before any other change is made or tried out, and as the sheet
// closes. The field and the preview always say the same: words the project does
// not have yet show again whatever changes meanwhile (an import that ends).
//
// The sheet keeps the title and the opening it was opened on: every request
// names them, never the selection or the view of the moment (a project opened
// meanwhile has clips of the same ids).

import type {
  ClipEdgeName,
  ClipView,
  EditRequest,
  EditResponse,
  ProjectView,
  TextAnimationKind,
  TextChanges,
  TextLibraryView,
  TextLoopKind,
  TextSlideDirection,
  TitleOverlay,
} from "$desktop/api/types";
import { findClip } from "$desktop/blur/blurTarget";
import { changedValues, type PictureValues } from "$desktop/preview/pictureGestures";
import { TextAnimationEdits, type ClipEditor } from "$desktop/state/textAnimationEdits";
import { motionOf, wholeWordsMoment, type MotionPart } from "$desktop/titles/titleMotion";
import { savedStyleNamed } from "$desktop/titles/titleStyleSettings";

import * as backend from "../api/editorBackend";
import * as textBackend from "../api/textBackend";
import { frameRateOf } from "../editing/mainTrack";
import {
  addTitleRequestAt,
  momentShowingTitle,
  titleOf,
  titleWordsRequestOf,
  type TitleOnTrack,
} from "../editing/titleLanes";
import { describeEditorFailure, translate } from "../i18n/translate";
import { changesOfLook, hasAlready, READY_LOOKS, type ReadyLook } from "../titles/titleStyle";

/** What the tool needs of the editor. */
export interface TitleToolHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  readonly selectedClipId: number | null;
  readonly isPlaying: boolean;
  failure: string | null;
  select(clipId: number | null): void;
  seek(ticks: number): void;
  play(): Promise<unknown>;
  pause(): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
  /** Sends the edit made of the view as the edits asked before it left it. */
  editInTurn(
    requestFor: (view: ProjectView) => EditRequest | null | Promise<EditRequest | null>,
    openingIdentity: number | null,
  ): Promise<number[]>;
  /** Shows on the preview the words `request` would give, without making it; `null` for the project's. */
  tryWords(request: EditRequest | null): void;
  /** Shows the project as it is again. */
  dropTrial(): void;
  /** Sends a change made by another command than `apply_edit`, in order with the edits. */
  sendChange(change: () => Promise<EditResponse>): Promise<number[]>;
}

/** The sheet's tabs, in order. */
export const TEXT_TABS = ["templates", "fonts", "style", "effects", "animations", "presets"] as const;
export type TextTab = (typeof TEXT_TABS)[number];

/** The colours the subtitles' style sheet offers, as `#RRGGBB`. */
export const TITLE_COLORS = ["#FFFFFF", "#111111", "#FFD400", "#FF3B30", "#FF8A00", "#34C759", "#00C7FF", "#5856D6", "#FF2D92"];

/** Font sizes the size slider reaches, as fractions of the canvas height. */
export const SMALLEST_TITLE_SIZE_FRACTION = 0.02;
export const LARGEST_TITLE_SIZE_FRACTION = 0.3;

export class TitleTool {
  isOpen = $state(false);
  tab = $state<TextTab>("templates");
  /** The title the open sheet works on; `null` while there is none yet. */
  clipId = $state<number | null>(null);
  /** What the sheet's field holds: empty for a title still saying "Your text". */
  words = $state("");
  /** Whether something is tried out on the preview: the title's box is not where the box says. */
  isTrying = $state(false);
  /** Counts the times the sheet's field was asked to take the keyboard; 0 when this sheet opened without it. */
  typingAsked = $state(0);
  /** The template, lettering or saved look last chosen in this sheet, until the style is changed by hand. */
  chosen = $state<{ tab: "templates" | "effects" | "presets"; id: string } | null>(null);
  /** What the sheet offers; `null` until it is read. */
  library = $state.raw<TextLibraryView | null>(null);
  /** The selected title's box at the playhead; `null` when no title is selected or it does not show then. */
  overlay = $state<TitleOverlay | null>(null);

  private openingIdentity: number | null = null;
  private hasUnsentWords = false;
  /** The last words sent, until they are answered: the project still says the ones before. */
  private sentWords: { words: string } | null = null;
  /** Where a new title goes: the playhead when the sheet was opened. */
  private newTitleTicks = 0;
  /** The title on its way: choices made meanwhile wait for it, and never add another. */
  private creation: Promise<number | null> | null = null;
  /** Bumped by every sheet opened: an older one's answers are not this one's. */
  private sheetNumber = 0;
  /** What plays on the preview after a choice: until when, and where the playhead then stands. */
  private motion: { untilTicks: number; standsAtTicks: number } | null = null;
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
    return textClipOf(view, this.clipId);
  }

  // ----- The sheet -----

  /** Opens the sheet with no title yet, its field ready to type. */
  openNewTitle(): void {
    const view = this.host.view;
    if (!view) {
      return;
    }
    this.openOn(view, null, "templates", true);
    this.newTitleTicks = this.host.playheadTicks;
    // Where the words will be shows at once.
    this.tryWords();
  }

  /** Opens the sheet on the selected title, at `tab` (the last one by default), or to type its words. */
  open(tab: TextTab | "words" = "words"): void {
    const view = this.host.view;
    const selected = this.selected;
    if (!view || !selected) {
      return;
    }
    if (this.isOpen && this.clipId === selected.title.id && tab === "words") {
      this.typingAsked += 1;
      return;
    }
    this.openOn(view, selected.title.id, tab === "words" ? this.tab : tab, tab === "words");
    this.words = typedWordsOf(selected.title);
    this.standOnWholeWords();
  }

  private openOn(view: ProjectView, clipId: number | null, tab: TextTab, startsTyping: boolean): void {
    void this.commitWords();
    this.host.pause();
    this.sheetNumber += 1;
    this.openingIdentity = view.openingIdentity;
    this.clipId = clipId;
    this.creation = null;
    this.words = "";
    this.hasUnsentWords = false;
    this.sentWords = null;
    this.chosen = null;
    this.motion = null;
    this.tab = tab;
    this.typingAsked = startsTyping ? 1 : 0;
    this.isOpen = true;
    void this.loadLibrary();
  }

  close(): void {
    if (this.isOpen) {
      this.endMotion();
      // Closed first: nothing it tried out shows again.
      this.isOpen = false;
      if (this.hasUnsentWords) {
        void this.commitWords();
      } else {
        this.host.dropTrial();
      }
      this.isTrying = false;
    }
  }

  /** Reads what the sheet offers, once; again at the next opening when it failed. */
  private async loadLibrary(): Promise<void> {
    if (this.library) {
      return;
    }
    try {
      this.library = await textBackend.getTextLibrary();
    } catch (error) {
      this.host.failure = describeEditorFailure(error);
    }
  }

  // ----- Words -----

  /** The field holds `words` now: the preview shows them, the project does not have them yet. */
  type(words: string): void {
    this.endMotion();
    this.words = words;
    this.hasUnsentWords = true;
    this.tryWords();
  }

  private tryWords(): void {
    if (this.creation) {
      // The title is being added: tried out now, these words would show over it. They do once it is there.
      return;
    }
    this.isTrying = true;
    const title = this.title;
    this.host.tryWords(title ? titleWordsRequestOf(title, this.wordsOrPlaceholder) : this.newTitleRequest());
  }

  /** Shows again on the preview what the field says and the project does not, when something else was shown meanwhile. */
  showTypedWords(): void {
    if (this.isOpen && (this.hasUnsentWords || this.clipId === null)) {
      this.tryWords();
    }
  }

  /** The project changed: the field says its words, unless newer ones are typed or on their way. */
  private followProject(): void {
    this.showTypedWords();
    if (this.title && !this.hasUnsentWords && !this.sentWords) {
      this.words = typedWordsOf(this.title);
    }
  }

  /** Sends the words typed, once; empty ones change nothing. */
  async commitWords(): Promise<void> {
    if (!this.hasUnsentWords) {
      return;
    }
    this.hasUnsentWords = false;
    this.isTrying = false;
    const { words, clipId, creation, openingIdentity } = this;
    if (words.trim() === "") {
      this.words = this.sentWords?.words ?? (this.title ? typedWordsOf(this.title) : "");
      this.host.dropTrial();
      return;
    }
    if (clipId === null && !creation) {
      await this.create(this.newTitleRequest());
      return;
    }
    const sent = { words };
    this.sentWords = sent;
    // Asked now, even for a title still being added: the project may be left
    // next. Compared with what the title says once the edits before are made.
    await this.host.editInTurn(async (view) => {
      const titleId = clipId ?? (await creation);
      const title = titleId === null ? null : textClipOf(view, titleId);
      return title && titleWordsRequestOf(title, words);
    }, openingIdentity);
    if (this.sentWords === sent) {
      this.sentWords = null;
      // Refused, they are still typed, and sent again with the next change.
      const isRefused = this.isOpen && this.title !== null && titleWordsRequestOf(this.title, words) !== null;
      this.hasUnsentWords ||= isRefused;
      this.followProject();
    }
  }

  private get wordsOrPlaceholder(): string {
    return this.words.trim() === "" ? translate("title.placeholder") : this.words;
  }

  private newTitleRequest(): EditRequest | null {
    const view = this.host.view;
    return view && addTitleRequestAt(this.newTitleTicks, frameRateOf(view), this.wordsOrPlaceholder, "title");
  }

  // ----- The title -----

  /** The sheet's title, added first when there is none yet. */
  private titleId(): Promise<number | null> {
    return this.clipId !== null ? Promise.resolve(this.clipId) : (this.creation ?? this.create(this.newTitleRequest()));
  }

  /** Adds the title with `request`, one undo step, and selects it; answers it even once another sheet is open. */
  private create(request: EditRequest | null): Promise<number | null> {
    if (!request || this.host.view?.openingIdentity !== this.openingIdentity) {
      return Promise.resolve(null);
    }
    const hasWords = this.words.trim() !== "";
    this.hasUnsentWords = false;
    this.isTrying = false;
    const sheet = this.sheetNumber;
    const creation = this.host.edit(request, this.openingIdentity).then(([created]) => {
      if (sheet === this.sheetNumber) {
        this.creation = null;
        if (created !== undefined) {
          this.clipId = created;
          this.host.select(created);
        } else {
          // Refused, its words are still typed, and sent again with the next change.
          this.hasUnsentWords ||= this.isOpen && hasWords;
        }
        this.followProject();
      }
      return created ?? null;
    });
    this.creation = creation;
    return creation;
  }

  /**
   * Runs `change` on the sheet's title after the words typed: at once when it
   * exists (a change tried out must not wait), or once it is added.
   */
  private async onTitle(change: (clipId: number) => Promise<unknown>): Promise<void> {
    void this.commitWords();
    if (this.clipId !== null) {
      if (this.title) {
        await change(this.clipId);
      }
      return;
    }
    const sheet = this.sheetNumber;
    const clipId = await this.titleId();
    if (clipId !== null && sheet === this.sheetNumber) {
      await change(clipId);
    }
  }

  // ----- Templates, letterings, saved looks -----

  /** Gives the title template `templateId`; a new title starts with it, in the same undo step. */
  async chooseTemplate(templateId: string): Promise<void> {
    this.chosen = { tab: "templates", id: templateId };
    await this.startWithOrApply(
      (startTicks, text) => ({ type: "addTextTemplate", startTicks, text, templateId }),
      (clipId) => ({ type: "applyTextTemplate", clipId, templateId }),
    );
    await this.showMotion("whole");
  }

  /** Gives the title one of Kadr's letterings, or plain letters (`null`). */
  async chooseEffect(effectId: string | null): Promise<void> {
    if (effectId === null) {
      this.chosen = null;
      const plain = READY_LOOKS[0];
      await (plain && this.chooseLook(plain));
      return;
    }
    this.chosen = { tab: "effects", id: effectId };
    await this.startWithOrApply(
      (startTicks, text) => ({ type: "addTextEffect", startTicks, text, effectId }),
      (clipId) => ({ type: "applyTextEffect", clipId, effectId }),
    );
  }

  private async startWithOrApply(
    added: (startTicks: number, text: string) => EditRequest,
    applied: (clipId: number) => EditRequest,
  ): Promise<void> {
    if (this.clipId === null && !this.creation) {
      const asWords = this.newTitleRequest();
      await this.create(asWords?.type === "addTitle" ? added(asWords.startTicks, asWords.text) : null);
    } else {
      await this.onTitle((clipId) => this.host.edit(applied(clipId), this.openingIdentity));
    }
  }

  /** Gives the title the look saved as `name`, with its animations. */
  async applySavedLook(name: string): Promise<void> {
    this.chosen = { tab: "presets", id: name };
    const opening = this.openingIdentity;
    await this.onTitle((clipId) => this.host.sendChange(() => textBackend.applyTitleStyle(clipId, name, opening)));
    await this.showMotion("whole");
  }

  /** Saves the title's look under the first free name ("Style 3"). */
  async saveLook(): Promise<void> {
    await this.commitWords();
    const { clipId, library, openingIdentity } = this;
    if (clipId === null || !library || !this.title) {
      return;
    }
    let number = 1;
    while (savedStyleNamed(library.titleStyles, translate("title.savedName", { number }))) {
      number += 1;
    }
    const name = translate("title.savedName", { number });
    await this.changeSavedLooks(async () => (await textBackend.saveTitleStyle(clipId, name, openingIdentity)).styles);
    this.chosen = { tab: "presets", id: name };
  }

  async deleteSavedLook(name: string): Promise<void> {
    await this.changeSavedLooks(() => textBackend.deleteTitleStyle(name));
  }

  private async changeSavedLooks(change: () => Promise<TextLibraryView["titleStyles"]>): Promise<void> {
    try {
      const titleStyles = await change();
      this.library = this.library && { ...this.library, titleStyles };
    } catch (error) {
      this.host.failure = describeEditorFailure(error);
    }
  }

  // ----- Style -----

  /** Changes the title's font, letters or effects: only what `changes` names, and nothing when it has them. */
  async change(changes: TextChanges): Promise<void> {
    await this.onTitle(async (clipId) => {
      const text = this.title?.text;
      if (text && hasAlready(text, changes)) {
        return;
      }
      this.chosen = null;
      await this.host.edit({ type: "setClipText", clipId, changes }, this.openingIdentity);
    });
  }

  async chooseLook(look: ReadyLook): Promise<void> {
    await this.onTitle(async () => {
      const fontSize = this.title?.text?.fontSize;
      if (fontSize !== undefined) {
        await this.change(changesOfLook(look, fontSize));
      }
    });
  }

  /**
   * A slider moved to `value`, or was left (`null`): what it tries out needs
   * the words sent and the title there. Asked at each move: words can be typed
   * between two.
   */
  sliderMoved(value: number | null): void {
    if (value !== null) {
      this.endMotion();
      void this.commitWords();
      void this.titleId();
    }
    this.isTrying = value !== null;
  }

  // ----- Animations -----

  /** The animation edits of the sheet's title (the desktop's, through this editor); `null` without a title. */
  get animations(): TextAnimationEdits | null {
    return this.clipId === null ? null : this.animationsOf(this.clipId);
  }

  private animationsOf(clipId: number): TextAnimationEdits {
    return new TextAnimationEdits(this.editor(), this.openingIdentity, clipId);
  }

  /** Gives the title's `edge` an animation (or none), and shows it. */
  async chooseAnimation(edge: ClipEdgeName, kind: TextAnimationKind | "none"): Promise<void> {
    await this.onTitle((clipId) => this.animationsOf(clipId).chooseKind(edge, kind));
    await this.showMotion(edge);
  }

  async setDirection(edge: ClipEdgeName, direction: TextSlideDirection): Promise<void> {
    await this.onTitle((clipId) => this.animationsOf(clipId).setDirection(edge, direction));
    await this.showMotion(edge);
  }

  async setDuration(edge: ClipEdgeName, seconds: number): Promise<void> {
    await this.onTitle((clipId) => this.animationsOf(clipId).setDuration(edge, seconds));
    await this.showMotion(edge);
  }

  async chooseLoop(kind: TextLoopKind | "none"): Promise<void> {
    await this.onTitle((clipId) => this.animationsOf(clipId).chooseLoopKind(kind));
    await this.showMotion("loop");
  }

  async setLoopPeriod(seconds: number): Promise<void> {
    await this.onTitle((clipId) => this.animationsOf(clipId).setLoopPeriod(seconds));
    await this.showMotion("loop");
  }

  /** Plays once on the preview the `part` of the title just chosen, then stands where its words all show. */
  private async showMotion(part: MotionPart): Promise<void> {
    const view = this.host.view;
    const title = this.title;
    if (!this.isOpen || !view || !title) {
      return;
    }
    this.endMotion();
    const motion = motionOf(title, part);
    if (!motion) {
      this.standOnWholeWords();
      return;
    }
    const standsAtTicks = wholeWordsMoment(title, motion.untilTicks, frameRateOf(view));
    this.host.seek(motion.fromTicks);
    const playing = this.host.play();
    this.motion = { untilTicks: motion.untilTicks, standsAtTicks };
    await playing;
  }

  /** The playhead moved or playback stopped: what was playing after a choice ends in its time. */
  followMotion(): void {
    if (this.motion && (!this.host.isPlaying || this.host.playheadTicks >= this.motion.untilTicks)) {
      this.endMotion();
    }
  }

  private endMotion(): void {
    const motion = this.motion;
    if (motion) {
      this.motion = null;
      this.host.pause();
      this.host.seek(motion.standsAtTicks);
    }
  }

  /** The playhead goes where the title's words all show, when they do not there. */
  private standOnWholeWords(): void {
    const view = this.host.view;
    const title = this.title;
    if (view && title) {
      const moment = wholeWordsMoment(title, this.host.playheadTicks, frameRateOf(view));
      if (moment !== this.host.playheadTicks) {
        this.host.seek(moment);
      }
    }
  }

  // ----- On the preview -----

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

  /** The project was left (closed, or another opened): nothing more is sent. */
  forget(): void {
    this.overlayNumber += 1;
    this.sheetNumber += 1;
    this.isOpen = false;
    this.isTrying = false;
    this.hasUnsentWords = false;
    this.sentWords = null;
    this.motion = null;
    this.creation = null;
    this.clipId = null;
    this.openingIdentity = null;
    this.overlay = null;
  }

  /** A new view: the sheet closes when its title is gone (deleted, or another opening shown), its words with it. */
  viewChanged(): void {
    if (!this.isOpen) {
      return;
    }
    const isElsewhere = this.host.view?.openingIdentity !== this.openingIdentity;
    if (isElsewhere || (this.clipId !== null && this.title === null)) {
      this.hasUnsentWords = false;
      this.sentWords = null;
      this.motion = null;
      this.isTrying = false;
      this.isOpen = false;
      this.host.dropTrial();
    } else {
      this.followProject();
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

/** Title `clipId`, on whichever track it is. */
function textClipOf(view: ProjectView, clipId: number): ClipView | null {
  const clip = findClip(view, clipId);
  return clip?.kind === "text" ? clip : null;
}

/** What the field shows for `title`: nothing while it only says "Your text". */
function typedWordsOf(title: ClipView): string {
  const words = title.text?.text ?? "";
  return words === translate("title.placeholder") ? "" : words;
}

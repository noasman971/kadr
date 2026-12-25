// The mobile picture tool (phase 9n, decision record 0153): *Picture*, with a
// clip selected, opens a sheet on its colour (four sliders first, the rest
// under *Advanced*), a colour look (one of Kadr's own, decision record 0158, or a
// `.cube` file), its frame (mirror, a
// quarter turn, crop by dragging the picture's edges on the preview), the
// background behind it, a chroma key, its blend mode and its stabilisation.
// With the sheet closed, a selected clip is moved with one finger on the
// preview and pinched with two (`ClipPictureOverlay`).
//
// The sheet keeps the clip and the opening it was opened on: every request
// names them, never the selection of the moment. The stabilisation runs in
// the background (`start_clip_stabilization`); its events are numbered, and
// those of an analysis stopped or of a project left are ignored.

import type {
  BackgroundFillKind,
  BlendModeName,
  ChromaKeyView,
  ClipOverlay,
  ClipView,
  ColorSettings,
  CopiedSetting,
  CropView,
  EditNotice,
  EditRequest,
  EditResponse,
  ProjectView,
  StabilizationEvent,
} from "$desktop/api/types";
import { LookTileLoader, lookTilesWanted } from "$desktop/color/lookTiles";
import { NO_LOOK, chosenTileOf, copiedMessageKey, hasOtherClipsToChange, type LookTileId } from "$desktop/color/readyLooks";
import type { RgbaPicture } from "$desktop/api/binaryMessages";
import { changedValues, pictureValuesAt } from "$desktop/preview/pictureGestures";

import * as backend from "../api/editorBackend";
import { momentComingOnto } from "../editing/clipMoments";
import { clipOfView } from "../editing/cutMarks";
import { frameRateOf } from "../editing/mainTrack";
import { overlayOf } from "../editing/overlayLanes";
import { cropChanges } from "../editing/pictureSettings";
import { describeEditorFailure, translate, translateDesktopText } from "../i18n/translate";

/** What the tool needs of the editor. */
export interface PictureToolHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  readonly selectedClipId: number | null;
  notice: string | null;
  failure: string | null;
  /** Says `words` about the last step, with an Undo for that step only. */
  sayWithUndo(words: string): void;
  pause(): void;
  seek(ticks: number): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
  /** The same; answers what the back end notes about it, `null` when it was refused. */
  editForNotices(request: EditRequest, openingIdentity: number | null): Promise<EditNotice[] | null>;
  /** Sends the edit made of the view as the edits asked before it left it. */
  editInTurn(requestFor: (view: ProjectView) => EditRequest | null, openingIdentity: number | null): Promise<number[]>;
  sendChange(change: () => Promise<EditResponse | null>): Promise<number[]>;
  /** Has the user choose a file, the other edits going on meanwhile; `null` when none came. */
  whilePicking<Picked>(pick: () => Promise<Picked | null>): Promise<Picked | null>;
  /** Shows the view an analysis answered with, as an edit's. */
  acceptAnalysisView(view: ProjectView): void;
}

/** The sheet's parts, in the order its chips show them. */
export const PICTURE_TABS = ["color", "look", "frame", "background", "key", "blend", "steady"] as const;
export type PictureTab = (typeof PICTURE_TABS)[number];

/** The parts whose settings can go to the other clips. */
const COPIED_TABS: Partial<Record<PictureTab, CopiedSetting>> = { color: "color", look: "look", background: "background" };

/**
 * closed: no sheet; sheet: the sheet is open; cropping: the sheet made way
 * for the picture's edges on the preview; pickingKey: the next tap on the
 * picture picks the chroma key's colour.
 */
export type PicturePhase = "closed" | "sheet" | "cropping" | "pickingKey";

/** A running stabilisation's progress. */
export interface SteadyingProgress {
  clipId: number;
  analysedFrameCount: number;
  totalFrameCount: number;
}

/** Whether `clip` has a picture the tool changes: a video, a picture or a freeze frame. */
export function hasEditablePicture(clip: ClipView | null | undefined): clip is ClipView {
  return !!clip && clip.hasPicture && (clip.kind === "video" || clip.kind === "image" || clip.kind === "freezeFrame");
}

/** `degrees` turned a quarter clockwise, kept between −180 and 180. */
export function quarterTurnFrom(degrees: number): number {
  const turned = (((degrees + 90 + 180) % 360) + 360) % 360 - 180;
  return Math.round(turned * 10) / 10;
}

export class PictureTool {
  phase = $state<PicturePhase>("closed");
  tab = $state<PictureTab>("color");
  /** The colour sliders under *Advanced* are shown. */
  showsAdvanced = $state(false);
  /** The clip the sheet works on. */
  clipId = $state<number | null>(null);
  /** Where the clip is on the canvas at the playhead; `null` off the clip. */
  overlay = $state<ClipOverlay | null>(null);
  /** The running stabilisation; `null` when none runs. */
  steadying = $state<SteadyingProgress | null>(null);
  /** The clip's frame without a look, then with each of Kadr's; `null` until they are there. */
  lookPictures = $state.raw<RgbaPicture[] | null>(null);
  /** The first of them are on their way: a large video's frame takes a moment. */
  areLookPicturesComing = $state(false);

  private readonly lookTiles = new LookTileLoader(
    (wanted) => backend.getLookTiles(wanted.clipId, wanted.timeTicks, wanted.openingIdentity),
    (pictures) => (this.lookPictures = pictures),
    (areComing) => (this.areLookPicturesComing = areComing),
  );
  private openingIdentity: number | null = null;
  /** Bumped by every overlay asked: older answers are dropped. */
  private overlayNumber = 0;
  /** Bumped by every stabilisation started, and when the project is left: older events are ignored. */
  private analysisNumber = 0;

  constructor(private readonly host: PictureToolHost) {}

  /** The sheet's clip, while it is in the opening the sheet was opened on. */
  get clip(): ClipView | null {
    const view = this.host.view;
    if (!view || this.clipId === null || view.openingIdentity !== this.openingIdentity) {
      return null;
    }
    return clipOfView(view, this.clipId) ?? null;
  }

  /** The selected clip, when the tool can change its picture. */
  get selectedPictureClip(): ClipView | null {
    const view = this.host.view;
    const clipId = this.host.selectedClipId;
    const clip = view && clipId !== null ? clipOfView(view, clipId) : undefined;
    return hasEditablePicture(clip) ? clip : null;
  }

  get isOpen(): boolean {
    return this.phase !== "closed";
  }

  /**
   * The parts shown for the clip: an overlay gets no background, which would
   * hide the main video, unless the computer gave it one (to take it away).
   */
  get tabs(): readonly PictureTab[] {
    const isWithoutBackground = this.isOnOverlay && !this.clip?.backgroundFill;
    return isWithoutBackground ? PICTURE_TABS.filter((tab) => tab !== "background") : PICTURE_TABS;
  }

  /** Whether the sheet's clip is laid over the main video (decision record 0157). */
  private get isOnOverlay(): boolean {
    const view = this.host.view;
    return view !== null && this.clip !== null && overlayOf(view, this.clip.id) !== null;
  }

  /**
   * Opens the sheet on the selected clip, on `tab`: by default where it was
   * left for that clip, and on the colour for another one. The playhead comes
   * onto the clip, so that the preview shows what the sheet changes.
   */
  open(tab?: PictureTab): void {
    const view = this.host.view;
    const clip = this.selectedPictureClip;
    if (!view || !clip) {
      return;
    }
    const { openingIdentity } = view;
    const sameClip = clip.id === this.clipId && openingIdentity === this.openingIdentity;
    this.host.pause();
    this.clipId = clip.id;
    this.openingIdentity = openingIdentity;
    const wanted = tab ?? (sameClip ? this.tab : "color");
    // The clip may have gone over the main video since.
    this.tab = this.tabs.includes(wanted) ? wanted : "color";
    this.phase = "sheet";
    const moment = momentComingOnto(clip, this.host.playheadTicks, frameRateOf(view));
    if (moment !== null) {
      this.host.seek(moment);
    }
  }

  close(): void {
    this.phase = "closed";
  }

  chooseTab(tab: PictureTab): void {
    this.tab = tab;
  }

  toggleAdvanced(): void {
    this.showsAdvanced = !this.showsAdvanced;
  }

  // Colour.

  async setColor(changes: Partial<ColorSettings>): Promise<void> {
    await this.change((clipId) => ({ type: "setClipColor", clipId, changes }));
  }

  /** Removes the colour adjustment, the sharpening and the vignette; the look stays. */
  async resetColor(): Promise<void> {
    await this.change((clipId) => ({ type: "resetClipColor", clipId }));
  }

  /**
   * What the shown part can give the other clips of the video; `null` when it has
   * nothing to give, there is no other clip, or the clip is laid over the video:
   * the button says *the video*, and those over it keep their own looks.
   */
  get copiedSetting(): CopiedSetting | null {
    const clip = this.clip;
    if (!clip || this.isOnOverlay || !hasOtherClipsToChange(this.host.view, clip.id)) {
      return null;
    }
    return COPIED_TABS[this.tab] ?? null;
  }

  /** The other clips of the video become like this one for the shown part's settings (one undo step). */
  async copyToOtherClips(): Promise<void> {
    const { clipId, copiedSetting: setting } = this;
    if (clipId === null || !setting) {
      return;
    }
    const notices = await this.host.editForNotices({ type: "copySettingsToClips", clipId, setting }, this.openingIdentity);
    for (const notice of notices ?? []) {
      if (notice.type !== "settingsCopied") {
        continue;
      }
      const words = translateDesktopText(copiedMessageKey(notice), { count: notice.clipCount });
      if (notice.changedClipCount > 0) {
        this.host.sayWithUndo(words);
      } else {
        this.host.notice = words;
      }
    }
  }

  // Look.

  /** The look part is shown: its tiles follow the clip and the playhead, once it rests. */
  followLookTiles(): void {
    const { clip } = this;
    const { view } = this.host;
    if (view && clip) {
      this.lookTiles.want(lookTilesWanted(view, clip, this.host.playheadTicks));
    }
  }

  /** The look part is no longer shown. */
  leaveLookTiles(): void {
    this.lookTiles.stop();
  }

  /**
   * Gives the clip the look of a tile, or none. The look it has is read once the
   * changes asked before are answered: of two quick taps, the last one counts.
   */
  async chooseLookTile(tile: LookTileId): Promise<void> {
    const { clipId, openingIdentity } = this;
    if (clipId === null || !this.clip) {
      return;
    }
    if (tile === NO_LOOK) {
      await this.changeInTurn((clip) => (clip.colorLut ? { type: "removeClipLut", clipId } : null));
      return;
    }
    await this.host.sendChange(async () => {
      const { view } = this.host;
      const clip = view?.openingIdentity === openingIdentity ? clipOfView(view, clipId) : undefined;
      return clip && chosenTileOf(clip.colorLut) !== tile ? backend.chooseReadyLook(clipId, tile, openingIdentity) : null;
    });
  }

  /**
   * Gives the clip a `.cube` look: `fileName` of the app's looks, or one chosen
   * with the phone's file picker (nothing changes when it is closed). The other
   * edits do not wait for the picker: only the look itself takes its turn
   * (refused when the clip is gone by then).
   */
  async chooseLook(fileName: string | null = null): Promise<void> {
    const { clipId, openingIdentity } = this;
    if (clipId === null || !this.clip) {
      return;
    }
    const lookName = fileName ?? (await this.host.whilePicking(() => backend.pickLookFile()));
    if (lookName === null) {
      return;
    }
    let isAdded = false;
    await this.host.sendChange(async () => {
      const response = await backend.chooseClipLutFile(clipId, lookName, openingIdentity);
      isAdded = true;
      return response;
    });
    if (isAdded) {
      this.host.notice = translate("picture.lookAdded");
    }
  }

  async setLookStrength(strength: number): Promise<void> {
    await this.change((clipId) => ({ type: "setClipLut", clipId, changes: { strength } }));
  }

  // Frame.

  async mirror(direction: "horizontally" | "vertically"): Promise<void> {
    await this.changeInTurn((clip) =>
      direction === "horizontally"
        ? { type: "setClipFlip", clipId: clip.id, horizontally: !clip.isFlippedHorizontally }
        : { type: "setClipFlip", clipId: clip.id, vertically: !clip.isFlippedVertically },
    );
  }

  /** Turns the picture a quarter clockwise, at the playhead (a keyframe there when its turn is animated). */
  async turnQuarter(): Promise<void> {
    const timeTicks = this.host.playheadTicks;
    await this.changeInTurn((clip) => {
      const before = pictureValuesAt(clip, timeTicks);
      const changes = changedValues(before, { ...before, rotation: quarterTurnFrom(before.rotation) });
      return { type: "setClipValues", clipId: clip.id, changes, timeTicks };
    });
  }

  /** Puts the position, size (half of it for an overlay), turn, crop and mirroring back. */
  async resetFrame(): Promise<void> {
    const type = this.isOnOverlay ? "resetOverlayPicture" : "resetClipPicture";
    await this.change((clipId) => ({ type, clipId }));
    void this.refreshOverlay();
  }

  /** The sheet makes way for the picture's edges on the preview. */
  startCropping(): void {
    if (this.clip) {
      this.host.pause();
      this.phase = "cropping";
      void this.refreshOverlay();
    }
  }

  /** A finger dragged an edge of the picture from `before` to `after`. */
  async crop(before: CropView, after: CropView): Promise<void> {
    const changes = cropChanges(before, after);
    if (Object.keys(changes).length > 0) {
      await this.change((clipId) => ({ type: "setClipCrop", clipId, changes }));
    }
    void this.refreshOverlay();
  }

  finishCropping(): void {
    if (this.phase === "cropping") {
      this.phase = "sheet";
    }
  }

  // Background.

  async setBackground(changes: { kind?: BackgroundFillKind; blurStrength?: number; color?: string }): Promise<void> {
    await this.change((clipId) => ({ type: "setClipBackgroundFill", clipId, changes }));
  }

  // Chroma key.

  /** A key colour: adds the key with its usual settings when the clip has none. */
  async setKeyColor(keyColor: string): Promise<void> {
    await this.setKey({ keyColor });
  }

  async setKey(changes: Partial<Omit<ChromaKeyView, "effectId" | "isEnabled">>): Promise<void> {
    await this.change((clipId) => ({ type: "setClipChromaKey", clipId, changes }));
  }

  async removeKey(): Promise<void> {
    await this.change((clipId) => ({ type: "removeClipChromaKey", clipId }));
  }

  /** The next tap on the picture picks the key colour there. */
  startPickingKeyColor(): void {
    if (this.clip) {
      this.host.pause();
      this.phase = "pickingKey";
      void this.refreshOverlay();
    }
  }

  /**
   * Makes the clip's own colour at (`sourceX`, `sourceY`), at the playhead, the
   * key colour of that clip; dropped if the tool is on another one by the answer.
   */
  async pickKeyColorAt(sourceX: number, sourceY: number): Promise<void> {
    const { clipId, openingIdentity } = this;
    if (this.phase !== "pickingKey" || clipId === null) {
      return;
    }
    this.phase = "sheet";
    const isStillOnIt = () => this.clip !== null && this.clipId === clipId && this.openingIdentity === openingIdentity;
    try {
      const keyColor = await backend.pickClipColor(clipId, this.host.playheadTicks, sourceX, sourceY);
      if (isStillOnIt()) {
        await this.setKeyColor(keyColor);
      }
    } catch (error) {
      if (isStillOnIt()) {
        this.host.failure = describeEditorFailure(error);
      }
    }
  }

  cancelPickingKeyColor(): void {
    if (this.phase === "pickingKey") {
      this.phase = "sheet";
    }
  }

  // Blend mode.

  async setBlendMode(blendMode: BlendModeName): Promise<void> {
    await this.change((clipId) => ({ type: "setClipBlendMode", clipId, blendMode }));
  }

  // Stabilisation.

  /** Measures the camera's motion through the clip; it is steadied when the analysis ends. */
  async steady(): Promise<void> {
    const clipId = this.clipId;
    if (clipId === null || !this.clip || this.steadying) {
      return;
    }
    const number = ++this.analysisNumber;
    this.steadying = { clipId, analysedFrameCount: 0, totalFrameCount: 0 };
    try {
      await backend.startClipStabilization(clipId, this.openingIdentity, (event) => this.followSteadying(event, number));
    } catch (error) {
      if (number === this.analysisNumber) {
        this.steadying = null;
        this.host.failure = describeEditorFailure(error);
      }
    }
  }

  /** Stops the analysis; nothing is added (the back end answers *cancelled*). */
  async stopSteadying(): Promise<void> {
    if (this.steadying) {
      await backend.cancelClipStabilization();
    }
  }

  async setSmoothing(smoothingInSeconds: number): Promise<void> {
    await this.changeStabilization((clipId, effectId) => ({
      type: "setStabilizationSettings",
      clipId,
      effectId,
      changes: { smoothingInSeconds },
    }));
  }

  async setSteadyEnabled(isEnabled: boolean): Promise<void> {
    await this.changeStabilization((clipId, effectId) => ({ type: "setStabilizationEnabled", clipId, effectId, isEnabled }));
  }

  async removeSteady(): Promise<void> {
    await this.changeStabilization((clipId, effectId) => ({ type: "removeStabilization", clipId, effectId }));
  }

  // The preview's outline.

  /** Asks where the clip the tool shows is on the canvas at the playhead. */
  async refreshOverlay(): Promise<void> {
    const clip = this.phase === "closed" ? this.selectedPictureClip : this.clip;
    const number = ++this.overlayNumber;
    if (!clip) {
      this.overlay = null;
      return;
    }
    try {
      const overlay = await backend.getClipOverlay(clip.id, this.host.playheadTicks);
      if (number === this.overlayNumber) {
        this.overlay = overlay;
      }
    } catch {
      if (number === this.overlayNumber) {
        this.overlay = null;
      }
    }
  }

  /** The project was left (closed, or another opened): the back end stopped its analysis. */
  forget(): void {
    this.analysisNumber += 1;
    this.overlayNumber += 1;
    this.phase = "closed";
    this.clipId = null;
    this.openingIdentity = null;
    this.overlay = null;
    this.steadying = null;
    this.lookTiles.forget();
  }

  /** A new view: the sheet closes when its clip is gone (deleted, or another opening shown). */
  viewChanged(): void {
    if (this.phase !== "closed" && this.clip === null) {
      this.phase = "closed";
    }
  }

  private async change(request: (clipId: number) => EditRequest): Promise<void> {
    if (this.clipId !== null && this.clip) {
      await this.host.edit(request(this.clipId), this.openingIdentity);
    }
  }

  /**
   * Sends a change counted from what the clip shows once the changes asked
   * before it are made: two quick taps on *Turn* turn it twice. Nothing is sent
   * when `requestFor` answers `null`.
   */
  private async changeInTurn(requestFor: (clip: ClipView) => EditRequest | null): Promise<void> {
    const { clipId, openingIdentity } = this;
    if (clipId !== null && this.clip) {
      await this.host.editInTurn((view) => {
        const clip = clipOfView(view, clipId);
        return clip ? requestFor(clip) : null;
      }, openingIdentity);
    }
  }

  private async changeStabilization(request: (clipId: number, effectId: number) => EditRequest): Promise<void> {
    const stabilization = this.clip?.stabilization;
    if (this.clipId !== null && stabilization) {
      await this.host.edit(request(this.clipId, stabilization.effectId), this.openingIdentity);
    }
  }

  private followSteadying(event: StabilizationEvent, number: number): void {
    const steadying = this.steadying;
    if (number !== this.analysisNumber || !steadying) {
      return;
    }
    switch (event.type) {
      case "progress":
        this.steadying = { ...steadying, analysedFrameCount: event.analysedFrameCount, totalFrameCount: event.totalFrameCount };
        return;
      case "finished":
        this.host.acceptAnalysisView(event.view);
        this.steadying = null;
        this.host.notice = wordsOfSteadied(event.zoomFactor, event.unmeasuredFrameCount);
        return;
      case "failed":
        this.steadying = null;
        this.host.failure = describeEditorFailure({ code: event.code, details: event.details });
        return;
      case "cancelled":
        this.steadying = null;
        this.host.notice = translate("picture.steadyStopped");
        return;
    }
  }
}

/** What a stabilisation did: how much it enlarged the picture, or on how many frames it could not follow the camera. */
function wordsOfSteadied(zoomFactor: number, unmeasuredFrameCount: number): string {
  if (unmeasuredFrameCount === 0) {
    return translate("picture.steadied", { percent: Math.round((zoomFactor - 1) * 100) });
  }
  return translate(unmeasuredFrameCount === 1 ? "picture.steadiedWithOneGap" : "picture.steadiedWithGaps", {
    count: unmeasuredFrameCount,
  });
}

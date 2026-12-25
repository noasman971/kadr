// The state of the editor screen: the project view sent by the back end, the
// playhead, the selection, and files being imported.
//
// The back end owns the project (decision record 0022). This module never
// changes the view itself: it sends requests and replaces the view with the
// answer. A failure becomes a notification in plain words.

import { backend } from "../api/backend";
import type {
  BlurOfClip,
  ClipView,
  EditNotice,
  EditRequest,
  EditResponse,
  ImportFailure,
  ProjectFormatChoice,
  ProjectView,
  SavedTitleStyleResponse,
  TickRange,
  TitleStyle,
  TranscribedSubtitles,
} from "../api/types";
import { namesOfBlurs } from "../blur/unsureMoments";
import { NO_LOOK, chosenTileOf, copiedMessageKey, type LookTileId } from "../color/readyLooks";
import { quoted, t, translations, undoStepDisplayName } from "../i18n/i18n.svelte";
import { snapToFrame, ticksToSeconds, type FrameRate } from "../time/ticks";
import { clipsById, findClip } from "../timeline/clipIndex";
import { describeError } from "./errors";
import { type ToastAction, toasts } from "./toasts.svelte";
import { reusingUnchangedParts } from "./viewReuse";

/** A file shown as "Reading…" in the library while it is probed. */
export interface PendingImport {
  filePath: string;
  fileName: string;
}

/** Undo and redo notices replace each other instead of piling up. */
const HISTORY_TOAST_GROUP = "history";

/**
 * "Frames never analysed" notices about the same blurs replace each other:
 * each step of a transition's length (an arrow key in its field) can bring
 * one. A notice about other blurs stays beside it, or the names of the blurs
 * it announced would go before the user read them.
 */
function blurFramesNeverAnalysedToastGroup(blurs: BlurOfClip[]): string {
  const named = blurs.map(({ clipId, effectId }) => `${clipId}/${effectId}`).sort();
  return `blurFramesNeverAnalysed ${named.join(" ")}`;
}

function fileNameOf(filePath: string): string {
  return filePath.split(/[\\/]/).pop() ?? filePath;
}

class EditorState {
  /**
   * The project shown. Raw: a view is replaced, never changed in place, and
   * following each value of thousands of clips one by one made every edit slow
   * (decision record 0076). A test that needs other clips shows another view.
   */
  view = $state.raw<ProjectView | null>(null);
  playheadTicks = $state(0);
  selectedClipIds = $state<number[]>([]);
  pendingImports = $state<PendingImport[]>([]);
  importFailures = $state<ImportFailure[]>([]);
  /** A title just added: the inspector focuses its words, then clears this. */
  clipToFocusForText = $state<number | null>(null);

  frameRate: FrameRate = $derived({
    numerator: this.view?.settings.frameRateNumerator ?? 30,
    denominator: this.view?.settings.frameRateDenominator ?? 1,
  });

  /** Listeners told about every new view (playback restarts its sound). */
  private viewListeners: Array<(view: ProjectView) => void> = [];

  /** Listeners told when the window leaves its project (the blur tool closes). */
  private projectLeftListeners: Array<() => void> = [];

  /** The last change (edit, undo or redo) sent or waiting to be sent. */
  private lastChange: Promise<unknown> = Promise.resolve();

  onViewChanged(listener: (view: ProjectView) => void): void {
    this.viewListeners.push(listener);
  }

  /**
   * `listener` runs when the window leaves its project, for another one or for
   * home. Returns how to stop listening (a dialog that closes).
   */
  onProjectLeft(listener: () => void): () => void {
    this.projectLeftListeners.push(listener);
    return () => {
      this.projectLeftListeners = this.projectLeftListeners.filter((candidate) => candidate !== listener);
    };
  }

  /**
   * Shows a view from the back end, ignoring answers older than the current one,
   * and answers about a project left since (Claude opened another meanwhile):
   * only `showProject` changes the project shown.
   */
  acceptView(view: ProjectView): void {
    if (this.view && (view.openingIdentity !== this.view.openingIdentity || view.revision < this.view.revision)) {
      return;
    }
    this.view = reusingUnchangedParts(this.view, view);
    const existingClips = clipsById(this.view);
    // A new list would have every clip look again whether it is selected.
    if (!this.selectedClipIds.every((clipId) => existingClips.has(clipId))) {
      this.selectedClipIds = this.selectedClipIds.filter((clipId) => existingClips.has(clipId));
    }
    this.playheadTicks = Math.min(this.playheadTicks, view.durationTicks);
    for (const listener of this.viewListeners) {
      listener(view);
    }
  }

  /**
   * Asks for the project's view again, after the changes asked before it: the
   * disk said something else of its files since (`saveState.svelte.ts`).
   */
  async refreshView(): Promise<void> {
    await this.inOrder(async () => {
      // Not answered: the view of the next change says the same.
      const view = await backend.getProjectView().catch(() => null);
      if (view) {
        this.acceptView(view);
      }
    });
  }

  /** Opens a project view (after creating or opening a project). */
  showProject(view: ProjectView): void {
    this.leaveProject();
    this.view = null;
    this.playheadTicks = 0;
    this.selectedClipIds = [];
    this.pendingImports = [];
    this.importFailures = [];
    this.acceptView(view);
  }

  async createProject(format: ProjectFormatChoice): Promise<boolean> {
    return this.runAndShowProject(() => backend.createProject(t("home.defaultProjectName"), format));
  }

  async openProject(filePath: string): Promise<boolean> {
    return this.runAndShowProject(() => backend.openProject(filePath));
  }

  /**
   * Closes the project once the changes asked so far are saved. Throws when they
   * cannot be: the project stays open, as it was, unless `leavesUnsaved`
   * (`leaving.svelte.ts` asks the user).
   */
  async closeProject(leavesUnsaved: boolean): Promise<void> {
    await this.changesAskedSoFar();
    if (!leavesUnsaved) {
      // Before telling anyone that the project is left: it may not be.
      await backend.finishSaving();
    }
    this.leaveProject();
    await backend.closeProject(leavesUnsaved);
    this.view = null;
  }

  async renameProject(newName: string): Promise<void> {
    await this.runRequest(() => backend.renameProject(newName));
  }

  /**
   * Applies one edit (one undo step); returns the created clips. It goes to the
   * project of `openingIdentity`: the one shown now by default, or the one a
   * component editing a clip was made on (its fields send their value as it
   * closes, maybe after Claude opened another project). If another project is
   * open when it arrives, it is refused.
   */
  async edit(request: EditRequest, openingIdentity: number | null = this.shownOpeningIdentity()): Promise<number[]> {
    const response = await this.applyChange(() => backend.applyEdit(request, openingIdentity));
    return response?.outcome.createdClipIds ?? [];
  }

  /**
   * Removes clips and leaves their gaps (Delete), or closes the gaps too
   * (`closeGaps`, Shift+Delete: later clips of their tracks move earlier), as
   * one undo step. Once they are gone, a notice offers to undo that step only
   * (`undoActionFor`).
   */
  async deleteClips(clipIds: number[], closeGaps = false): Promise<void> {
    if (clipIds.length === 0) {
      return;
    }
    const openingIdentity = this.shownOpeningIdentity();
    const response = await this.applyChange(() =>
      backend.applyEdit({ type: "removeClips", clipIds, closeGaps }, openingIdentity),
    );
    if (!response) {
      return;
    }
    if (clipIds.every((clipId) => !findClip(response.view, clipId))) {
      toasts.show({
        tone: "info",
        message: t(closeGaps ? "toast.clipsDeletedAndGapsClosed" : "toast.clipsDeleted", { count: clipIds.length }),
        action: this.undoActionFor(response.view),
      });
    }
  }

  /**
   * Cuts the silences found out of clip `clipId` (one undo step), in the
   * project of `openingIdentity` (the dialog's: Claude may open another one
   * meanwhile). Returns whether they were cut; a notice then offers to undo
   * that step only (`undoActionFor`).
   */
  async removeSilences(
    clipId: number,
    cuts: TickRange[],
    removedTicks: number,
    openingIdentity: number | null,
  ): Promise<boolean> {
    const response = await this.applyChange(() =>
      backend.applyEdit({ type: "removeSilences", clipId, cuts }, openingIdentity),
    );
    if (!response) {
      return false;
    }
    toasts.show({
      tone: "success",
      message: t("toast.silencesRemoved", {
        count: cuts.length,
        seconds: translations.formatNumber(ticksToSeconds(removedTicks), 1),
      }),
      action: this.undoActionFor(response.view),
    });
    return true;
  }

  /**
   * Gives a clip the look of a `.cube` file (one undo step). The back end reads
   * the file first; an unreadable one is explained and changes nothing. Like
   * `edit`, it goes to the project of `openingIdentity` only: the file dialog
   * stays open while Claude may open another project.
   */
  async chooseLutFile(
    clipId: number,
    filePath: string,
    openingIdentity: number | null = this.shownOpeningIdentity(),
  ): Promise<void> {
    await this.applyChange(() => backend.chooseClipLutFile(clipId, filePath, openingIdentity));
  }

  /**
   * Gives a clip the look of a tile, or takes its look away (one undo step), in
   * the project of `openingIdentity` only. The look it has is read once the
   * changes asked before are answered: of two quick clicks, the last one counts.
   */
  async chooseLookTile(clipId: number, tile: LookTileId, openingIdentity: number | null): Promise<void> {
    await this.applyChange(async () => {
      const clip = this.clipOfOpening(openingIdentity, clipId);
      if (!clip || chosenTileOf(clip.colorLut) === tile) {
        return null;
      }
      return tile === NO_LOOK
        ? backend.applyEdit({ type: "removeClipLut", clipId }, openingIdentity)
        : backend.chooseReadyLook(clipId, tile, openingIdentity);
    });
  }

  /** Gives a title a named style's look (one undo step), in the project of `openingIdentity` only. */
  async applyTitleStyle(
    clipId: number,
    name: string,
    openingIdentity: number | null = this.shownOpeningIdentity(),
  ): Promise<void> {
    await this.applyChange(() => backend.applyTitleStyle(clipId, name, openingIdentity));
  }

  /**
   * Saves a title's look under `name` once the changes asked before it are
   * applied, so the look saved is the one shown. `null` when refused
   * (explained to the user).
   */
  saveTitleStyle(
    clipId: number,
    name: string,
    openingIdentity: number | null = this.shownOpeningIdentity(),
  ): Promise<SavedTitleStyleResponse | null> {
    return this.inOrder(async () => {
      try {
        return await backend.saveTitleStyle(clipId, name, openingIdentity);
      } catch (error) {
        this.showError(error);
        return null;
      }
    });
  }

  /**
   * Resolves once every change asked so far has been answered: background work
   * started then (a loudness measure) sees them in the project.
   */
  changesAskedSoFar(): Promise<void> {
    return this.inOrder(async () => undefined);
  }

  /**
   * Clip `clipId` of the project shown, if that is still the opening
   * `openingIdentity`: the same id in a project opened since is another clip.
   */
  clipOfOpening(openingIdentity: number | null, clipId: number): ClipView | undefined {
    const view = this.view;
    if (!view || view.openingIdentity !== openingIdentity) {
      return undefined;
    }
    return findClip(view, clipId);
  }

  /**
   * Imports an `.srt` file as a new subtitle track (one undo step). The back end
   * reads it first: a broken file is explained, with its line, and changes
   * nothing. The first cue is selected.
   */
  async importSubtitleFile(filePath: string): Promise<void> {
    const createdClipIds = (await this.applyChange(() => backend.importSubtitleFile(filePath)))?.outcome.createdClipIds;
    if (createdClipIds && createdClipIds.length > 0) {
      this.selectedClipIds = createdClipIds;
    }
  }

  /**
   * Adds the cues a transcription found (one undo step), after the changes
   * asked before it. Unlike other changes, a refusal is thrown, not shown: the
   * dialog explains it (the timeline changed meanwhile: start again).
   */
  async addTranscribedSubtitles(subtitles: TranscribedSubtitles): Promise<number[]> {
    return this.inOrder(async () => {
      const response = await backend.addTranscribedSubtitles(subtitles);
      this.acceptView(response.view);
      this.announceNotices(response.outcome.notices, response.view);
      return response.outcome.createdClipIds;
    });
  }

  /** Writes a subtitle track to an `.srt` file, after the changes asked before it. */
  async exportSubtitleFile(trackId: number, filePath: string): Promise<void> {
    await this.inOrder(async () => {
      try {
        const cueCount = await backend.exportSubtitleFile(trackId, filePath);
        toasts.show({
          tone: "success",
          message: t("toast.subtitlesExported", { count: cueCount, name: quoted(fileNameOf(filePath)) }),
        });
      } catch (error) {
        this.showError(error);
      }
    });
  }

  /** Adds a subtitle cue at the playhead, selected, its words focused. */
  async addSubtitleCue(trackId: number | null): Promise<void> {
    const startTicks = snapToFrame(this.playheadTicks, this.frameRate);
    const createdClipIds = await this.edit({
      type: "addSubtitleCue",
      startTicks,
      trackId,
      text: t("subtitles.newCueText"),
    });
    if (createdClipIds.length > 0) {
      this.selectedClipIds = createdClipIds;
      this.clipToFocusForText = createdClipIds[0] ?? null;
    }
  }

  /**
   * Sends a change once the ones before it are answered, and shows its result.
   * Returns the answer, whose view has the change's step on top, or null when
   * the change was refused (explained to the user) or had nothing to do (`send`
   * answers null).
   */
  private applyChange(send: () => Promise<EditResponse | null>): Promise<EditResponse | null> {
    return this.inOrder(async () => {
      try {
        const response = await send();
        if (!response) {
          return null;
        }
        this.acceptView(response.view);
        this.announceNotices(response.outcome.notices, response.view);
        return response;
      } catch (error) {
        this.showError(error);
        return null;
      }
    });
  }

  /** Ctrl+D: copies the clips with everything they have, each after itself; the copies get selected. */
  async duplicateClips(clipIds: number[]): Promise<void> {
    if (clipIds.length === 0) {
      toasts.show({ tone: "info", message: t("clipMenu.nothingToDuplicate") });
      return;
    }
    const createdClipIds = await this.edit({ type: "duplicateClips", clipIds });
    if (createdClipIds.length > 0) {
      this.selectedClipIds = createdClipIds;
    }
  }

  /**
   * Holds the picture video clip `clipId` shows at `timeTicks` for
   * `durationTicks`, pushing the rest of its track later, in the project of
   * `openingIdentity` (the dialog's). The freeze frame gets selected.
   */
  async freezeFrame(
    clipId: number,
    timeTicks: number,
    durationTicks: number,
    openingIdentity: number | null,
  ): Promise<void> {
    const createdClipIds = await this.edit({ type: "freezeFrame", clipId, timeTicks, durationTicks }, openingIdentity);
    if (createdClipIds.length > 0) {
      this.selectedClipIds = createdClipIds;
    }
  }

  /** Adds a title at the playhead (T, the toolbar, the Text tab), selected, its words focused. */
  async addTitle(style: TitleStyle): Promise<void> {
    const text = t(style === "subtitle" ? "title.subtitleText" : style === "bigWord" ? "title.bigWordText" : "title.titleText");
    const startTicks = snapToFrame(this.playheadTicks, this.frameRate);
    const createdClipIds = await this.edit({ type: "addTitle", startTicks, text, style });
    if (createdClipIds.length > 0) {
      this.selectedClipIds = createdClipIds;
      this.clipToFocusForText = createdClipIds[0] ?? null;
    }
  }

  /** Undoes the last step, once the changes made before have been answered. */
  async undo(): Promise<void> {
    await this.undoStep(this.shownOpeningIdentity(), null);
  }

  /**
   * Undoes the step on top of `shown` (the view a notice announced it with),
   * only while it is still the last one: never a step made after it.
   */
  async undoLastStepOf(shown: ProjectView): Promise<void> {
    await this.undoStep(shown.openingIdentity, shown.revision);
  }

  /** Whether the step on top of `shown` is still the last one of the project shown. */
  isLastStepOf(shown: ProjectView): boolean {
    return this.view?.openingIdentity === shown.openingIdentity && this.view.revision === shown.revision;
  }

  /**
   * The Undo of a notice announcing the step on top of `shown` (an edit's
   * answer, Claude's change, a stabilisation or a blur added when its analysis
   * ended): it undoes that step only, in its project, and hides once another
   * step is on top or another project is shown. A plain `undo` would undo
   * whatever step is last when it is clicked, in whatever project is shown
   * then: every notice offering Undo uses this one.
   */
  undoActionFor(shown: ProjectView): ToastAction {
    return {
      label: t("toast.undo"),
      run: () => void this.undoLastStepOf(shown),
      isAvailable: () => this.isLastStepOf(shown),
    };
  }

  private async undoStep(openingIdentity: number | null, revision: number | null): Promise<void> {
    await this.inOrder(async () => {
      const step = this.view?.undoLabel;
      if (step && (await this.runRequest(() => backend.undo(openingIdentity, revision)))) {
        toasts.show({ tone: "info", group: HISTORY_TOAST_GROUP, message: t("toast.undone", { step: undoStepDisplayName(step) }) });
      }
    });
  }

  /** Redoes the last undone step, once the changes made before have been answered. */
  async redo(): Promise<void> {
    const openingIdentity = this.shownOpeningIdentity();
    await this.inOrder(async () => {
      const step = this.view?.redoLabel;
      if (step && (await this.runRequest(() => backend.redo(openingIdentity)))) {
        toasts.show({ tone: "info", group: HISTORY_TOAST_GROUP, message: t("toast.redone", { step: undoStepDisplayName(step) }) });
      }
    });
  }

  /** Imports files: they show as "Reading…" tiles until the back end answers. */
  async importFiles(filePaths: string[]): Promise<number[]> {
    const newPaths = filePaths.filter(
      (filePath) => !this.pendingImports.some((pending) => pending.filePath === filePath),
    );
    if (newPaths.length === 0) {
      return [];
    }
    this.pendingImports = [
      ...this.pendingImports,
      ...newPaths.map((filePath) => ({ filePath, fileName: fileNameOf(filePath) })),
    ];
    this.importFailures = this.importFailures.filter((failure) => !newPaths.includes(failure.filePath));
    try {
      const response = await backend.importMedia(newPaths);
      this.acceptView(response.view);
      this.importFailures = [...this.importFailures, ...response.failures];
      for (const failure of response.failures) {
        toasts.show({
          tone: "error",
          message: t("toast.importFailed", { name: quoted(failure.fileName) }),
          details: failure.details,
        });
      }
      return response.mediaIds;
    } catch (error) {
      this.showError(error);
      return [];
    } finally {
      this.pendingImports = this.pendingImports.filter((pending) => !newPaths.includes(pending.filePath));
    }
  }

  dismissImportFailure(filePath: string): void {
    this.importFailures = this.importFailures.filter((failure) => failure.filePath !== filePath);
  }

  /** Moves the playhead, kept on a frame start and inside the edit. */
  seek(ticks: number): void {
    const duration = this.view?.durationTicks ?? 0;
    this.playheadTicks = snapToFrame(Math.min(Math.max(0, ticks), duration), this.frameRate);
  }

  showError(error: unknown): void {
    const described = describeError(error);
    if (described.message === "") {
      return;
    }
    toasts.show({ tone: "error", message: described.message, details: described.details });
  }

  /**
   * Tells the user what an edit's answer notes; `view` is that answer's
   * project, with the edit's step on top, which an Undo offered undoes only.
   */
  private announceNotices(notices: EditNotice[], view: ProjectView): void {
    for (const notice of notices) {
      if (notice.type === "formatAdopted") {
        toasts.show({
          tone: "info",
          message: t("toast.formatAdopted", {
            width: notice.width,
            height: notice.height,
            name: quoted(notice.mediaName),
          }),
          action: this.undoActionFor(view),
        });
      } else if (notice.type === "transitionsApplied") {
        toasts.show({
          tone: "success",
          // A held frame is a freeze in the video: said in the message, not
          // only in the tooltip, as nothing else shows it from the project inspector.
          message:
            notice.heldFrameCutCount > 0
              ? t("toast.transitionsAppliedWithHeldFrames", {
                  count: notice.cutCount,
                  heldCount: notice.heldFrameCutCount,
                })
              : t("toast.transitionsApplied", { count: notice.cutCount }),
          details:
            notice.heldFrameCutCount > 0
              ? t("toast.transitionsHeldFrames", { count: notice.heldFrameCutCount })
              : undefined,
          action: this.undoActionFor(view),
        });
      } else if (notice.type === "blurFramesNeverAnalysedShown") {
        // Named as the *Blur* section shows them, and pointed to the red
        // stretches: nothing else says the box now stays put on a face.
        const names = namesOfBlurs(view, notice.blurs).map(({ clipName, blurNumber }) =>
          t("toast.blurOfClip", { blur: t("blur.name", { number: blurNumber }), name: quoted(clipName) }),
        );
        if (names.length > 0) {
          toasts.show({
            tone: "info",
            group: blurFramesNeverAnalysedToastGroup(notice.blurs),
            message: t("toast.blurFramesNeverAnalysed", { blurs: names.join(", ") }),
            details: t("toast.blurFramesNeverAnalysedDetails"),
          });
        }
      } else if (notice.type === "subtitlesImported") {
        toasts.show({
          tone: "success",
          message: t("toast.subtitlesImported", { count: notice.cueCount }),
          details: notice.warnings.length > 0 ? notice.warnings.join("\n") : undefined,
          action: this.undoActionFor(view),
        });
      } else if (notice.type === "mediaReplaced") {
        // Said, as the clip looks the same on the timeline: a blur gone would
        // show the face it hid.
        const changes = [
          ...(notice.wasShortened ? [t("toast.mediaReplacedShorter")] : []),
          ...(notice.removedEffectCount > 0 ? [t("toast.mediaReplacedEffectsRemoved", { count: notice.removedEffectCount })] : []),
        ];
        toasts.show({
          tone: "info",
          message: t("toast.mediaReplaced"),
          details: changes.length > 0 ? changes.join("\n") : undefined,
          action: this.undoActionFor(view),
        });
      } else if (notice.type === "settingsCopied") {
        const isDone = notice.changedClipCount > 0;
        toasts.show({
          tone: isDone ? "success" : "info",
          // A second press says so in place of the first one's notice.
          group: `settings-copied-${notice.setting}`,
          message: t(copiedMessageKey(notice), { count: notice.clipCount }),
          // Nothing changed: the last step is another one, not to be undone here.
          action: isDone ? this.undoActionFor(view) : undefined,
        });
      } else if (notice.type === "subtitlesTranscribed") {
        toasts.show(
          notice.cueCount === 0
            ? { tone: "info", message: t("toast.noSpeechFound") }
            : {
                tone: "success",
                message: t("toast.subtitlesTranscribed", { count: notice.cueCount }),
                action: this.undoActionFor(view),
              },
        );
      }
    }
  }

  /**
   * Runs `change` once every change asked before it has been answered.
   *
   * Tauri runs commands on a pool of threads, so two requests sent at once can
   * reach the project in either order: left then right alignment could end up
   * left, and an undo could overtake the edit it was meant to undo. Changes
   * therefore go one at a time, in the order the user made them. A change that
   * fails does not hold back the next ones.
   */
  private inOrder<Result>(change: () => Promise<Result>): Promise<Result> {
    const result = this.lastChange.then(change);
    this.lastChange = result.catch(() => undefined);
    return result;
  }

  /**
   * The opening of the project shown, which a gesture made now is meant for.
   * A component editing one clip keeps the one it was made on, for its requests.
   */
  shownOpeningIdentity(): number | null {
    return this.view?.openingIdentity ?? null;
  }

  /** Tells the listeners that the project shown so far is left. */
  private leaveProject(): void {
    // A copy: a listener may stop listening meanwhile.
    for (const listener of [...this.projectLeftListeners]) {
      listener();
    }
  }

  private async runAndShowProject(request: () => Promise<ProjectView>): Promise<boolean> {
    try {
      this.showProject(await request());
      return true;
    } catch (error) {
      this.showError(error);
      return false;
    }
  }

  private async runRequest(request: () => Promise<ProjectView>): Promise<boolean> {
    try {
      this.acceptView(await request());
      return true;
    } catch (error) {
      this.showError(error);
      return false;
    }
  }
}

export const editor = new EditorState();

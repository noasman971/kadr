// The mobile editor's state (decision records 0047, 0049 and 0125): the
// projects, the open project's view, the playhead, playback with its sound, the
// selected clip or subtitle cue, the export and the automatic subtitles.
// Components read it and call its methods; with the trial's measurement
// session, it is the only place that talks to the back end.
//
// It follows the desktop editor's rules (`$desktop/state/editor.svelte.ts`):
// edits, undo and redo carry the opening of the view they were made on and go
// to the back end one at a time, in order; a view older than the one shown, or
// of another opening, is ignored.

import {
  isCommandError,
  type ClipView,
  type EditNotice,
  type EditRequest,
  type EditResponse,
  type ExportEvent,
  type ProjectView,
  type SpeechModelName,
  type SpeechModelsView,
  type Transcript,
  type TranscriptionStage,
} from "$desktop/api/types";
import { DETECTED_LANGUAGE, timelineHasSound } from "$desktop/subtitles/transcription";
import type { FrameRenderer } from "$desktop/preview/yuvFrameRenderer";
import { TICKS_PER_SECOND, frameIndexAt, snapToFrame, ticksOfFrame } from "$desktop/time/ticks";

import * as backend from "../api/editorBackend";
import type {
  AppFacts,
  GalleryVideo,
  MediaPlacement,
  MediaVideo,
  MobileExportChoices,
  MobileExportFormat,
  PickedFiles,
  PickProgress,
  ProjectStarted,
  ProjectSummary,
} from "../api/editorBackend";
import { fetchTimedPreviewFrame } from "../api/mobileBackend";
import { decodeTimedPreviewFrame } from "../api/timedPreviewFrame";
import {
  clipOf,
  deleteRequestOf,
  frameRateOf,
  lastFrameStartOf,
  mainTrackOf,
  rippleTrimRequestOf,
  splitRequestAt,
  type ClipEdge,
} from "../editing/mainTrack";
import {
  audioClipOf,
  audioDeleteRequestOf,
  audioMoveRequestOf,
  audioTrimRequestOf,
  insertionAt,
  musicPlacementAt,
  type AudioClipOnTrack,
  type ClipTimes,
} from "../editing/audioLanes";
import { momentComingOnto } from "../editing/clipMoments";
import { clipOfView } from "../editing/cutMarks";
import { reorderRequestOf } from "../editing/mainTrackOrder";
import {
  hasMainPicture,
  moveOnTopRequestOf,
  moveToVideoRequestOf,
  overlayOf,
  overlayPlacementAt,
  removeOverlayRequestOf,
  type OverlayOnTrack,
} from "../editing/overlayLanes";
import {
  cueOf,
  cueTextRequestOf,
  cueTimesAfterTrim,
  cueTimingRequestOf,
  removeCueRequestOf,
  splitCueRequestAt,
  type CueOnTrack,
} from "../editing/subtitleLanes";
import { splitTitleRequestAt, titleOf, type TitleOnTrack } from "../editing/titleLanes";
import { DEFAULT_FRAMES_AHEAD, measuredSizes, type PreviewArea } from "../measurement/measurementRun";
import { playFrames, type PixelSize, type PlaybackRecord, type PlayerDependencies } from "../playback/framePlayer";
import type { PreviewZoom } from "../preview/previewZoom";
import { SoundPlayer, type SoundDependencies } from "../playback/soundPlayer";
import { describeEditorFailure, translate, translateUndoLabel } from "../i18n/translate";
import type { MobileMessageKey } from "../i18n/messages.en";
import { BlurTool } from "./blurTool.svelte";
import { ClipMenuTool } from "./clipMenuTool.svelte";
import { PreparedVideos } from "./videoPreparation.svelte";
import { ClipSettingsTool } from "./clipSettings.svelte";
import { shownTrialOf } from "./editTrials";
import { ExportChoicesTool } from "./exportChoices.svelte";
import { ExportCredits } from "./exportCredits.svelte";
import { FormatTool } from "./formatTool.svelte";
import { KeyframeTool, movedOntoKeyframe } from "./keyframeTool.svelte";
import { PictureTool } from "./pictureTool.svelte";
import { SoundFinder } from "./soundFinder.svelte";
import { SubtitleTools } from "./subtitleTools.svelte";
import { TitleTool } from "./titleTool.svelte";
import { TransitionTool } from "./transitionTool.svelte";

/** A finished export, as the export wrote it. */
export interface ExportedVideo {
  filePath: string;
  fileSizeInBytes: number;
  elapsedSeconds: number;
  encoderName: string;
  frameCount: number;
  /** How many of its frames were copied from the videos, not encoded again. */
  copiedFrameCount: number;
}

/**
 * Where the export stands. The user first chooses the video or its sound alone
 * (`choosing`). Once written, the file is moved into the gallery (`saving`,
 * decision record 0049); `gallery` says where it went, `null` when it stayed in
 * the app's folder (Android 9, the computer, or a gallery that did not take it:
 * `hasGalleryFailed`).
 */
export type ExportState =
  | { phase: "idle" }
  | { phase: "choosing" }
  | { phase: "running"; format: MobileExportFormat; fraction: number; filePath: string }
  | { phase: "saving"; format: MobileExportFormat; video: ExportedVideo }
  | {
      phase: "finished";
      format: MobileExportFormat;
      video: ExportedVideo;
      gallery: GalleryVideo | null;
      hasGalleryFailed: boolean;
    }
  | { phase: "failed"; details: string; unreadableFileName?: string | null }
  | { phase: "cancelled" };

/**
 * Where the automatic subtitles stand (decision record 0125): the sheet is
 * closed, the user chooses the language and the model (`models` is `null`
 * while the list loads), the speech is being recognised, or it failed.
 */
export type TranscriptionState =
  | { phase: "closed" }
  | { phase: "choosing"; models: SpeechModelsView | null }
  | { phase: "running"; stage: TranscriptionStage; fraction: number }
  | { phase: "failed"; message: string; details: string };

/**
 * What the editor waits for (decision record 0146): a project being opened or
 * started, whose editor is shown at once, empty, or files being added to the
 * open one. `total` is 0 while there is nothing to count.
 */
export interface Loading {
  what: "project" | "files";
  copied: number;
  total: number;
}

/**
 * A project or files on their way into the editor, or a project of the home
 * screen being changed. It is over once done, or once the user has left it:
 * nothing it still brings is shown then.
 */
interface Load {
  /** How many chosen files leaving now would lose: their copies are under way (0: none that is known). */
  copyingCount: number;
}

/**
 * A zoomed preview's frames have at most this many times more pixels a side:
 * beyond, each frame takes too long to come while the playhead moves.
 */
const LARGEST_ZOOM_DETAIL = 2;

/**
 * How far the playhead moves at once, in ticks, for a picture from a little before to do
 * for a moment: a phone's videos have a whole picture every second.
 */
const DISTANCE_FOR_A_QUICK_PICTURE = TICKS_PER_SECOND;

/** What the pickers answer when no file was chosen, or none had to be. */
const NOTHING_PICKED: PickedFiles = { names: [], failedCount: 0, noSpaceCount: 0 };

/** The cue whose words the sheet edits, and the opening it belongs to. */
export interface CueWordsEditing {
  clipId: number;
  openingIdentity: number;
  /** Its words when the sheet opened. */
  text: string;
}

export class EditorSession {
  facts = $state<AppFacts>({ canPickVideos: false, canShare: false, mediaFolder: "" });
  projects = $state<ProjectSummary[]>([]);
  mediaVideos = $state<MediaVideo[]>([]);
  /** The open project. Always replaced whole, never changed in place: its hundreds of clips are not watched one by one. */
  view = $state.raw<ProjectView | null>(null);
  playheadTicks = $state(0);
  isPlaying = $state(false);
  hasFrame = $state(false);
  /** The selected clip of the main track, or subtitle cue (`null`: none). */
  selectedClipId = $state<number | null>(null);
  /** The clip a finger trims, moves or lifts on the timeline (`null`: none). */
  heldClipId: number | null = null;
  /** The cue whose words the sheet edits (`null`: the sheet is closed). */
  cueWords = $state<CueWordsEditing | null>(null);
  /** A project is being created, opened or picked. */
  isBusy = $state(false);
  /** What is on its way into the editor (`null`: nothing). */
  loading = $state<Loading | null>(null);
  failure = $state<string | null>(null);
  #notice = $state<string | null>(null);
  /**
   * How many notices were shown: the screen fades each one after a moment,
   * and the same words twice in a row are two notices (two undos of a speed
   * change), so it follows this number rather than the words.
   */
  noticesShown = $state(0);

  /**
   * Whether the notice stays until the user closes it (`keepNotice`), or
   * something else is said: the others fade by themselves.
   */
  isNoticeKept = $state(false);

  /** A short message after an undo or redo ("Undone: split a clip"). */
  get notice(): string | null {
    return this.#notice;
  }

  set notice(words: string | null) {
    this.#notice = words;
    this.noticedStep = null;
    this.isNoticeKept = false;
    if (words !== null) {
      this.noticesShown += 1;
    }
  }

  /** The step the notice offers to undo (`null`: none). */
  private noticedStep = $state.raw<{ openingIdentity: number; revision: number } | null>(null);

  /**
   * Says `words` about the last step, and offers to undo it: for a change of many
   * clips at once, made from a sheet that covers the editor's own Undo.
   */
  sayWithUndo(words: string): void {
    this.notice = words;
    this.noticedStep = this.view && { openingIdentity: this.view.openingIdentity, revision: this.view.revision };
  }

  /** Whether the notice offers to undo its step: only while that is the last one. */
  get canUndoNoticedStep(): boolean {
    const { noticedStep: step, view } = this;
    return step !== null && view?.openingIdentity === step.openingIdentity && view.revision === step.revision;
  }

  /** Undoes the step the notice tells of, never one made since. */
  async undoNoticedStep(): Promise<void> {
    if (this.canUndoNoticedStep) {
      await this.historyStep(backend.undo, "undone", this.noticedStep?.revision);
    }
  }

  /**
   * Says `words` until the user closes them: which of the files chosen are
   * missing is said nowhere else, and the user may be in another app while
   * they are copied. Again on the home screen when the project is being left.
   */
  private keepNotice(words: string): void {
    this.notice = words;
    this.isNoticeKept = true;
    if (this.closing) {
      this.closing.filesNotice = words;
    }
  }

  private measuredPreviewArea = $state<PreviewArea>({ cssWidth: 0, cssHeight: 0, devicePixelRatio: 1 });
  /** The part of the picture the preview shows closer (`null`: the whole picture). */
  previewZoom = $state.raw<PreviewZoom | null>(null);
  /** How many times more pixels a side the frames are asked with, for a zoomed preview. */
  private zoomDetail = 1;
  exportState = $state<ExportState>({ phase: "idle" });
  transcription = $state<TranscriptionState>({ phase: "closed" });
  /** The model chosen in the subtitles sheet (`null`: the one the phone offers first). */
  chosenSpeechModel = $state<SpeechModelName | null>(null);
  /** The language chosen there, or `DETECTED_LANGUAGE`. */
  chosenSpeechLanguage = $state<string>(DETECTED_LANGUAGE);

  /**
   * What the last playback showed (each frame and when it was drawn), and
   * whether its sound was the clock: read through DevTools to check the
   * pictures against the sound (docs/android.md, "Mobile editor").
   */
  lastPlayback: { record: PlaybackRecord; hadSound: boolean } | null = null;

  /** The blur tool (phase 9j): a clip's blurs, a box drawn on the preview and followed. */
  readonly blur: BlurTool = new BlurTool(this);
  /** The Sound and Speed sheets (phase 9m, decision record 0142). */
  readonly settings: ClipSettingsTool = new ClipSettingsTool(this);
  /** Subtitles by hand (phase 9q, decision record 0143): a cue at the playhead, an `.srt` file, a track's style. */
  readonly subtitleTools: SubtitleTools = new SubtitleTools(this);
  /** The diamond beside the play button and its curve sheet (phase 9r, decision record 0144). */
  readonly keyframes: KeyframeTool = new KeyframeTool(this);
  /** The title tool (phase 9l): new titles, their words, look and animations, moved and pinched on the preview. */
  readonly title: TitleTool = new TitleTool(this);
  /** The transition tool (phase 9o): a cut's transition, or a clip's start or end. */
  readonly transition: TransitionTool = new TransitionTool(this);
  /** The format tool (phase 9p): the project's shape, background colour and frame rate. */
  readonly format: FormatTool = new FormatTool(this);
  /** The export sheet's choices (phase 9p): what is exported, at which resolution and quality. */
  readonly exportChoices: ExportChoicesTool = new ExportChoicesTool(this);
  /** Whom the last export owes a credit for its sounds (decision record 0156). */
  readonly exportCredits = new ExportCredits();
  /** *Music and sounds*: found on the internet or on the phone, listened to, added (decision record 0156). */
  readonly soundFinder: SoundFinder = new SoundFinder(this);
  /** A clip's picture: colour, look, frame, background, key, blend, stabilisation (decision record 0153). */
  readonly picture: PictureTool = new PictureTool(this);
  /** The menu a long press on a clip opens (decision record 0153). */
  readonly clipMenu: ClipMenuTool = new ClipMenuTool(this);
  /** How far the project's videos are prepared for a quick preview. */
  readonly preparedVideos = new PreparedVideos();

  private renderer: FrameRenderer | null = null;
  private readonly sound = new SoundPlayer(this.soundDependencies());
  private lastChange: Promise<unknown> = Promise.resolve();
  /** The last export's start: over once the back end has answered. */
  private exportStart: Promise<void> = Promise.resolve();
  /** What the user waits for now (`null`: nothing). */
  private load: Load | null = null;
  /** Whether what an earlier page was doing was asked for (`takeUpAgain`). */
  private hasTakenUp = false;
  /** The project being left, with what to say of its files on the home screen; `null` when none is. */
  private closing: { filesNotice: string | null } | null = null;
  private isShowingFrame = false;
  /** Why the last frame could not be shown: no longer said once another one is. */
  private frameFailure: string | null = null;
  private wantedTicks: number | null = null;
  /** The edit under a finger, or the words being typed: shown by the preview and not made yet (`tryOut`, `tryWords`). */
  private trial: EditRequest | null = null;
  private isTryingOut = false;
  /**
   * What was tried out and is being made, the first asked first: the project
   * does not have these yet, and the preview keeps showing them (`shownTrialOf`).
   */
  private sentTrials: EditRequest[] = [];
  /** The moment and the size of the last frame asked or played. */
  private lastAskedFrame: { ticks: number; size: PixelSize } | null = null;
  /** Bumped on every play, pause and seek, so an old playback knows it must stop. */
  private playbackGeneration = 0;
  /**
   * Bumped by every transcription started or stopped, and when the project is
   * left: the answers of an older one are ignored.
   */
  private transcriptionNumber = 0;

  /** The selected clip when it is on the main track. */
  get selectedClip() {
    const view = this.view;
    const track = view ? mainTrackOf(view) : null;
    return track && this.selectedClipId !== null ? clipOf(track, this.selectedClipId) : null;
  }

  /** The selected sound clip and its track, when one on a sound lane is selected (phase 9k). */
  get selectedAudioClip(): AudioClipOnTrack | null {
    const view = this.view;
    return view && this.selectedClipId !== null ? audioClipOf(view, this.selectedClipId) : null;
  }

  /**
   * What the timeline's speaker shows: whether the sound of the main track's
   * videos plays or is silenced; `null` when they have none. A project with
   * another sound silenced, as the speaker did before, is `silenced` too.
   */
  get videosSound(): "playing" | "silenced" | null {
    const main = this.view ? mainTrackOf(this.view) : null;
    if (this.isAnotherSoundMuted || (main?.hasSound && main.isMuted)) {
      return "silenced";
    }
    return main?.hasSound ? "playing" : null;
  }

  /**
   * Whether a track other than the main one has its sound muted: the speaker
   * muted every track before it silenced the videos alone, and nothing else on
   * the phone would turn that sound back on.
   */
  private get isAnotherSoundMuted(): boolean {
    const view = this.view;
    const mainId = view ? mainTrackOf(view)?.id : undefined;
    return view?.tracks.some((track) => track.id !== mainId && track.hasSound && track.isMuted) ?? false;
  }

  /** The selected subtitle cue and its track, when a cue is selected. */
  get selectedCue(): CueOnTrack | null {
    const view = this.view;
    return view && this.selectedClipId !== null ? cueOf(view, this.selectedClipId) : null;
  }

  /** The selected title and its track, when a title is selected. */
  get selectedTitle(): TitleOnTrack | null {
    const view = this.view;
    return view && this.selectedClipId !== null ? titleOf(view, this.selectedClipId) : null;
  }

  /** The selected overlay and its track, when a video or a photo over the main one is selected (decision record 0157). */
  get selectedOverlay(): OverlayOnTrack | null {
    const view = this.view;
    return view && this.selectedClipId !== null ? overlayOf(view, this.selectedClipId) : null;
  }

  /** Whether *Split* can cut: the selected cue, when one is, at the playhead inside it; the main track's clip under the playhead otherwise. */
  get canSplit(): boolean {
    return this.view !== null && this.splitRequest() !== null;
  }

  /** Whether the timeline has something to listen to: a video or a sound on a track that is not muted. */
  get hasSound(): boolean {
    return this.view !== null && timelineHasSound(this.view.tracks);
  }

  /** Draws frames with `renderer` from now on (`null`: none). */
  attachRenderer(renderer: FrameRenderer | null): void {
    this.renderer = renderer;
    if (renderer && this.view) {
      void this.showFrame(this.playheadTicks);
    }
  }

  /** The preview area's size, which frames are asked at. */
  get previewArea(): PreviewArea {
    return this.measuredPreviewArea;
  }

  /**
   * The area is measured once it is on the screen, and an open sheet shrinks
   * it: when it gets larger than the frame it shows, the frame is asked again,
   * or it would stay blurred until the playhead moves.
   */
  set previewArea(area: PreviewArea) {
    this.measuredPreviewArea = area;
    this.sharpenShownFrame();
  }

  /**
   * Shows part of the picture closer (`null`: the whole of it). Once the fingers
   * are off (`isSettled`), the frame is asked again with the detail this shows.
   */
  zoomPreview(zoom: PreviewZoom | null, isSettled: boolean): void {
    this.previewZoom = zoom;
    if (isSettled) {
      this.zoomDetail = Math.min(zoom?.scale ?? 1, LARGEST_ZOOM_DETAIL);
      this.sharpenShownFrame();
    }
  }

  /** Asks the frame shown again when the preview area has room for a larger one. */
  private sharpenShownFrame(): void {
    const asked = this.lastAskedFrame;
    if (!asked || this.isPlaying || !this.view) {
      return;
    }
    const size = this.frameSize();
    if (size.width > asked.size.width || size.height > asked.size.height) {
      void this.showFrame(asked.ticks);
    }
  }

  /** Reads what the home screen lists. */
  async loadHome(): Promise<void> {
    try {
      const [facts, projects, mediaVideos] = await Promise.all([
        backend.appFacts(),
        backend.listProjects(),
        backend.listMediaVideos(),
      ]);
      this.facts = facts;
      this.projects = projects;
      this.mediaVideos = mediaVideos;
    } catch (error) {
      this.failure = describeEditorFailure(error);
    }
    if (!this.hasTakenUp) {
      this.hasTakenUp = true;
      await this.takeUpAgain();
    }
  }

  /**
   * Shows again what an earlier page was doing, once, when this one starts:
   * the project it was editing and its export. Says that files being chosen
   * were lost, and that an export of an earlier run reached the gallery.
   */
  private async takeUpAgain(): Promise<void> {
    const heardEvents: ExportEvent[] = [];
    let hear = (event: ExportEvent): void => {
      heardEvents.push(event);
    };
    try {
      const start = await this.inOrder(() => backend.startPage((event) => hear(event)));
      const isFree = !this.view && !this.load;
      if (start.view && isFree) {
        this.showProject(start.view);
        const standing = start.export;
        if (standing) {
          this.exportState = { phase: "running", format: standing.format, fraction: 0, filePath: standing.filePath };
          void this.exportCredits.ask(start.view.openingIdentity, standing.format);
          hear = (event) => this.followExport(event, standing.format);
          const missedEvents = standing.lastEvent ? [standing.lastEvent, ...heardEvents] : heardEvents;
          missedEvents.forEach(hear);
        }
      }
      if (start.isPickLost && isFree) {
        this.keepNotice(translate("home.pickLost"));
      }
      const savedCount = await backend.publishWaitingExports();
      if (savedCount > 0 && !this.view && !this.load) {
        const words = translate(savedCount === 1 ? "home.oneExportSaved" : "home.exportsSaved", { count: savedCount });
        this.notice = this.notice ? `${this.notice} ${words}` : words;
      }
    } catch (error) {
      this.failure = describeEditorFailure(error);
    }
  }

  /**
   * Opens the photo picker, then starts a project from the chosen videos and
   * photos, one after the other. The editor is shown as soon as the picker
   * closes, and says how many files are copied.
   */
  async pickAndCreateProject(): Promise<boolean> {
    return this.whileBusy(async (load) => {
      const picked = await backend.pickSeveral((progress) => this.followCopies(load, "project", progress));
      if (picked.names.length === 0) {
        return false;
      }
      return this.bringProject(load, () => backend.createProject(picked.names), picked);
    });
  }

  /** Starts a project from a video of the app's media folder. */
  async createProject(mediaFileName: string): Promise<boolean> {
    return this.whileBusy(async (load) => {
      this.loading = { what: "project", copied: 0, total: 0 };
      return this.bringProject(load, () => backend.createProject([mediaFileName]));
    });
  }

  async openProject(fileName: string): Promise<boolean> {
    return this.whileBusy(async (load) => {
      this.loading = { what: "project", copied: 0, total: 0 };
      return this.bringProject(load, async () => ({ view: await backend.openProject(fileName), leftOut: [] }));
    });
  }

  /**
   * Shows the project the back end creates or opens with `bring`; answers
   * whether it did. It takes its turn among the changes: the back end keeps the
   * last project it was given, and closes whichever is open, so a project left
   * while it was on its way must have come, and been closed by that leaving,
   * before the next one is asked for.
   */
  private async bringProject(
    load: Load,
    bring: () => Promise<ProjectStarted>,
    picked: PickedFiles = NOTHING_PICKED,
  ): Promise<boolean> {
    return this.inOrder(async () => {
      if (this.load !== load) {
        return false;
      }
      // The project is made from here on, even if the user leaves.
      load.copyingCount = 0;
      const { view, leftOut } = await bring();
      if (this.load !== load) {
        return false;
      }
      this.showProject(view);
      this.tellFilesLeftOut(leftOut, picked);
      return true;
    });
  }

  /** Shows how far the copies of the files chosen for `load` are, while the user waits for them. */
  private followCopies(load: Load, what: Loading["what"], progress: PickProgress): void {
    if (this.load === load) {
      load.copyingCount = progress.total;
      this.loading = { what, ...progress };
    }
  }

  /**
   * Says that some of the chosen files are missing from the timeline: those
   * `leftOut`, which could not be read, and those of `picked` that were not copied,
   * for want of space or not.
   */
  private tellFilesLeftOut(leftOut: string[], picked: PickedFiles): void {
    const { noSpaceCount } = picked;
    const unreadableCount = leftOut.length + picked.failedCount - noSpaceCount;
    const sentences: string[] = [];
    if (unreadableCount > 0) {
      sentences.push(
        translate(unreadableCount === 1 ? "editor.oneFileLeftOut" : "editor.filesLeftOut", { count: unreadableCount }),
      );
    }
    if (noSpaceCount > 0) {
      sentences.push(
        translate(noSpaceCount === 1 ? "editor.oneFileWithoutSpace" : "editor.filesWithoutSpace", { count: noSpaceCount }),
      );
    }
    if (sentences.length > 0) {
      this.keepNotice(sentences.join(" "));
    }
  }

  /** Renames a project of the home screen; answers whether it was. */
  async renameProject(fileName: string, newName: string): Promise<boolean> {
    return this.changeProjects(() => backend.renameProject(fileName, newName));
  }

  /** Deletes a project of the home screen for good; answers whether it was. */
  async deleteProject(fileName: string): Promise<boolean> {
    return this.changeProjects(() => backend.deleteProject(fileName));
  }

  /**
   * Runs a change of the home screen's projects, once a project left while it
   * was opening is closed (an open one is refused), then lists them again.
   */
  private async changeProjects(change: () => Promise<unknown>): Promise<boolean> {
    const isDone = await this.whileBusy(async () => {
      await this.inOrder(change);
      return true;
    });
    if (isDone) {
      await this.loadHome();
    }
    return isDone;
  }

  /**
   * Leaves the project (it is saved) for the home screen, or the one still on
   * its way: the home screen is then back at once, and a project the back end
   * was already making or opening is closed once it comes.
   */
  async closeProject(): Promise<void> {
    this.notice = null;
    const lostFiles = this.leaveLoad();
    // Tapped twice, the second tap says again what the first one said.
    const closing = (this.closing ??= { filesNotice: null });
    closing.filesNotice = lostFiles ?? closing.filesNotice;
    if (closing.filesNotice !== null) {
      this.keepNotice(closing.filesNotice);
    }
    // What was refused in the editor is over; what fails from now on is said at home.
    this.failure = null;
    this.pauseAndRest();
    // The back end stops its transcription, its blur analysis and its
    // loudness measure when the project closes.
    this.forgetTranscription();
    this.blur.forget();
    this.settings.forget();
    this.subtitleTools.forget();
    this.keyframes.forget();
    // Words still in the field belong to the project left.
    void this.title.commitWords();
    this.title.forget();
    this.transition.forget();
    this.format.forget();
    this.soundFinder.forget();
    this.picture.forget();
    this.clipMenu.forget();
    await this.inOrder(async () => {
      try {
        await backend.closeProject();
      } finally {
        this.closing = null;
      }
      if (this.view) {
        this.view = null;
        this.hasFrame = false;
        this.selectedClipId = null;
        this.cueWords = null;
        // Said again on the home screen: only what is about files, not what the
        // last change said (an undo).
        this.notice = null;
        if (closing.filesNotice !== null) {
          this.keepNotice(closing.filesNotice);
        }
      }
    });
    await this.loadHome();
  }

  /**
   * Stops waiting for what is on its way: the screen can be used again at once.
   * The copies of the files chosen stop too, and those made are deleted, since
   * nothing will use them; so do the sounds being downloaded. Answers the words
   * that say so, `null` when no file is lost.
   */
  private leaveLoad(): string | null {
    const lostCount = (this.load?.copyingCount ?? 0) + this.soundFinder.downloadCount;
    // Also those a tool asked for (a video replacing a clip's). Copies that
    // could not be stopped only take storage.
    void backend.stopCopies().catch(() => undefined);
    this.endLoad();
    if (lostCount === 0) {
      return null;
    }
    return this.view ? filesNotAdded(lostCount, this.view.name) : translate("home.projectNotCreated");
  }

  /** Moves the playhead and shows its frame; stops playback. */
  seek(ticks: number): void {
    const view = this.view;
    if (!view) {
      return;
    }
    this.pause();
    this.playheadTicks = Math.min(snapToFrame(Math.max(0, ticks), frameRateOf(view)), lastFrameStartOf(view));
    void this.showFrame(this.playheadTicks);
  }

  /**
   * Shows the frame at `ticks` without moving the playhead (a trim shows the
   * clip's new edge); the next view or seek shows the playhead's frame again.
   */
  peek(ticks: number): void {
    if (this.view) {
      this.pause();
      void this.showFrame(Math.max(0, ticks));
    }
  }

  togglePlayback(): void {
    if (this.isPlaying) {
      this.pause();
    } else {
      void this.play();
    }
  }

  pause(): void {
    const wasPlaying = this.isPlaying;
    this.playbackGeneration += 1;
    this.isPlaying = false;
    this.sound.stop();
    if (wasPlaying) {
      this.sharpenShownFrame();
    }
  }

  /** Pauses and lets the phone's audio rest at once: the editor is left, or hidden. */
  pauseAndRest(): void {
    this.pause();
    this.sound.rest();
  }

  /**
   * Plays from the playhead (from the start when it is at the end) with its
   * sound, which is the clock: each frame is shown when its sound is heard
   * (decision 0049). Without a sound output it plays silently. Plays up to
   * `untilTicks`, the end by default; answers whether it got there.
   */
  async play(untilTicks: number | null = null): Promise<boolean> {
    const view = this.view;
    if (!view || view.durationTicks <= 0) {
      return false;
    }
    const frameRate = frameRateOf(view);
    const endTicks = Math.min(untilTicks ?? view.durationTicks, view.durationTicks);
    const frameCount = frameIndexAt(Math.max(0, endTicks - 1), frameRate) + 1;
    let firstFrame = frameIndexAt(snapToFrame(this.playheadTicks, frameRate), frameRate);
    if (firstFrame >= frameCount - 1) {
      firstFrame = 0;
    }
    this.playbackGeneration += 1;
    const generation = this.playbackGeneration;
    this.isPlaying = true;
    // Started in the tap's own task: the web view lets sound start only there.
    const startTicks = ticksOfFrame(firstFrame, frameRate);
    const hasSound = await this.sound.start(startTicks, endTicks, view.settings.audioSampleRate);
    if (generation !== this.playbackGeneration) {
      return false;
    }
    const size = this.frameSize();
    const record = await playFrames(
      {
        frameRate,
        firstFrameIndex: firstFrame,
        frameCount: frameCount - firstFrame,
        size,
        framesAhead: DEFAULT_FRAMES_AHEAD,
        shouldStop: () => generation !== this.playbackGeneration,
        slotZeroStartsAt: hasSound ? () => this.sound.heardAt(startTicks) : undefined,
        skipsFramesExpectedLate: true,
        onFrameShown: (_frameIndex, timeTicks) => {
          this.playheadTicks = timeTicks;
          this.lastAskedFrame = { ticks: timeTicks, size };
          this.hasFrame = true;
        },
      },
      this.playerDependencies(),
    );
    this.lastPlayback = { record, hadSound: hasSound };
    // A frame missing among others is not worth a word: the next one replaced
    // it. One missing at the end is asked again, still: that says what failed.
    const missedFrame = frameMissedAtTheEnd(record);
    if (generation !== this.playbackGeneration) {
      if (missedFrame !== null && !this.isPlaying) {
        void this.showFrame(this.playheadTicks);
      }
      return false;
    }
    // The end: the last frame's sound has been heard, and the output can rest.
    this.isPlaying = false;
    this.sound.stop();
    if (missedFrame === null) {
      this.sharpenShownFrame();
    } else {
      this.playheadTicks = ticksOfFrame(missedFrame, frameRate);
      void this.showFrame(this.playheadTicks);
    }
    return true;
  }

  /**
   * Plays from `startTicks` to `endTicks` once (a transition just chosen);
   * answers whether it got there: not when paused, or started again meanwhile.
   */
  async playStretch(startTicks: number, endTicks: number): Promise<boolean> {
    const view = this.view;
    if (!view) {
      return false;
    }
    this.pause();
    this.playheadTicks = Math.min(snapToFrame(Math.max(0, startTicks), frameRateOf(view)), lastFrameStartOf(view));
    return this.play(endTicks);
  }

  /** Selects a clip of the main track, a subtitle cue, a sound, a title or an overlay (`null`: none); the last two come onto the preview. */
  select(clipId: number | null): void {
    this.selectedClipId = clipId;
    if (this.selectedTitle) {
      this.title.showSelected();
    } else if (this.selectedOverlay) {
      this.showClip(this.selectedOverlay.clip);
    }
  }

  /** Brings the playhead onto `clip`, when it is not on it. */
  private showClip(clip: ClipView): void {
    const moment = this.view ? momentComingOnto(clip, this.playheadTicks, frameRateOf(this.view)) : null;
    if (moment !== null) {
      this.seek(moment);
    }
  }

  /**
   * Cuts in two the selected cue at the playhead (when a cue is selected), or
   * the main track's clip under the playhead; the second half is selected.
   */
  async splitAtPlayhead(): Promise<void> {
    const request = this.splitRequest();
    if (request) {
      const created = await this.edit(request);
      this.selectedClipId = created[0] ?? this.selectedClipId;
    }
  }

  /**
   * Deletes the selected clip, the rest of the main track closing up, or the
   * selected cue, the later cues staying where they are.
   */
  async deleteSelected(): Promise<void> {
    if (this.selectedClipId !== null) {
      const clipId = this.selectedClipId;
      // Cues, titles and overlays leave their place empty; the main track closes up.
      const request =
        this.selectedCue || this.selectedTitle
          ? removeCueRequestOf(clipId)
          : this.selectedAudioClip
            ? audioDeleteRequestOf(clipId)
            : this.selectedOverlay
              ? removeOverlayRequestOf(clipId)
              : deleteRequestOf(clipId);
      this.selectedClipId = null;
      await this.edit(request);
    }
  }

  /**
   * *Add* (phase 9k, decision records 0141 and 0146): videos and photos chosen
   * in the photo picker, inserted one after the other at the main track's cut
   * nearest where the playhead was at the tap, the later clips moving on; their
   * import and placement one undo step. A clip added alone is selected.
   */
  async addMedia(): Promise<void> {
    await this.addPickedFiles(
      (load) => backend.pickSeveral((progress) => this.followCopies(load, "files", progress)),
      insertionAt,
    );
  }

  /** *From my phone* in *Music and sounds*: a sound chosen in the file picker, starting where the playhead was at the tap, on a sound lane. */
  async addMusic(): Promise<void> {
    await this.addPickedFiles(
      async () => {
        const fileName = await backend.pickMedia("sound");
        return { ...NOTHING_PICKED, names: fileName === null ? [] : [fileName] };
      },
      musicPlacementAt,
    );
  }

  /**
   * *Overlay* (decision record 0157): videos and photos chosen in the photo
   * picker, laid over the main video from where the playhead was at the tap, at
   * half its size, one after the other; the first one is selected.
   */
  async addOverlay(): Promise<void> {
    if (!this.view) {
      return;
    }
    if (!hasMainPicture(this.view)) {
      this.notice = translate("overlay.addVideoFirst");
      return;
    }
    await this.addPickedFiles(
      (load) => backend.pickSeveral((progress) => this.followCopies(load, "files", progress)),
      overlayPlacementAt,
    );
  }

  /** *Move on top*: clip `clipId` of the main track goes over the others, which close up. */
  async moveClipOnTop(clipId: number): Promise<void> {
    await this.editShown((view) => moveOnTopRequestOf(view, clipId));
    this.showIfStillSelected(clipId);
  }

  /** *Move to the video*: overlay `clipId` goes into the main track, at the cut nearest the playhead. */
  async moveOverlayToVideo(clipId: number): Promise<void> {
    const askedTicks = this.playheadTicks;
    await this.editShown((view) => moveToVideoRequestOf(view, clipId, askedTicks));
    this.showIfStillSelected(clipId);
  }

  /** The clip just moved elsewhere is shown, unless the user turned to something else meanwhile. */
  private showIfStillSelected(clipId: number): void {
    const clip = this.view && this.selectedClipId === clipId ? clipOfView(this.view, clipId) : undefined;
    if (clip) {
      this.showClip(clip);
    }
  }

  /**
   * The timeline's speaker: silences the main track's videos, the music and the
   * sounds playing on, or turns their sound back on; every sound at once when
   * another one is silenced, for nothing else on the phone does it.
   */
  async toggleVideosSound(): Promise<void> {
    const main = this.view ? mainTrackOf(this.view) : null;
    if (this.isAnotherSoundMuted) {
      await this.edit({ type: "setAllTracksMuted", isMuted: false });
    } else if (main) {
      await this.edit({ type: "setTrackMuted", trackId: main.id, isMuted: !main.isMuted });
    }
  }

  /** Moves the main track's clip `clipId` to `place` in its order (a long press and a drag). */
  async reorderClip(clipId: number, place: number): Promise<void> {
    const view = this.view;
    const track = view ? mainTrackOf(view) : null;
    const request = track ? reorderRequestOf(track, clipId, place) : null;
    if (request) {
      this.selectedClipId = clipId;
      await this.edit(request);
    }
  }

  // What a finger does to a clip of the timeline names the clip it held, never
  // the selection: files added meanwhile can have taken it.

  /** Moves the sound clip `clipId` to start at `startTicks` on its lane. */
  async moveAudioClip(clipId: number, startTicks: number): Promise<void> {
    await this.editShown((view) => {
      const found = audioClipOf(view, clipId);
      return found && audioMoveRequestOf(found.clip, startTicks);
    });
  }

  /** Trims the `edge` of the sound clip `clipId` to `times`, nothing else moving. */
  async trimAudioClip(clipId: number, edge: ClipEdge, times: ClipTimes): Promise<void> {
    await this.editShown((view) => {
      const found = audioClipOf(view, clipId);
      return found && audioTrimRequestOf(found.clip, edge, times);
    });
  }

  /**
   * Moves the `edge` of the cue `clipId` by exactly `movedTicks`, from where the cue
   * is by then: files added before it meanwhile move it with the main track.
   */
  async retimeCue(clipId: number, edge: ClipEdge, movedTicks: number): Promise<void> {
    await this.editShown((view) => {
      const found = cueOf(view, clipId);
      if (!found) {
        return null;
      }
      const { track, cue } = found;
      return cueTimingRequestOf(cue, cueTimesAfterTrim(track, cue, edge, movedTicks, frameRateOf(view), view.durationTicks, true));
    });
  }

  /** Opens the sheet that changes the selected cue's words. */
  openCueWords(): void {
    const selected = this.selectedCue;
    const view = this.view;
    if (!selected || !view) {
      return;
    }
    this.pause();
    this.cueWords = { clipId: selected.cue.id, openingIdentity: view.openingIdentity, text: selected.cue.cueText ?? "" };
  }

  /**
   * Gives the cue the sheet was opened on the words `text`, in the project it
   * was opened in, and closes the sheet. Unchanged or empty words change nothing.
   */
  async saveCueWords(text: string): Promise<void> {
    const editing = this.cueWords;
    this.cueWords = null;
    const view = this.view;
    const found = editing && view ? cueOf(view, editing.clipId) : null;
    const request = found ? cueTextRequestOf(found.cue, text) : null;
    if (editing && request) {
      await this.edit(request, editing.openingIdentity);
    }
  }

  closeCueWords(): void {
    this.cueWords = null;
  }

  /** Trims the `edge` of the main track's clip `clipId` so it lasts `durationTicks`, the rest of the track following. */
  async trimClip(clipId: number, edge: ClipEdge, durationTicks: number): Promise<void> {
    await this.editShown((view) => {
      const track = mainTrackOf(view);
      const clip = track && clipOf(track, clipId);
      return clip && rippleTrimRequestOf(clip, edge, durationTicks);
    });
  }

  /** `editInTurn` for the project shown now. */
  private editShown(requestFor: (view: ProjectView) => EditRequest | null): Promise<number[]> {
    return this.editInTurn(requestFor, this.view?.openingIdentity ?? null);
  }

  /**
   * Sends one edit, after those asked before it, for the opening it was made in
   * (the view's by default); answers the clips it created. A value changed at
   * the playhead changes the keyframe under it, when there is one.
   */
  async edit(request: EditRequest, openingIdentity: number | null = this.view?.openingIdentity ?? null): Promise<number[]> {
    if (this.isTryingOut) {
      this.trial = movedOntoKeyframe(request, this.view);
      return [];
    }
    const tried = this.sendTrial();
    return this.inOrder(() => this.applyInTurn(request, openingIdentity, tried));
  }

  /**
   * Sends the edit `requestFor` makes of the view once the edits asked before
   * it are answered: a change counted from what a clip shows (a quarter turn, a
   * mirror) then counts twice when tapped twice, however fast. Nothing is sent
   * when `requestFor` answers `null`, or once the project of `openingIdentity`
   * is no longer the one shown. Not for a change shown live (`tryOut`), which
   * must be known at once.
   */
  async editInTurn(
    requestFor: (view: ProjectView) => EditRequest | null | Promise<EditRequest | null>,
    openingIdentity: number | null,
  ): Promise<number[]> {
    const tried = this.sendTrial();
    return this.inOrder(async () => {
      const view = this.view;
      const request = view && view.openingIdentity === openingIdentity ? await requestFor(view) : null;
      if (!request) {
        this.takeBackTrial(tried);
        return [];
      }
      return this.applyInTurn(request, openingIdentity, tried);
    });
  }

  /**
   * Has the back end make `request`, whose turn has come, and shows its view or
   * why it was refused; `tried` is what the preview showed of it meanwhile.
   */
  private async applyInTurn(
    request: EditRequest,
    openingIdentity: number | null,
    tried: EditRequest | null,
  ): Promise<number[]> {
    try {
      const response = await backend.applyEdit(movedOntoKeyframe(request, this.view), openingIdentity);
      this.forgetSentTrial(tried);
      this.acceptView(response.view);
      if (request.type === "moveClipToOverlay") {
        this.tellSubtitlesRemoved(response.outcome.notices);
      }
      return response.outcome.createdClipIds;
    } catch (error) {
      this.failure = describeEditorFailure(error);
      this.takeBackTrial(tried);
      return [];
    }
  }

  /** Says that a clip moved on top lost its subtitles: it is still heard, and nothing else shows it. */
  private tellSubtitlesRemoved(notices: EditNotice[]): void {
    if (notices.some((notice) => notice.type === "subtitlesRemoved")) {
      this.notice = translate("overlay.subtitlesRemoved");
    }
  }

  /** What is tried out now is what the edit being asked makes: answers it, no longer under a finger. */
  private sendTrial(): EditRequest | null {
    const tried = this.trial;
    this.trial = null;
    if (tried) {
      this.sentTrials.push(tried);
    }
    return tried;
  }

  private forgetSentTrial(tried: EditRequest | null): void {
    this.sentTrials = this.sentTrials.filter((sent) => sent !== tried);
  }

  /** The edit `tried` showed was not made: the preview goes back to the project. */
  private takeBackTrial(tried: EditRequest | null): void {
    if (tried) {
      this.forgetSentTrial(tried);
      this.showPlayheadFrame();
    }
  }

  /**
   * Sends one edit, after those asked before it, for the opening
   * `openingIdentity`; answers what the back end notes about it, `null` when
   * it was refused.
   */
  async editForNotices(request: EditRequest, openingIdentity: number | null): Promise<EditNotice[] | null> {
    return this.inOrder(async () => {
      try {
        const response = await backend.applyEdit(request, openingIdentity);
        this.acceptChange(response.view);
        return response.outcome.notices;
      } catch (error) {
        this.failure = describeEditorFailure(error);
        return null;
      }
    });
  }

  /**
   * Shows on the preview what `change` would do, without doing it: the edit it
   * sends goes to the next frames asked instead of the project (decision record
   * 0147). A slider or a finger on a title calls this as it moves, then makes
   * the change once, when it lifts; `dropTrial` forgets it. Words still being
   * typed are made first: tried out in their place, `change` would show the
   * title with its old ones.
   */
  tryOut(change: () => unknown): void {
    if (this.isPlaying) {
      return;
    }
    void this.title.commitWords();
    this.trial = null;
    this.isTryingOut = true;
    try {
      // The tools send their edit before they first wait for anything.
      change();
    } finally {
      this.isTryingOut = false;
    }
    void this.showFrame(this.playheadTicks);
  }

  /**
   * Shows on the preview the title words `request` would give, as they are
   * typed (`null`: those of the project): at once, even while other words are
   * being made.
   */
  tryWords(request: EditRequest | null): void {
    if (!this.isPlaying) {
      this.trial = request;
      this.sentTrials = [];
      void this.showFrame(this.playheadTicks);
    }
  }

  /** Shows the project as it is again, when an edit was being tried out, but for the words being typed. */
  dropTrial(): void {
    if (this.trial) {
      this.trial = null;
      this.title.showTypedWords();
      this.showPlayheadFrame();
    }
  }

  private showPlayheadFrame(): void {
    if (!this.isPlaying) {
      void this.showFrame(this.playheadTicks);
    }
  }

  /**
   * Sends a change made by another command than `apply_edit` (a title's
   * saved look, a clip's other video), after the edits asked before it; answers
   * the clips it created. The edits asked after it wait for it: a file is
   * chosen and copied before, with `whilePicking`.
   */
  async sendChange(change: () => Promise<EditResponse | null>): Promise<number[]> {
    return this.inOrder(async () => {
      try {
        const response = await change();
        if (!response) {
          return [];
        }
        this.acceptChange(response.view);
        return response.outcome.createdClipIds;
      } catch (error) {
        this.failure = describeEditorFailure(error);
        return [];
      }
    });
  }

  /** Shows the view an analysis answered with (a blur followed), as an edit's; never once its project was closed. */
  acceptAnalysisView(view: ProjectView): void {
    if (this.view) {
      this.acceptView(view);
    }
  }

  async undo(): Promise<void> {
    await this.historyStep(backend.undo, "undone");
  }

  async redo(): Promise<void> {
    await this.historyStep(backend.redo, "redone");
  }

  /**
   * Opens the export sheet on its choices: the video, its sound alone, a GIF
   * or a picture (decision record 0152); what the phone can write is asked once.
   */
  chooseExport(): void {
    if (this.exportState.phase === "running" || this.exportState.phase === "saving") {
      return;
    }
    this.pause();
    this.exportState = { phase: "choosing" };
    void this.exportChoices.loadFormats();
  }

  /**
   * Exports the project to the app's exports' folder: an MP4, its sound alone
   * as an MP3, a GIF or a picture, with the sheet's `choices`.
   */
  async startExport(format: MobileExportFormat, choices: MobileExportChoices = {}): Promise<void> {
    if (this.exportState.phase === "running" || this.exportState.phase === "saving") {
      return;
    }
    this.pause();
    // From the tap on: the back end may take a second to answer (it tries the
    // phone's encoders first), and a second tap must not start another export.
    this.exportState = { phase: "running", format, fraction: 0, filePath: "" };
    const openingIdentity = this.view?.openingIdentity ?? null;
    this.exportStart = this.inOrder(async () => {
      // Before the next edit: these are the credits of the file being written.
      const creditsAsked = this.exportCredits.ask(openingIdentity, format);
      try {
        const started = await backend.startExport(openingIdentity, format, choices, (event) =>
          this.followExport(event, format),
        );
        // A short export may have ended before this answer: its end stays.
        if (this.exportState.phase === "running") {
          this.exportState = { ...this.exportState, filePath: started.filePath };
        }
      } catch (error) {
        this.exportState = { phase: "failed", details: describeEditorFailure(error) };
      }
      await creditsAsked;
    });
    await this.exportStart;
  }

  /** Stops the running export, or the one being started as soon as it runs. */
  async cancelExport(): Promise<void> {
    await this.exportStart;
    if (this.exportState.phase !== "running") {
      return;
    }
    try {
      await backend.cancelExport();
    } catch (error) {
      this.failure = describeEditorFailure(error);
    }
  }

  /** Forgets a finished, failed or cancelled export (not one being moved into the gallery). */
  dismissExport(): void {
    if (this.exportState.phase !== "running" && this.exportState.phase !== "saving") {
      this.exportState = { phase: "idle" };
      this.exportCredits.forget();
      // Only a page that starts would show it again.
      void backend.forgetExport().catch(() => undefined);
    }
  }

  /** Opens the system's share sheet on the finished export. */
  async shareExport(): Promise<void> {
    const state = this.exportState;
    if (state.phase !== "finished") {
      return;
    }
    const video = state.gallery
      ? { galleryUri: state.gallery.uri }
      : { exportFileName: fileNameOf(state.video.filePath) };
    try {
      await backend.shareExport(video, translate(shareTitleOf(state.format)));
    } catch (error) {
      this.failure = describeEditorFailure(error);
    }
  }

  /**
   * Moves the finished export into the gallery (decision record 0049). When
   * that fails, it stays in the app's folder until Kadr starts again and tries
   * again: the sheet says so. The back end logs why.
   */
  private async moveIntoGallery(video: ExportedVideo, format: MobileExportFormat): Promise<void> {
    let gallery: GalleryVideo | null = null;
    let hasGalleryFailed = false;
    try {
      gallery = await backend.publishExport(fileNameOf(video.filePath));
    } catch {
      hasGalleryFailed = true;
    }
    // State objects are proxies: compare the export's path, not the object.
    if (this.exportState.phase === "saving" && this.exportState.video.filePath === video.filePath) {
      this.exportState = { phase: "finished", format, video, gallery, hasGalleryFailed };
    }
  }

  private followExport(event: ExportEvent, format: MobileExportFormat): void {
    switch (event.type) {
      case "progress": {
        const filePath = this.exportState.phase === "running" ? this.exportState.filePath : "";
        const fraction = event.totalFrameCount > 0 ? event.encodedFrameCount / event.totalFrameCount : 0;
        this.exportState = { phase: "running", format, fraction, filePath };
        break;
      }
      case "finished": {
        const video: ExportedVideo = {
          filePath: event.filePath,
          fileSizeInBytes: event.fileSizeInBytes,
          elapsedSeconds: event.elapsedSeconds,
          encoderName: event.encoderName,
          frameCount: event.frameCount,
          copiedFrameCount: event.copiedFrameCount,
        };
        this.exportState = { phase: "saving", format, video };
        void this.moveIntoGallery(video, format);
        break;
      }
      case "failed":
        this.exportState = { phase: "failed", details: event.details, unreadableFileName: event.unreadableFileName };
        break;
      case "cancelled":
        this.exportState = { phase: "cancelled" };
        break;
    }
  }

  /**
   * Undoes or redoes a step of the project shown now, once the changes asked
   * before are answered: the step is the one there is then (a second quick tap
   * undoes the one before), and nothing happens when there is none left. With
   * `onlyAtRevision`, nothing happens either once the project has changed since.
   */
  private async historyStep(
    step: (openingIdentity: number | null) => Promise<ProjectView>,
    done: "undone" | "redone",
    onlyAtRevision?: number,
  ): Promise<void> {
    const openingIdentity = this.view?.openingIdentity ?? null;
    await this.inOrder(async () => {
      const view = this.view;
      if (!view || view.openingIdentity !== openingIdentity || (onlyAtRevision !== undefined && view.revision !== onlyAtRevision)) {
        return;
      }
      const label = done === "undone" ? view.undoLabel : view.redoLabel;
      if (label === null) {
        return;
      }
      try {
        this.acceptChange(await step(openingIdentity));
        this.notice = translate(done === "undone" ? "editor.undone" : "editor.redone", { step: translateUndoLabel(label) });
      } catch (error) {
        this.failure = describeEditorFailure(error);
      }
    });
  }

  /** Opens the subtitles sheet and lists the models (which ones are on the phone, their sizes). */
  async openSubtitles(): Promise<void> {
    if (!this.view || this.transcription.phase === "running") {
      return;
    }
    this.pause();
    this.transcription = { phase: "choosing", models: null };
    const number = this.transcriptionNumber;
    try {
      const models = await backend.listSpeechModels();
      if (number === this.transcriptionNumber && this.transcription.phase === "choosing") {
        this.chosenSpeechModel ??= models.defaultModel;
        this.transcription = { phase: "choosing", models };
      }
    } catch (error) {
      if (number === this.transcriptionNumber) {
        this.transcription = { phase: "failed", message: describeEditorFailure(error), details: "" };
      }
    }
  }

  /** Back to the choice after a failure. */
  async retrySubtitles(): Promise<void> {
    this.transcription = { phase: "closed" };
    await this.openSubtitles();
  }

  /**
   * Recognises the timeline's speech with the chosen model and language, then
   * adds the cues on a new subtitle track (one undo step). The model is
   * downloaded first only when the sheet showed its size and source and the
   * user tapped the button that says so (`allowDownload`).
   */
  async startTranscription(allowDownload: boolean): Promise<void> {
    const view = this.view;
    const state = this.transcription;
    const model = this.chosenSpeechModel;
    if (!view || state.phase !== "choosing" || !state.models || model === null) {
      return;
    }
    const isDownloaded = state.models.models.some((listed) => listed.name === model && listed.isDownloaded);
    this.transcriptionNumber += 1;
    const number = this.transcriptionNumber;
    this.transcription = {
      phase: "running",
      stage: isDownloaded ? "loadingModel" : "downloadingModel",
      fraction: 0,
    };
    const language = this.chosenSpeechLanguage === DETECTED_LANGUAGE ? null : this.chosenSpeechLanguage;
    try {
      const transcript = await backend.transcribeSpeech(
        { model, language, range: null, allowModelDownload: allowDownload && !isDownloaded },
        view.openingIdentity,
        (progress) => {
          if (number === this.transcriptionNumber && this.transcription.phase === "running") {
            this.transcription = { phase: "running", stage: progress.stage, fraction: progress.fraction };
          }
        },
      );
      if (number === this.transcriptionNumber) {
        await this.addTranscript(transcript, number);
      }
    } catch (error) {
      if (number !== this.transcriptionNumber || (isCommandError(error) && error.code === "superseded")) {
        return;
      }
      this.transcription = {
        phase: "failed",
        message: describeEditorFailure(error),
        details: isCommandError(error) ? error.details : "",
      };
    }
  }

  /** Stops the running transcription and closes the sheet. */
  async stopTranscription(): Promise<void> {
    this.forgetTranscription();
    try {
      await backend.stopTranscription();
    } catch (error) {
      this.failure = describeEditorFailure(error);
    }
  }

  /** Closes the subtitles sheet (a running transcription stops). */
  closeSubtitles(): void {
    if (this.transcription.phase === "running") {
      void this.stopTranscription();
    } else {
      this.forgetTranscription();
    }
  }

  /** Adds a transcript's cues, after the edits asked before it. */
  private async addTranscript(transcript: Transcript, number: number): Promise<void> {
    if (transcript.cues.length === 0) {
      this.transcription = { phase: "failed", message: translate("subtitles.nothingHeard"), details: "" };
      return;
    }
    await this.inOrder(async () => {
      try {
        const response = await backend.addTranscribedSubtitles({
          cues: transcript.cues,
          language: transcript.language,
          range: transcript.range,
          trackId: null,
          soundLayout: transcript.soundLayout,
          openingIdentity: transcript.openingIdentity,
        });
        this.acceptView(response.view);
        if (number === this.transcriptionNumber) {
          this.transcription = { phase: "closed" };
        }
        const count = transcript.cues.length;
        this.notice = translate(count === 1 ? "subtitles.oneAdded" : "subtitles.added", { count });
      } catch (error) {
        if (number === this.transcriptionNumber) {
          this.transcription = {
            phase: "failed",
            message: describeEditorFailure(error),
            details: isCommandError(error) ? error.details : "",
          };
        }
      }
    });
  }

  /** Closes the subtitles sheet and ignores what a transcription still sends. */
  private forgetTranscription(): void {
    this.transcriptionNumber += 1;
    this.transcription = { phase: "closed" };
  }

  /** Shows a newly opened project from its start. */
  private showProject(view: ProjectView): void {
    this.pause();
    // The back end stops the transcription, the blur analysis and the
    // loudness measure of the project left.
    this.forgetTranscription();
    this.blur.forget();
    this.settings.forget();
    this.subtitleTools.forget();
    this.keyframes.forget();
    this.title.forget();
    this.transition.forget();
    this.format.forget();
    this.soundFinder.forget();
    this.picture.forget();
    this.clipMenu.forget();
    this.preparedVideos.forget();
    this.view = null;
    this.selectedClipId = null;
    this.cueWords = null;
    this.playheadTicks = 0;
    this.hasFrame = false;
    this.failure = null;
    this.trial = null;
    this.sentTrials = [];
    this.acceptView(view);
  }

  /** Shows the view the user's own change answered with: what was tried out before it is over. */
  private acceptChange(view: ProjectView): void {
    this.trial = null;
    this.acceptView(view);
  }

  /**
   * Shows a view from the back end, ignoring answers older than the current one
   * and answers about another opening; the frame at the playhead is drawn again,
   * with what is under a finger or being typed (an import can end meanwhile).
   */
  private acceptView(view: ProjectView): void {
    const shown = this.view;
    if (shown && (view.openingIdentity !== shown.openingIdentity || view.revision < shown.revision)) {
      return;
    }
    this.view = view;
    const track = mainTrackOf(view);
    const selected = this.selectedClipId;
    if (
      selected !== null &&
      !(track && clipOf(track, selected)) &&
      !cueOf(view, selected) &&
      !titleOf(view, selected) &&
      !overlayOf(view, selected) &&
      !audioClipOf(view, selected)
    ) {
      this.selectedClipId = null;
    }
    if (this.cueWords && !cueOf(view, this.cueWords.clipId)) {
      this.cueWords = null;
    }
    this.blur.viewChanged();
    this.settings.viewChanged();
    this.subtitleTools.viewChanged();
    this.keyframes.viewChanged();
    this.title.viewChanged();
    this.transition.viewChanged();
    this.exportChoices.viewChanged();
    this.picture.viewChanged();
    this.playheadTicks = Math.min(this.playheadTicks, lastFrameStartOf(view));
    this.showPlayheadFrame();
  }

  /**
   * Changes go one at a time, in the order they were made: Tauri runs commands
   * on a pool of threads, so two sent together could reach the project in either
   * order. A change that fails does not hold back the next ones.
   */
  private inOrder<Result>(change: () => Promise<Result>): Promise<Result> {
    const result = this.lastChange.then(change);
    this.lastChange = result.catch(() => undefined);
    return result;
  }

  /**
   * Lets the user choose files with `pick` and adds them where `placementIn`
   * says for the view at the moment they are sent (after the edits asked before
   * them) and the playhead of the moment the tool was used (it can be moved
   * during a long copy), to the opening the tool was used in. Files that come
   * once that project was left are not added, and the user is told.
   */
  private async addPickedFiles(
    pick: (load: Load) => Promise<PickedFiles>,
    placementIn: (view: ProjectView, playheadTicks: number) => MediaPlacement,
  ): Promise<void> {
    const project = this.view;
    if (!project) {
      return;
    }
    const askedTicks = this.playheadTicks;
    this.pause();
    await this.whileBusy(async (load) => {
      const picked = await pick(load).catch((error: unknown): PickedFiles => {
        if (this.load === load) {
          throw error;
        }
        return { ...NOTHING_PICKED, failedCount: 1 };
      });
      const chosenCount = picked.names.length + picked.failedCount;
      if (this.load !== load) {
        // Leaving has already told it when the copies were known to be under way.
        if (load.copyingCount === 0 && chosenCount > 0) {
          this.keepNotice(filesNotAdded(chosenCount, project.name));
        }
        return false;
      }
      if (picked.names.length === 0) {
        return false;
      }
      // Asked before any closing from here on: these files are not lost.
      load.copyingCount = 0;
      // The timeline can be shorter than it was at the tap.
      const placementNow = (view: ProjectView) => placementIn(view, Math.min(askedTicks, lastFrameStartOf(view)));
      await this.inOrder(() => this.placeFiles(picked, placementNow, project.openingIdentity));
      return true;
    });
  }

  /**
   * Has the user choose a file with `pick` for a change of the open project (a
   * clip's other video, a colour look, an `.srt` file) and waits for its copy,
   * outside the changes' queue: the other edits go on meanwhile. Answers what
   * `pick` did; `null` when the user closed the picker, and when the file could
   * not be copied or the project was left meanwhile, which is said. One picker
   * at a time: it does nothing while other files are on their way.
   */
  async whilePicking<Picked>(pick: () => Promise<Picked | null>): Promise<Picked | null> {
    const project = this.view;
    if (!project || this.isBusy) {
      return null;
    }
    this.pause();
    let chosen: Picked | null = null;
    await this.whileBusy(async (load) => {
      this.loading = { what: "files", copied: 0, total: 1 };
      let picked: Picked | null;
      try {
        picked = await pick();
      } catch (error) {
        if (this.load === load) {
          throw error;
        }
        // The copy was stopped, or failed: either way nobody waited for it.
        this.keepNotice(filesNotAdded(1, project.name));
        return false;
      }
      if (this.load !== load) {
        if (picked !== null) {
          this.keepNotice(filesNotAdded(1, project.name));
        }
        return false;
      }
      chosen = picked;
      return true;
    });
    return chosen;
  }

  /**
   * Adds copied files to the project of `openingIdentity`; selects a clip added
   * alone, or the first of several overlays, unless the user is working on the
   * one selected.
   */
  private async placeFiles(
    picked: PickedFiles,
    placementIn: (view: ProjectView) => MediaPlacement,
    openingIdentity: number,
  ): Promise<void> {
    const view = this.view;
    if (!view) {
      return;
    }
    try {
      const placement = placementIn(view);
      const added = await backend.addMediaFiles(picked.names, placement, openingIdentity);
      this.acceptView(added.view);
      this.tellFilesLeftOut(added.leftOut, picked);
      const created = added.outcome.createdClipIds;
      if (created.length > 0 && !this.isWorkingOnClip) {
        if (placement.kind === "overlay") {
          this.select(created[0] ?? null);
        } else {
          this.selectedClipId = created.length === 1 ? (created[0] ?? null) : null;
        }
      }
    } catch (error) {
      // Said even if the project is being left: these files are nowhere.
      this.failure = describeEditorFailure(error);
    }
  }

  /** Whether a sheet or a panel is open on a clip, or a finger is changing one: the selection is not to be taken. */
  get isWorkingOnClip(): boolean {
    return (
      this.heldClipId !== null ||
      this.trial !== null ||
      this.title.isOpen ||
      this.picture.isOpen ||
      this.blur.state.phase !== "closed" ||
      this.settings.sheet !== null ||
      this.transition.target !== null ||
      this.keyframes.curveSheet !== null ||
      this.subtitleTools.styleTrackId !== null ||
      this.clipMenu.isOpen ||
      this.cueWords !== null
    );
  }

  /** Runs `work`, which the user waits for until it ends or they leave: what fails after that is not shown. */
  private async whileBusy(work: (load: Load) => Promise<boolean>): Promise<boolean> {
    const load: Load = { copyingCount: 0 };
    this.load = load;
    this.isBusy = true;
    this.loading = null;
    this.failure = null;
    this.notice = null;
    try {
      return await work(load);
    } catch (error) {
      if (this.load === load) {
        this.failure = describeEditorFailure(error);
      }
      return false;
    } finally {
      if (this.load === load) {
        this.endLoad();
      }
    }
  }

  private endLoad(): void {
    this.load = null;
    this.isBusy = false;
    this.loading = null;
  }

  /** What *Split* would send now: the selected cue's cut, or the main track's. */
  private splitRequest(): EditRequest | null {
    const view = this.view;
    if (!view) {
      return null;
    }
    const selected = this.selectedCue;
    if (selected) {
      return splitCueRequestAt(selected.cue, this.playheadTicks, frameRateOf(view));
    }
    const title = this.selectedTitle;
    if (title) {
      return splitTitleRequestAt(title.title, this.playheadTicks, frameRateOf(view));
    }
    // An overlay cuts like a title: it alone, at the playhead, only when inside it.
    const overlay = this.selectedOverlay;
    if (overlay) {
      return splitTitleRequestAt(overlay.clip, this.playheadTicks, frameRateOf(view));
    }
    // A sound clip cuts like a cue: at the playhead, only when inside it.
    const sound = this.selectedAudioClip;
    if (sound) {
      return splitCueRequestAt(sound.clip, this.playheadTicks, frameRateOf(view));
    }
    return splitRequestAt(view, this.playheadTicks);
  }

  /** The size frames are asked at: the preview area in device pixels, more when it is zoomed. */
  private frameSize(): PixelSize {
    const { width, height } = measuredSizes(this.previewArea).full;
    return { width: Math.round(width * this.zoomDetail), height: Math.round(height * this.zoomDetail) };
  }

  private nextPaint(): Promise<number> {
    return new Promise((resolve) => requestAnimationFrame(resolve));
  }

  /** Web Audio, the back end's mix and the page's clock, for the sound player. */
  private soundDependencies(): SoundDependencies {
    return {
      createOutput: (sampleRate) => new AudioContext({ sampleRate, latencyHint: "playback" }),
      fetchSound: (firstSample, sampleCount) => backend.getTimelineSound(firstSample, sampleCount),
      now: () => performance.now(),
      repeat: (callback, milliseconds) => {
        const timer = setInterval(callback, milliseconds);
        return () => clearInterval(timer);
      },
      wait: (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds)),
      reportFailure: (error) => {
        this.failure = describeEditorFailure(error);
      },
    };
  }

  private playerDependencies(): PlayerDependencies {
    return {
      requestFrame: (timeTicks, size) => fetchTimedPreviewFrame(timeTicks, size.width, size.height),
      drawFrame: (frame) => {
        this.renderer?.draw(frame.frame);
        this.hasFrame = true;
        return Promise.resolve(Number.NaN);
      },
      now: () => performance.now(),
      clockOriginEpochMilliseconds: performance.timeOrigin,
      nextPaint: () => this.nextPaint(),
    };
  }

  /**
   * Shows the frame at `ticks`. One request at a time: while one is on its
   * way, only the newest position is kept (a finger sliding the timeline asks
   * faster than frames arrive).
   */
  private async showFrame(ticks: number): Promise<void> {
    this.wantedTicks = ticks;
    if (this.isShowingFrame) {
      return;
    }
    this.isShowingFrame = true;
    try {
      while (this.wantedTicks !== null) {
        const wanted: number = this.wantedTicks;
        this.wantedTicks = null;
        if (!this.view) {
          continue;
        }
        if (this.previewArea.cssWidth === 0) {
          // Not on the screen yet: asked again once the area is measured.
          this.lastAskedFrame = { ticks: wanted, size: { width: 0, height: 0 } };
          continue;
        }
        const size = this.frameSize();
        const isQuick = this.isFarFromLastFrame(wanted);
        this.lastAskedFrame = { ticks: wanted, size };
        try {
          const tried = shownTrialOf(this.trial ? [...this.sentTrials, this.trial] : this.sentTrials);
          const buffer = await fetchTimedPreviewFrame(wanted, size.width, size.height, tried, isQuick);
          if (this.isPlaying || !this.view) {
            continue;
          }
          this.renderer?.draw(decodeTimedPreviewFrame(buffer).frame);
          this.hasFrame = true;
          if (this.failure === this.frameFailure) {
            this.failure = null;
          }
          this.frameFailure = null;
          if (isQuick) {
            // The exact frame follows, unless the finger is elsewhere already.
            this.wantedTicks ??= wanted;
          }
        } catch (error) {
          this.frameFailure = describeEditorFailure(error);
          this.failure = this.frameFailure;
        }
      }
    } finally {
      this.isShowingFrame = false;
    }
  }

  /**
   * Whether the frame at `ticks` is a jump away in videos not prepared yet, where a
   * picture from a little before comes two or three times sooner than the exact one.
   */
  private isFarFromLastFrame(ticks: number): boolean {
    const last = this.lastAskedFrame;
    return (
      this.preparedVideos.current !== null &&
      last !== null &&
      Math.abs(ticks - last.ticks) >= DISTANCE_FOR_A_QUICK_PICTURE
    );
  }

  /** The playhead moved to frame `frameIndex` (the timeline's step buttons). */
  stepFrames(frames: number): void {
    const view = this.view;
    if (!view) {
      return;
    }
    const frameRate = frameRateOf(view);
    const frameIndex = Math.max(0, frameIndexAt(this.playheadTicks, frameRate) + frames);
    this.seek(ticksOfFrame(frameIndex, frameRate));
  }
}

/** The last frame of a playback when it failed, so the picture shown is an older one; `null` when it did not. */
function frameMissedAtTheEnd(record: PlaybackRecord): number | null {
  const lastFailed = record.failures.at(-1)?.frameIndex ?? null;
  const lastShown = record.shown.at(-1)?.frameIndex ?? -1;
  return lastFailed !== null && lastFailed > lastShown ? lastFailed : null;
}

/** Says that `count` chosen files are not in the project `name`, left before they were ready. */
function filesNotAdded(count: number, name: string): string {
  return translate(count === 1 ? "home.oneFileNotAdded" : "home.filesNotAdded", { count, name });
}

/** The file name at the end of `path` (either separator). */
function fileNameOf(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

export const editorSession = new EditorSession();

/** The share sheet's title for an export of `format`. */
function shareTitleOf(format: MobileExportFormat): MobileMessageKey {
  switch (format) {
    case "mp3":
      return "export.shareSoundTitle";
    case "gif":
    case "png":
    case "jpeg":
      return "export.sharePictureTitle";
    case "mp4":
      return "export.shareTitle";
  }
}

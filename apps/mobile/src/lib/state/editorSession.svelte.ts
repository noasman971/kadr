// The mobile editor's state (decision records 0047 and 0049): the projects, the
// open project's view, the playhead, playback with its sound, the selected
// clip and the export.
// Components read it and call its methods; with the trial's measurement
// session, it is the only place that talks to the back end.
//
// It follows the desktop editor's rules (`$desktop/state/editor.svelte.ts`):
// edits, undo and redo carry the opening of the view they were made on and go
// to the back end one at a time, in order; a view older than the one shown, or
// of another opening, is ignored.

import type { EditRequest, ExportEvent, ProjectView } from "$desktop/api/types";
import type { FrameRenderer } from "$desktop/preview/yuvFrameRenderer";
import { frameIndexAt, snapToFrame, ticksOfFrame } from "$desktop/time/ticks";

import * as backend from "../api/editorBackend";
import type { AppFacts, GalleryVideo, MediaVideo, ProjectSummary } from "../api/editorBackend";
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
import { DEFAULT_FRAMES_AHEAD, measuredSizes, type PreviewArea } from "../measurement/measurementRun";
import { playFrames, type PlaybackRecord, type PlayerDependencies } from "../playback/framePlayer";
import { SoundPlayer, type SoundDependencies } from "../playback/soundPlayer";
import { describeEditorFailure, translate, translateUndoLabel } from "../i18n/translate";

/** A finished export, as the export wrote it. */
export interface ExportedVideo {
  filePath: string;
  fileSizeInBytes: number;
  elapsedSeconds: number;
  encoderName: string;
}

/**
 * Where the export stands. Once written, it is moved into the gallery
 * (`saving`, decision record 0049); `gallery` says where it went, `null` when
 * it stayed in the app's folder (Android 9, the computer, or a failure, which
 * `galleryFailure` explains).
 */
export type ExportState =
  | { phase: "idle" }
  | { phase: "running"; fraction: number; filePath: string }
  | { phase: "saving"; video: ExportedVideo }
  | { phase: "finished"; video: ExportedVideo; gallery: GalleryVideo | null; galleryFailure: string | null }
  | { phase: "failed"; details: string }
  | { phase: "cancelled" };

export class EditorSession {
  facts = $state<AppFacts>({ canPickVideos: false, canShare: false, mediaFolder: "" });
  projects = $state<ProjectSummary[]>([]);
  mediaVideos = $state<MediaVideo[]>([]);
  view = $state<ProjectView | null>(null);
  playheadTicks = $state(0);
  isPlaying = $state(false);
  hasFrame = $state(false);
  selectedClipId = $state<number | null>(null);
  /** A project is being created, opened or picked. */
  isBusy = $state(false);
  failure = $state<string | null>(null);
  /** A short message after an undo or redo ("Undone: split a clip"). */
  notice = $state<string | null>(null);
  previewArea = $state<PreviewArea>({ cssWidth: 0, cssHeight: 0, devicePixelRatio: 1 });
  exportState = $state<ExportState>({ phase: "idle" });

  /**
   * What the last playback showed (each frame and when it was drawn), and
   * whether its sound was the clock: read through DevTools to check the
   * pictures against the sound (docs/android.md, "Mobile editor").
   */
  lastPlayback: { record: PlaybackRecord; hadSound: boolean } | null = null;

  private renderer: FrameRenderer | null = null;
  private readonly sound = new SoundPlayer(this.soundDependencies());
  private lastChange: Promise<unknown> = Promise.resolve();
  private isShowingFrame = false;
  private wantedTicks: number | null = null;
  /** Bumped on every play, pause and seek, so an old playback knows it must stop. */
  private playbackGeneration = 0;

  get selectedClip() {
    const view = this.view;
    const track = view ? mainTrackOf(view) : null;
    return track && this.selectedClipId !== null ? clipOf(track, this.selectedClipId) : null;
  }

  get canSplit(): boolean {
    return this.view !== null && splitRequestAt(this.view, this.playheadTicks) !== null;
  }

  /** Draws frames with `renderer` from now on (`null`: none). */
  attachRenderer(renderer: FrameRenderer | null): void {
    this.renderer = renderer;
    if (renderer && this.view) {
      void this.showFrame(this.playheadTicks);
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
  }

  /** Opens the photo picker, then starts a project from the chosen video. */
  async pickVideoAndCreateProject(): Promise<boolean> {
    return this.whileBusy(async () => {
      const fileName = await backend.pickVideo();
      if (fileName === null) {
        return false;
      }
      this.showProject(await backend.createProject(fileName));
      return true;
    });
  }

  /** Starts a project from a video of the app's media folder. */
  async createProject(mediaFileName: string): Promise<boolean> {
    return this.whileBusy(async () => {
      this.showProject(await backend.createProject(mediaFileName));
      return true;
    });
  }

  async openProject(fileName: string): Promise<boolean> {
    return this.whileBusy(async () => {
      this.showProject(await backend.openProject(fileName));
      return true;
    });
  }

  /** Leaves the project (it is saved) for the home screen. */
  async closeProject(): Promise<void> {
    this.pause();
    await this.inOrder(async () => {
      await backend.closeProject();
      this.view = null;
      this.hasFrame = false;
      this.selectedClipId = null;
    });
    await this.loadHome();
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
    this.playbackGeneration += 1;
    this.isPlaying = false;
    this.sound.stop();
  }

  /**
   * Plays from the playhead (from the start when it is at the end) with its
   * sound, which is the clock: each frame is shown when its sound is heard
   * (decision 0049). Without a sound output it plays silently.
   */
  async play(): Promise<void> {
    const view = this.view;
    if (!view || view.durationTicks <= 0) {
      return;
    }
    const frameRate = frameRateOf(view);
    const frameCount = frameIndexAt(Math.max(0, view.durationTicks - 1), frameRate) + 1;
    let firstFrame = frameIndexAt(snapToFrame(this.playheadTicks, frameRate), frameRate);
    if (firstFrame >= frameCount - 1) {
      firstFrame = 0;
    }
    this.playbackGeneration += 1;
    const generation = this.playbackGeneration;
    this.isPlaying = true;
    // Started in the tap's own task: the web view lets sound start only there.
    const startTicks = ticksOfFrame(firstFrame, frameRate);
    const hasSound = await this.sound.start(startTicks, view.durationTicks, view.settings.audioSampleRate);
    if (generation !== this.playbackGeneration) {
      return;
    }
    const record = await playFrames(
      {
        frameRate,
        firstFrameIndex: firstFrame,
        frameCount: frameCount - firstFrame,
        size: this.frameSize(),
        framesAhead: DEFAULT_FRAMES_AHEAD,
        shouldStop: () => generation !== this.playbackGeneration,
        slotZeroStartsAt: hasSound ? () => this.sound.heardAt(startTicks) : undefined,
        skipsFramesExpectedLate: true,
        onFrameShown: (_frameIndex, timeTicks) => {
          this.playheadTicks = timeTicks;
          this.hasFrame = true;
        },
      },
      this.playerDependencies(),
    );
    this.lastPlayback = { record, hadSound: hasSound };
    if (record.failures[0]) {
      this.failure = record.failures[0].message;
    }
    if (generation === this.playbackGeneration) {
      // The end: the last frame's sound has been heard, and the output can rest.
      this.isPlaying = false;
      this.sound.stop();
    }
  }

  /** Selects a clip of the main track (`null`: none). */
  select(clipId: number | null): void {
    this.selectedClipId = clipId;
  }

  /** Cuts the clip under the playhead in two; the second half is selected. */
  async splitAtPlayhead(): Promise<void> {
    const view = this.view;
    const request = view ? splitRequestAt(view, this.playheadTicks) : null;
    if (request) {
      const created = await this.edit(request);
      this.selectedClipId = created[0] ?? this.selectedClipId;
    }
  }

  /** Deletes the selected clip; the rest of the track closes up. */
  async deleteSelected(): Promise<void> {
    if (this.selectedClipId !== null) {
      const clipId = this.selectedClipId;
      this.selectedClipId = null;
      await this.edit(deleteRequestOf(clipId));
    }
  }

  /** Trims the selected clip's `edge` so it lasts `durationTicks`, the rest of the track following. */
  async trimSelected(edge: ClipEdge, durationTicks: number): Promise<void> {
    const clip = this.selectedClip;
    const request = clip ? rippleTrimRequestOf(clip, edge, durationTicks) : null;
    if (request) {
      await this.edit(request);
    }
  }

  /** Sends one edit, after those asked before it; answers the clips it created. */
  async edit(request: EditRequest): Promise<number[]> {
    const openingIdentity = this.view?.openingIdentity ?? null;
    return this.inOrder(async () => {
      try {
        const response = await backend.applyEdit(request, openingIdentity);
        this.acceptView(response.view);
        return response.outcome.createdClipIds;
      } catch (error) {
        this.failure = describeEditorFailure(error);
        return [];
      }
    });
  }

  async undo(): Promise<void> {
    await this.historyStep(backend.undo, "undone");
  }

  async redo(): Promise<void> {
    await this.historyStep(backend.redo, "redone");
  }

  /** Exports the project to an MP4 in the app's exports' folder. */
  async startExport(): Promise<void> {
    if (this.exportState.phase === "running" || this.exportState.phase === "saving") {
      return;
    }
    this.pause();
    const openingIdentity = this.view?.openingIdentity ?? null;
    await this.inOrder(async () => {
      try {
        const started = await backend.startExport(openingIdentity, (event) => this.followExport(event));
        this.exportState = { phase: "running", fraction: 0, filePath: started.filePath };
      } catch (error) {
        this.exportState = { phase: "failed", details: describeEditorFailure(error) };
      }
    });
  }

  async cancelExport(): Promise<void> {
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
      await backend.shareExport(video, translate("export.shareTitle"));
    } catch (error) {
      this.failure = describeEditorFailure(error);
    }
  }

  /**
   * Moves the finished export into the gallery (decision record 0049); when
   * that fails, it stays in the app's folder and the sheet says why.
   */
  private async moveIntoGallery(video: ExportedVideo): Promise<void> {
    let gallery: GalleryVideo | null = null;
    let galleryFailure: string | null = null;
    try {
      gallery = await backend.publishExport(fileNameOf(video.filePath));
    } catch (error) {
      galleryFailure = describeEditorFailure(error);
    }
    // State objects are proxies: compare the export's path, not the object.
    if (this.exportState.phase === "saving" && this.exportState.video.filePath === video.filePath) {
      this.exportState = { phase: "finished", video, gallery, galleryFailure };
    }
  }

  private followExport(event: ExportEvent): void {
    switch (event.type) {
      case "progress": {
        const filePath = this.exportState.phase === "running" ? this.exportState.filePath : "";
        const fraction = event.totalFrameCount > 0 ? event.encodedFrameCount / event.totalFrameCount : 0;
        this.exportState = { phase: "running", fraction, filePath };
        break;
      }
      case "finished": {
        const video: ExportedVideo = {
          filePath: event.filePath,
          fileSizeInBytes: event.fileSizeInBytes,
          elapsedSeconds: event.elapsedSeconds,
          encoderName: event.encoderName,
        };
        this.exportState = { phase: "saving", video };
        void this.moveIntoGallery(video);
        break;
      }
      case "failed":
        this.exportState = { phase: "failed", details: event.details };
        break;
      case "cancelled":
        this.exportState = { phase: "cancelled" };
        break;
    }
  }

  private async historyStep(
    step: (openingIdentity: number | null) => Promise<ProjectView>,
    done: "undone" | "redone",
  ): Promise<void> {
    const view = this.view;
    if (!view) {
      return;
    }
    const label = done === "undone" ? view.undoLabel : view.redoLabel;
    if (label === null) {
      return;
    }
    const openingIdentity = view.openingIdentity;
    await this.inOrder(async () => {
      try {
        this.acceptView(await step(openingIdentity));
        this.notice = translate(done === "undone" ? "editor.undone" : "editor.redone", { step: translateUndoLabel(label) });
      } catch (error) {
        this.failure = describeEditorFailure(error);
      }
    });
  }

  /** Shows a newly opened project from its start. */
  private showProject(view: ProjectView): void {
    this.pause();
    this.view = null;
    this.selectedClipId = null;
    this.playheadTicks = 0;
    this.hasFrame = false;
    this.notice = null;
    this.failure = null;
    this.acceptView(view);
  }

  /**
   * Shows a view from the back end, ignoring answers older than the current one
   * and answers about another opening; the frame at the playhead is drawn again.
   */
  private acceptView(view: ProjectView): void {
    const shown = this.view;
    if (shown && (view.openingIdentity !== shown.openingIdentity || view.revision < shown.revision)) {
      return;
    }
    this.view = view;
    const track = mainTrackOf(view);
    if (this.selectedClipId !== null && (!track || !clipOf(track, this.selectedClipId))) {
      this.selectedClipId = null;
    }
    this.playheadTicks = Math.min(this.playheadTicks, lastFrameStartOf(view));
    if (!this.isPlaying) {
      void this.showFrame(this.playheadTicks);
    }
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

  private async whileBusy(work: () => Promise<boolean>): Promise<boolean> {
    this.isBusy = true;
    this.failure = null;
    try {
      return await work();
    } catch (error) {
      this.failure = describeEditorFailure(error);
      return false;
    } finally {
      this.isBusy = false;
    }
  }

  /** The size frames are asked at: the preview area in device pixels. */
  private frameSize() {
    return measuredSizes(this.previewArea).full;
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
        const wanted = this.wantedTicks;
        this.wantedTicks = null;
        if (!this.view) {
          continue;
        }
        const size = this.frameSize();
        try {
          const buffer = await fetchTimedPreviewFrame(wanted, size.width, size.height);
          if (this.isPlaying || !this.view) {
            continue;
          }
          this.renderer?.draw(decodeTimedPreviewFrame(buffer).frame);
          this.hasFrame = true;
        } catch (error) {
          this.failure = describeEditorFailure(error);
        }
      }
    } finally {
      this.isShowingFrame = false;
    }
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

/** The file name at the end of `path` (either separator). */
function fileNameOf(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

export const editorSession = new EditorSession();

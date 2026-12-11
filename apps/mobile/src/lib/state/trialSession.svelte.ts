// The trial app's state: the videos, the open one and its proxy, the playhead,
// playback and measurements. Components read it and call its methods; it is the only place
// that talks to the back end.

import type { FrameRenderer } from "$desktop/preview/yuvFrameRenderer";
import { frameIndexAt, snapToFrame, ticksOfFrame } from "$desktop/time/ticks";

import {
  DEFAULT_FRAME_TRANSPORT,
  describeFailure,
  listTrialVideos,
  openTrialVideo,
  proxyStatus,
  requestTimedPreviewFrame,
  saveMeasurementFailure,
  saveMeasurementReport,
  setProxiesEnabled,
  takeMeasurementRequest,
  type FrameTransport,
  type OpenedVideo,
  type ProxyStatus,
  type TrialFolderListing,
} from "../api/mobileBackend";
import { decodeTimedPreviewFrame, type TimedPreviewFrame } from "../api/timedPreviewFrame";
import {
  DEFAULT_FRAMES_AHEAD,
  DEFAULT_PROXY_USE,
  measuredSizes,
  parseMeasurementRequest,
  reportNameFor,
  reportNameIn,
  runMeasurement,
  summaryLinesOf,
  type MeasurementReport,
  type MeasurementRequest,
  type PreviewArea,
} from "../measurement/measurementRun";
import { playFrames, type PlayerDependencies } from "../playback/framePlayer";
import { createGpuCompletionWatcher, type GpuCompletionWatcher } from "../preview/gpuCompletion";

/** How often a proxy being made is asked about, in milliseconds. */
const PROXY_POLL_MILLISECONDS = 500;

/** Where a measurement stands. */
export type MeasurementState =
  | { phase: "idle" }
  | { phase: "running"; progress: string }
  | { phase: "done"; report: MeasurementReport; summaryLines: string[]; savedPath: string }
  | { phase: "failed"; message: string };

export class TrialSession {
  listing = $state<TrialFolderListing | null>(null);
  video = $state<OpenedVideo | null>(null);
  /** The open video's proxy (`null`: not known yet). */
  proxy = $state<ProxyStatus | null>(null);
  playheadTicks = $state(0);
  isPlaying = $state(false);
  hasFrame = $state(false);
  isOpening = $state(false);
  failure = $state<string | null>(null);
  previewArea = $state<PreviewArea>({ cssWidth: 0, cssHeight: 0, devicePixelRatio: 1 });
  measurement = $state<MeasurementState>({ phase: "idle" });

  private renderer: FrameRenderer | null = null;
  private gpu: GpuCompletionWatcher = createGpuCompletionWatcher(null, () => performance.now());
  /** When the GPU had drawn the first frame shown, in milliseconds since the Unix epoch. */
  private firstFrameDrawnAtEpochMilliseconds: number | null = null;
  /** The steps of the start, in milliseconds since the page started (`performance.now()`). */
  private readonly startupMilestones = {
    videosListed: null as number | null,
    videoOpened: null as number | null,
    firstFrameReceived: null as number | null,
  };
  /** How frames travel from the back end (a measurement may choose). */
  private frameTransport: FrameTransport = DEFAULT_FRAME_TRANSPORT;
  private isShowingFrame = false;
  private wantedTicks: number | null = null;
  /** Bumped on every play, pause and seek, so an old playback knows it must stop. */
  private playbackGeneration = 0;

  /** The frame count of the open video. */
  get frameCount(): number {
    const video = this.video;
    if (!video) {
      return 0;
    }
    return frameIndexAt(Math.max(0, video.durationTicks - 1), video.frameRate) + 1;
  }

  get isMeasuring(): boolean {
    return this.measurement.phase === "running";
  }

  /** A few words on the open video's proxy for the top bar (`null`: nothing to say). */
  get proxyLabel(): string | null {
    const proxy = this.proxy;
    switch (proxy?.state) {
      case "making":
        return `proxy ${Math.round(proxy.fraction * 100)} %`;
      case "ready":
        return `proxy ${proxy.widthInPixels}×${proxy.heightInPixels}`;
      case "failed":
        return "no proxy";
      default:
        return null;
    }
  }

  /**
   * Draws frames with `renderer` from now on; `gl` is its WebGL context (to
   * know when the GPU has drawn a frame), `null` for the JavaScript renderer.
   */
  attachRenderer(renderer: FrameRenderer | null, gl: WebGL2RenderingContext | null = null): void {
    this.renderer = renderer;
    this.gpu = createGpuCompletionWatcher(renderer ? gl : null, () => performance.now());
  }

  /**
   * Lists the videos, then runs the measurement a script asked for: the text of
   * `requestText`, which the app took when it started (`null`: none), or, when
   * it is left out, the request still waiting in the trial folder. Without one,
   * opens the first video.
   */
  async start(requestText?: string | null): Promise<void> {
    await this.loadVideos();
    if (requestText === undefined) {
      try {
        requestText = await takeMeasurementRequest();
      } catch (error) {
        this.failure = describeFailure(error);
        requestText = null;
      }
    }
    if (requestText !== null) {
      try {
        await this.measure(parseMeasurementRequest(requestText));
      } catch (error) {
        const message = describeFailure(error);
        this.measurement = { phase: "failed", message };
        // The script that asked waits for the report: tell it why none comes.
        try {
          await saveMeasurementFailure(reportNameIn(requestText), message);
        } catch (saveError) {
          this.failure = `${message} (and the failure could not be saved: ${describeFailure(saveError)})`;
        }
      }
    } else if (!this.video && this.listing?.videos[0]) {
      await this.open(this.listing.videos[0].name);
    }
  }

  async loadVideos(): Promise<void> {
    try {
      this.listing = await listTrialVideos();
      this.startupMilestones.videosListed ??= performance.now();
    } catch (error) {
      this.failure = describeFailure(error);
    }
  }

  async open(name: string): Promise<void> {
    this.pause();
    this.isOpening = true;
    this.failure = null;
    try {
      this.video = await openTrialVideo(name);
      this.proxy = null;
      this.startupMilestones.videoOpened ??= performance.now();
      this.hasFrame = false;
      this.seek(0);
      void this.followProxy(name).catch((error: unknown) => {
        this.failure = describeFailure(error);
      });
    } catch (error) {
      this.failure = describeFailure(error);
    } finally {
      this.isOpening = false;
    }
  }

  /** Leaves the measurement screen: playback stops. */
  leave(): void {
    this.pause();
  }

  /** Moves the playhead and shows its frame; stops playback. */
  seek(ticks: number): void {
    const video = this.video;
    if (!video) {
      return;
    }
    this.pause();
    this.playheadTicks = Math.min(Math.max(0, ticks), Math.max(0, video.durationTicks - 1));
    void this.showFrame(this.playheadTicks);
  }

  /** One frame forwards (`+1`) or backwards (`-1`). */
  step(frames: number): void {
    const video = this.video;
    if (!video) {
      return;
    }
    const frameIndex = frameIndexAt(this.playheadTicks, video.frameRate) + frames;
    this.seek(ticksOfFrame(Math.min(Math.max(0, frameIndex), this.frameCount - 1), video.frameRate));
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
  }

  /** Plays from the playhead to the end at the clip's frame rate. */
  async play(): Promise<void> {
    const video = this.video;
    if (!video || this.isMeasuring) {
      return;
    }
    let firstFrame = frameIndexAt(snapToFrame(this.playheadTicks, video.frameRate), video.frameRate);
    if (firstFrame >= this.frameCount - 1) {
      firstFrame = 0;
    }
    this.playbackGeneration += 1;
    const generation = this.playbackGeneration;
    this.isPlaying = true;
    const record = await playFrames(
      {
        frameRate: video.frameRate,
        firstFrameIndex: firstFrame,
        frameCount: this.frameCount - firstFrame,
        size: this.frameSize(),
        framesAhead: DEFAULT_FRAMES_AHEAD,
        shouldStop: () => generation !== this.playbackGeneration,
        onFrameShown: (_frameIndex, timeTicks) => {
          this.playheadTicks = timeTicks;
          this.hasFrame = true;
        },
      },
      this.playerDependencies(),
    );
    if (record.failures[0]) {
      this.failure = record.failures[0].message;
    }
    if (generation === this.playbackGeneration) {
      this.isPlaying = false;
    }
  }

  /** Runs the measurement protocol, saves the report and shows its summary. */
  async measure(request: MeasurementRequest): Promise<string> {
    this.pause();
    this.measurement = { phase: "running", progress: "Opening the video…" };
    // The report's request names the transport and the proxies' use, the defaults included.
    const transport = request.transport ?? DEFAULT_FRAME_TRANSPORT;
    const proxies = request.proxies ?? DEFAULT_PROXY_USE;
    const measuredRequest: MeasurementRequest = { ...request, transport, proxies };
    this.frameTransport = transport;
    try {
      const name = request.video ?? this.video?.name ?? this.listing?.videos[0]?.name;
      if (!name) {
        throw new Error("no video to measure: copy one into the trial folder first");
      }
      if (this.video?.name !== name) {
        await this.open(name);
      }
      const video = this.video;
      if (!video || video.name !== name) {
        throw new Error(this.failure ?? `${name} could not be opened`);
      }
      // Made first even when not used, so making it never competes with the measurement.
      const proxy = await this.followProxy(name, (fraction) => {
        this.measurement = { phase: "running", progress: `Making the proxy… ${Math.round(fraction * 100)} %` };
      });
      if (proxies === "use" && proxy?.state === "failed") {
        throw new Error(`the proxy of ${name} could not be made: ${proxy.message}`);
      }
      await setProxiesEnabled(proxies === "use");
      // Let the layout settle so the preview area is measured at its final size.
      await this.nextPaint();
      await this.nextPaint();
      const report = await runMeasurement(
        {
          video,
          request: measuredRequest,
          proxy,
          previewArea: { ...this.previewArea },
          device: {
            userAgent: navigator.userAgent,
            devicePixelRatio: window.devicePixelRatio,
            screenCssWidth: window.screen.width,
            screenCssHeight: window.screen.height,
          },
          onProgress: (progress) => {
            this.measurement = { phase: "running", progress };
          },
          currentDate: () => new Date(),
          startupTimes: () => ({
            pageStartedAtEpochMilliseconds: performance.timeOrigin,
            firstFrameDrawnAtEpochMilliseconds: this.firstFrameDrawnAtEpochMilliseconds,
            videosListedMilliseconds: this.startupMilestones.videosListed,
            videoOpenedMilliseconds: this.startupMilestones.videoOpened,
            firstFrameReceivedMilliseconds: this.startupMilestones.firstFrameReceived,
          }),
        },
        this.playerDependencies(),
      );
      const summaryLines = summaryLinesOf(report);
      const reportName = request.reportName ?? reportNameFor(new Date());
      const savedPath = await saveMeasurementReport(reportName, JSON.stringify(report), summaryLines.join("\n"));
      this.measurement = { phase: "done", report, summaryLines, savedPath };
      return savedPath;
    } catch (error) {
      const message = describeFailure(error);
      this.measurement = { phase: "failed", message };
      throw error;
    } finally {
      // What the app does: read proxies.
      await setProxiesEnabled(true).catch(() => undefined);
    }
  }

  /**
   * Follows the proxy of `name` until it is made (or will not be), keeping
   * `proxy` up to date while `name` is open; answers its last status.
   * `onMaking` hears how far making it has gone.
   */
  private async followProxy(name: string, onMaking?: (fraction: number) => void): Promise<ProxyStatus | null> {
    for (;;) {
      const status = await proxyStatus(name);
      if (this.video?.name === name) {
        this.proxy = status;
      }
      if (status?.state !== "making") {
        return status;
      }
      onMaking?.(status.fraction);
      await new Promise((resolve) => setTimeout(resolve, PROXY_POLL_MILLISECONDS));
    }
  }

  /** The size frames are asked at: the preview area in device pixels. */
  private frameSize() {
    return measuredSizes(this.previewArea).full;
  }

  private nextPaint(): Promise<number> {
    return new Promise((resolve) => requestAnimationFrame(resolve));
  }

  private playerDependencies(): PlayerDependencies {
    return {
      requestFrame: (timeTicks, size) => requestTimedPreviewFrame(this.frameTransport, timeTicks, size.width, size.height),
      drawFrame: (frame: TimedPreviewFrame) => this.drawFrame(frame),
      now: () => performance.now(),
      clockOriginEpochMilliseconds: performance.timeOrigin,
      nextPaint: () => this.nextPaint(),
    };
  }

  /** Draws `frame`; resolves when the GPU has drawn it (`NaN`: unknown). */
  private drawFrame(frame: TimedPreviewFrame): Promise<number> {
    this.renderer?.draw(frame.frame);
    this.hasFrame = true;
    const drawnByGpu = this.gpu.afterQueuedCommands();
    if (this.firstFrameDrawnAtEpochMilliseconds === null) {
      void drawnByGpu.then((drawnAt) => {
        if (this.firstFrameDrawnAtEpochMilliseconds === null && Number.isFinite(drawnAt)) {
          this.firstFrameDrawnAtEpochMilliseconds = performance.timeOrigin + drawnAt;
        }
      });
    }
    return drawnByGpu;
  }

  /**
   * Shows the frame at `ticks`. One request at a time: while one is on its
   * way, only the newest position is kept (a finger dragging the playhead asks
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
        const size = this.frameSize();
        try {
          const buffer = await requestTimedPreviewFrame(this.frameTransport, wanted, size.width, size.height);
          this.startupMilestones.firstFrameReceived ??= performance.now();
          if (this.isPlaying) {
            // Playback took over meanwhile: its frames win.
            continue;
          }
          void this.drawFrame(decodeTimedPreviewFrame(buffer));
          this.failure = null;
        } catch (error) {
          this.failure = describeFailure(error);
        }
      }
    } finally {
      this.isShowingFrame = false;
    }
  }
}

export const session = new TrialSession();

// The back end's commands (`src-tauri/src/commands.rs`), typed. Frames come back
// as raw bytes; everything else is JSON.

import { convertFileSrc, invoke } from "@tauri-apps/api/core";

import type { EditRequest } from "$desktop/api/types";
import type { FrameRate } from "$desktop/time/ticks";

/** A video of the trial folder. */
export interface TrialVideo {
  name: string;
  sizeInBytes: number;
}

/** The trial folder and its videos. */
export interface TrialFolderListing {
  folder: string;
  videos: TrialVideo[];
}

/** A video opened as a one-clip project. */
export interface OpenedVideo {
  name: string;
  widthInPixels: number;
  heightInPixels: number;
  frameRate: FrameRate;
  durationTicks: number;
  /** What makes the frames: "CPU", or "GPU: … (Vulkan)". */
  renderer: string;
  /** What decodes the video: "MediaCodec" on Android, "FFmpeg" on a computer. */
  mediaBackend: string;
}

/**
 * Where a video's proxy stands (`src-tauri/src/proxy_maker.rs`): the small,
 * all-keyframe copy the preview reads for quick jumps (decision 0046).
 */
export type ProxyStatus =
  | { state: "making"; fraction: number }
  | { state: "ready"; widthInPixels: number; heightInPixels: number }
  | { state: "notNeeded" }
  | { state: "failed"; message: string };

/** A failure, as the back end describes it. */
export interface CommandError {
  code: string;
  details: string;
}

export function isCommandError(error: unknown): error is CommandError {
  return typeof error === "object" && error !== null && "code" in error && "details" in error;
}

/** A sentence for any failure. */
export function describeFailure(error: unknown): string {
  if (isCommandError(error)) {
    return error.details;
  }
  return error instanceof Error ? error.message : String(error);
}

export function listTrialVideos(): Promise<TrialFolderListing> {
  return invoke("list_trial_videos");
}

export function openTrialVideo(name: string): Promise<OpenedVideo> {
  return invoke("open_trial_video", { name });
}

/** Where the proxy of the video `name` stands (`null`: never opened). */
export function proxyStatus(name: string): Promise<ProxyStatus | null> {
  return invoke("proxy_status", { name });
}

/**
 * How far the small copies of the open project's videos are
 * (`src-tauri/src/proxy_maker.rs`).
 */
export interface VideoPreparation {
  videoCount: number;
  preparedCount: number;
  /** How much of all of them is done, from 0 to 1. */
  fraction: number;
  /** Whether the preview is slower until then: not where the phone's GPU reads the videos. */
  isPreviewSlower: boolean;
}

export function videoPreparation(): Promise<VideoPreparation> {
  return invoke("video_preparation");
}

/** Turns the preview's use of proxies on or off; they are still made. */
export function setProxiesEnabled(enabled: boolean): Promise<void> {
  return invoke("set_proxies_enabled", { enabled });
}

/** The frame at `timeTicks` fitting `maxWidth × maxHeight`, as `timedPreviewFrame.ts` reads it. */
export function renderTimedPreviewFrame(timeTicks: number, maxWidth: number, maxHeight: number): Promise<ArrayBuffer> {
  return invoke("render_timed_preview_frame", { timeTicks, maxWidth, maxHeight });
}

/**
 * How frames travel from the back end: Tauri's `invoke`, or a plain `fetch`
 * from the app's own URI scheme (`src-tauri/src/frame_protocol.rs`).
 */
export type FrameTransport = "invoke" | "protocol";

/**
 * The transport frames take unless a measurement asks for the other one: on the
 * Android emulator the frame protocol carried a frame 4 to 10 ms faster than
 * `invoke` and played faster (docs/android.md, "Measurements").
 */
export const DEFAULT_FRAME_TRANSPORT: FrameTransport = "protocol";

/** The URI scheme the back end serves frames from. */
const FRAME_PROTOCOL_SCHEME = "kadr-frame";

/**
 * The same frame as {@link renderTimedPreviewFrame}, fetched from the frame
 * protocol; with a `trial`, as this edit would make it (nothing is changed). When
 * `isQuick`, a video not prepared yet may show a picture from up to a second before.
 */
export async function fetchTimedPreviewFrame(
  timeTicks: number,
  maxWidth: number,
  maxHeight: number,
  trial: EditRequest | null = null,
  isQuick = false,
): Promise<ArrayBuffer> {
  const query = new URLSearchParams({ time: String(timeTicks), width: String(maxWidth), height: String(maxHeight) });
  if (trial) {
    query.set("trial", hexadecimalOf(JSON.stringify(trial)));
  }
  if (isQuick) {
    query.set("quick", "1");
  }
  // Never from a cache: after an edit, the same time shows another picture.
  const response = await fetch(`${convertFileSrc("frame", FRAME_PROTOCOL_SCHEME)}?${query.toString()}`, {
    cache: "no-store",
  });
  if (!response.ok) {
    const failure: CommandError = { code: "previewFailed", details: await response.text() };
    throw failure;
  }
  return response.arrayBuffer();
}

/** `text`'s UTF-8 bytes as hexadecimal digits: nothing an address has to escape. */
export function hexadecimalOf(text: string): string {
  return Array.from(new TextEncoder().encode(text), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** The frame at `timeTicks` through `transport`. */
export function requestTimedPreviewFrame(
  transport: FrameTransport,
  timeTicks: number,
  maxWidth: number,
  maxHeight: number,
): Promise<ArrayBuffer> {
  return transport === "protocol"
    ? fetchTimedPreviewFrame(timeTicks, maxWidth, maxHeight)
    : renderTimedPreviewFrame(timeTicks, maxWidth, maxHeight);
}

/** The text of the measurement request a script left in the trial folder, once. */
export function takeMeasurementRequest(): Promise<string | null> {
  return invoke("take_measurement_request");
}

/** Saves a report as `measurements/<reportName>.json`; answers its path. */
export function saveMeasurementReport(reportName: string, report: string, summary: string): Promise<string> {
  return invoke("save_measurement_report", { reportName, report, summary });
}

/**
 * Logs that a measurement failed and, when its report's name is known, saves
 * why as `measurements/<reportName>.failed` (a waiting script reads it);
 * answers that file's path.
 */
export function saveMeasurementFailure(reportName: string | null, message: string): Promise<string | null> {
  return invoke("save_measurement_failure", { reportName, message });
}

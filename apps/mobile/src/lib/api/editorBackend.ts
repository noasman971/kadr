// The editor's commands (`src-tauri/src/editor_commands.rs`), typed. The
// project view, edit requests and export events are the desktop's
// (`$desktop/api/types`): both apps share the back end's editing layer
// (decision record 0047).

import { Channel, invoke } from "@tauri-apps/api/core";

import { decodeRgbaPicture, decodeSound } from "$desktop/api/binaryMessages";
import type { EditRequest, EditResponse, ExportEvent, ExportStarted, ProjectView } from "$desktop/api/types";

/** What the app is and where its folder is. */
export interface AppFacts {
  /** Whether the system's photo picker can be opened (Android only). */
  canPickVideos: boolean;
  /** Whether exports go to the gallery and can be shared (Android only). */
  canShare: boolean;
  /** Where the videos projects start from are: a video put there can start one. */
  mediaFolder: string;
}

/** An export moved into the phone's gallery (decision record 0049). */
export interface GalleryVideo {
  /** The gallery's address of the video, which sharing takes. */
  uri: string;
  /** The gallery's folder, as the phone's file apps show it (`Movies/Kadr`). */
  folder: string;
  /** The video's name there (the gallery adds a number when it is taken). */
  name: string;
}

/** A saved project, as the home screen lists it. */
export interface ProjectSummary {
  fileName: string;
  name: string;
  /** When it was last saved, in milliseconds since 1970 (0 when unknown). */
  savedAtMilliseconds: number;
}

/** A video of the app's media folder. */
export interface MediaVideo {
  fileName: string;
  sizeInBytes: number;
}

export function appFacts(): Promise<AppFacts> {
  return invoke("app_facts");
}

export function listProjects(): Promise<ProjectSummary[]> {
  return invoke("list_projects");
}

export function listMediaVideos(): Promise<MediaVideo[]> {
  return invoke("list_media_videos");
}

/** Opens the photo picker; answers the file name of the copy, `null` when cancelled. */
export function pickVideo(): Promise<string | null> {
  return invoke("pick_video");
}

/** Starts a project from the media folder's video and opens it. */
export function createProject(mediaFileName: string): Promise<ProjectView> {
  return invoke("create_project", { mediaFileName });
}

export function openProject(fileName: string): Promise<ProjectView> {
  return invoke("open_project", { fileName });
}

export function closeProject(): Promise<void> {
  return invoke("close_project");
}

export function applyEdit(request: EditRequest, openingIdentity: number | null): Promise<EditResponse> {
  return invoke("apply_edit", { request, openingIdentity });
}

export function undo(openingIdentity: number | null): Promise<ProjectView> {
  return invoke("undo", { openingIdentity });
}

export function redo(openingIdentity: number | null): Promise<ProjectView> {
  return invoke("redo", { openingIdentity });
}

/**
 * Moves the finished export `exportFileName` of the exports' folder into the
 * gallery; `null` when it stays in the app's folder (Android 9, the computer).
 */
export function publishExport(exportFileName: string): Promise<GalleryVideo | null> {
  return invoke("publish_export", { exportFileName });
}

/** Opens the share sheet on an export: the gallery's video, or else the exports' folder's file. */
export function shareExport(
  video: { galleryUri: string } | { exportFileName: string },
  chooserTitle: string,
): Promise<void> {
  return invoke("share_export", {
    galleryUri: "galleryUri" in video ? video.galleryUri : null,
    exportFileName: "exportFileName" in video ? video.exportFileName : null,
    chooserTitle,
  });
}

/** Exports the open project to an MP4 in the exports' folder; `onEvent` hears its progress and end. */
export function startExport(openingIdentity: number | null, onEvent: (event: ExportEvent) => void): Promise<ExportStarted> {
  const channel = new Channel<ExportEvent>();
  channel.onmessage = onEvent;
  return invoke("start_export", { openingIdentity, onEvent: channel });
}

export function cancelExport(): Promise<void> {
  return invoke("cancel_export");
}

/**
 * A thumbnail of the open project's media `mediaId`, `sourceTimeTicks` into
 * its file, at most `maxWidth × maxHeight`, as a picture ready to draw (the
 * touch timeline, decision record 0049). Refused once the project of
 * `openingIdentity` is no longer open.
 */
export async function getThumbnail(
  openingIdentity: number | null,
  mediaId: number,
  sourceTimeTicks: number,
  maxWidth: number,
  maxHeight: number,
): Promise<ImageBitmap> {
  const buffer = await invoke<ArrayBuffer>("get_thumbnail", {
    openingIdentity,
    mediaId,
    sourceTimeTicks: Math.max(0, Math.round(sourceTimeTicks)),
    maxWidth: Math.round(maxWidth),
    maxHeight: Math.round(maxHeight),
  });
  const picture = decodeRgbaPicture(buffer);
  return createImageBitmap(new ImageData(picture.pixels, picture.width, picture.height));
}

/**
 * `sampleCount` samples per channel of the open project's sound from
 * `firstSample` (at its sample rate): interleaved stereo, as the export mixes it.
 */
export async function getTimelineSound(firstSample: number, sampleCount: number): Promise<Float32Array> {
  const buffer = await invoke<ArrayBuffer>("get_timeline_sound", {
    firstSample: Math.max(0, Math.floor(firstSample)),
    sampleCount: Math.max(0, Math.floor(sampleCount)),
  });
  return decodeSound(buffer);
}

// The editor's commands (`src-tauri/src/editor_commands.rs`), typed. The
// project view, edit requests and export events are the desktop's
// (`$desktop/api/types`): both apps share the back end's editing layer
// (decision record 0047).

import { Channel, invoke } from "@tauri-apps/api/core";

import {
  decodeRgbaPicture,
  decodeRgbaPictures,
  decodeSound,
  decodeWaveform,
  type RgbaPicture,
  type Waveform,
} from "$desktop/api/binaryMessages";
import type {
  AddFoundSoundRequest,
  AddVideoSoundRequest,
  BlurShapeChoice,
  ClipOverlay,
  CopyChoices,
  CopyEstimate,
  EditRequest,
  EditResponse,
  ExportEvent,
  ExportFormats,
  ExportQuality,
  ExportSize,
  ExportStarted,
  ExportVideoCodec,
  FrameRateChoice,
  NormalizeLoudnessResponse,
  ProjectSoundCredits,
  ProjectView,
  SilencePlan,
  SilenceSearchSettings,
  SoundAdditionProgress,
  SoundSearchEvent,
  SoundSearchRequest,
  SoundWork,
  SourceRegion,
  SpeechModelsView,
  StabilizationEvent,
  TitleOverlay,
  TrackingEvent,
  TranscribedSubtitles,
  Transcript,
  TranscriptionProgress,
  TranscriptionSettings,
  VideoLinkView,
  VideoSoundProgress,
} from "$desktop/api/types";
import { LOOK_TILES, type ReadyLookId } from "$desktop/color/readyLooks";

/**
 * What an export writes: the video (MP4), its sound alone (MP3, decision
 * record 0126), an animated GIF or the picture at the playhead (PNG or JPEG,
 * decision record 0152).
 */
export type MobileExportFormat = "mp4" | "mp3" | "gif" | "png" | "jpeg";

/**
 * The export sheet's choices (`export_choices.rs`, decision record 0152): what
 * is left out stays the project's (its size and frame rate), the recommended
 * quality and H.264.
 */
export interface MobileExportChoices {
  size?: ExportSize;
  frameRate?: FrameRateChoice;
  videoCodec?: ExportVideoCodec;
  quality?: ExportQuality;
  /** The bit rate of the quality `custom`. */
  customMegabitsPerSecond?: number;
  /** Copy the parts of the videos that nothing changes (decision record 0160). */
  copiesUnchangedParts?: boolean;
  gifShorterSideInPixels?: number;
  gifFramesPerSecond?: number;
  gifRange?: { startTicks: number; endTicks: number };
  pictureTimeTicks?: number;
}

/** What the app is and where its folder is. */
export interface AppFacts {
  /** Whether the system's photo picker can be opened (Android only). */
  canPickVideos: boolean;
  /** Whether exports go to the gallery and can be shared (Android only). */
  canShare: boolean;
  /** Where the videos projects start from are: a video put there can start one. */
  mediaFolder: string;
}

/** An export moved into the phone's gallery (decision record 0049): a video, or a sound. */
export interface GalleryVideo {
  /** The gallery's address of the video, which sharing takes. */
  uri: string;
  /** The gallery's folder, as the phone's file apps show it (`Movies/Kadr`, `Music/Kadr` for a sound). */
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

/** How the last export stands (`src-tauri/src/export_follow.rs`). */
export interface ExportStanding {
  format: MobileExportFormat;
  filePath: string;
  /** The last thing it said; `null` before its first progress. */
  lastEvent: ExportEvent | null;
}

/** What an earlier page of the same run was doing (`src-tauri/src/page_commands.rs`). */
export interface PageStart {
  /** The project it was editing, still open in the back end. */
  view: ProjectView | null;
  /** Its export, under way or ended without a page to say so. */
  export: ExportStanding | null;
  /** Whether files were being chosen or copied: they were added nowhere. */
  isPickLost: boolean;
}

/**
 * Takes up what an earlier page was doing, since Android can make the page
 * again, or end the app, at any moment; `onExportEvent` hears the rest of its
 * export.
 */
export function startPage(onExportEvent: (event: ExportEvent) => void): Promise<PageStart> {
  const channel = new Channel<ExportEvent>();
  channel.onmessage = onExportEvent;
  return invoke("start_page", { onExportEvent: channel });
}

/** Says that the end of the last export was shown: a page that starts will not show it again. */
export function forgetExport(): Promise<void> {
  return invoke("forget_export");
}

/** Moves into the gallery the exports the app was closed too soon to move; answers how many. */
export function publishWaitingExports(): Promise<number> {
  return invoke("publish_waiting_exports");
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

/** How far the copies of the chosen files are: 0 copied when the picker has just closed. */
export interface PickProgress {
  copied: number;
  total: number;
}

/** The copies of the chosen files in the media folder, in the order chosen; none when cancelled. */
export interface PickedFiles {
  names: string[];
  /** How many of the chosen files could not be copied. */
  failedCount: number;
  /** How many of these found no space left on the phone. */
  noSpaceCount: number;
}

/**
 * Opens the photo picker, where several videos and photos can be chosen
 * (decision record 0146), and copies them into the media folder.
 */
export function pickSeveral(onProgress: (progress: PickProgress) => void): Promise<PickedFiles> {
  const channel = new Channel<PickProgress>();
  channel.onmessage = onProgress;
  return invoke("pick_several", { onProgress: channel });
}

/**
 * Stops the copies of the files chosen, which the user no longer waits for;
 * the pick under way fails with a `superseded` error.
 */
export function stopCopies(): Promise<void> {
  return invoke("stop_copies");
}

/** What the picker offers: a video, a video or a photo, a sound, or an `.srt` file (decision record 0143). */
export type PickedKind = "video" | "visual" | "sound" | "subtitles";

/** Where a file added to the project goes (`kadr_app_backend::editing::MediaPlacement`). */
export type MediaPlacement =
  | { kind: "atEndOfFirstTrack" }
  | { kind: "at"; trackId: number | null; startTicks: number }
  | { kind: "insertedBefore"; clipId: number | null }
  | { kind: "overlay"; startTicks: number };

/** Opens the picker for `kind` and copies the chosen file into the media folder; its name, `null` when cancelled. */
export function pickMedia(kind: PickedKind): Promise<string | null> {
  return invoke("pick_media", { kind });
}

/** What adding files answers: the edit's answer, and the files that could not be read. */
export interface MediaAdded extends EditResponse {
  leftOut: string[];
}

/**
 * Adds the media folder's files to the open project, one after the other from
 * `placement` on: one undo step (decision records 0141 and 0146).
 */
export function addMediaFiles(
  fileNames: string[],
  placement: MediaPlacement,
  openingIdentity: number | null,
): Promise<MediaAdded> {
  return invoke("add_media_files", { fileNames, placement, openingIdentity });
}

/** What starting a project answers: its view, and the files that could not be read. */
export interface ProjectStarted {
  view: ProjectView;
  leftOut: string[];
}

/** Starts a project from the media folder's videos and photos, one after the other, and opens it. */
export function createProject(mediaFileNames: string[]): Promise<ProjectStarted> {
  return invoke("create_project", { mediaFileNames });
}

export function openProject(fileName: string): Promise<ProjectView> {
  return invoke("open_project", { fileName });
}

export function closeProject(): Promise<void> {
  return invoke("close_project");
}

/** Renames a project that is not open (decision record 0144); answers its new file name. */
export function renameProject(fileName: string, newName: string): Promise<string> {
  return invoke("rename_project", { fileName, newName });
}

/** Deletes a project that is not open, for good; the media it uses stay. */
export function deleteProject(fileName: string): Promise<void> {
  return invoke("delete_project", { fileName });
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

/**
 * Exports the open project to the exports' folder: its video as an MP4, its
 * sound alone as an MP3, a GIF or a picture, with the sheet's `choices`;
 * `onEvent` hears its progress and end. Settings the phone cannot write (an
 * HEVC without an encoder, a GIF too long) are refused at once.
 */
export function startExport(
  openingIdentity: number | null,
  format: MobileExportFormat,
  choices: MobileExportChoices,
  onEvent: (event: ExportEvent) => void,
): Promise<ExportStarted> {
  const channel = new Channel<ExportEvent>();
  channel.onmessage = onEvent;
  return invoke("start_export", { openingIdentity, format, choices, onEvent: channel });
}

/** What the phone can export: H.264, HEVC (when it has an encoder), the sound formats. */
export function getExportFormats(): Promise<ExportFormats> {
  return invoke("get_export_formats");
}

/** What an export with `choices` would copy without encoding it again, or why nothing. */
export function getCopyEstimate(openingIdentity: number | null, choices: CopyChoices): Promise<CopyEstimate> {
  return invoke("get_copy_estimate", { openingIdentity, choices });
}

/** The speech models, their sizes, which ones are on the phone, and the one offered first. */
export function listSpeechModels(): Promise<SpeechModelsView> {
  return invoke("list_speech_models");
}

/**
 * Transcribes the project as it is now (downloading the model first only if
 * `settings` allow it); changes nothing. A newer transcription,
 * `stopTranscription`, or the project closed or replaced ends this one with a
 * `superseded` error. Only in the project of `openingIdentity`.
 */
export function transcribeSpeech(
  settings: TranscriptionSettings,
  openingIdentity: number | null,
  onProgress: (progress: TranscriptionProgress) => void,
): Promise<Transcript> {
  const channel = new Channel<TranscriptionProgress>();
  channel.onmessage = onProgress;
  return invoke("transcribe_speech", { settings, openingIdentity, onProgress: channel });
}

export function stopTranscription(): Promise<void> {
  return invoke("stop_transcription");
}

/** Adds a transcription's cues on a new subtitle track (one undo step). */
export function addTranscribedSubtitles(subtitles: TranscribedSubtitles): Promise<EditResponse> {
  return invoke("add_transcribed_subtitles", { subtitles });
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

/** The waveform of media `mediaId`'s sound, in the project of `openingIdentity` only; made once, then kept. */
export async function getWaveform(openingIdentity: number | null, mediaId: number): Promise<Waveform> {
  return decodeWaveform(await invoke<ArrayBuffer>("get_waveform", { openingIdentity, mediaId }));
}

/**
 * The picture the home screen shows for the project `fileName`, the start of
 * its first clip, at most `maxSide` pixels on its longer side.
 */
export async function getProjectCover(fileName: string, maxSide: number): Promise<ImageBitmap> {
  const buffer = await invoke<ArrayBuffer>("get_project_cover", { fileName, maxWidth: maxSide, maxHeight: maxSide });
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

/**
 * Where clip `clipId`'s picture is on the canvas at `timeTicks`, and its
 * blurs' boxes then (`blur_commands.rs`); `null` when it shows no picture then.
 */
export function getClipOverlay(clipId: number, timeTicks: number): Promise<ClipOverlay | null> {
  return invoke("get_clip_overlay", { clipId, timeTicks: Math.max(0, Math.round(timeTicks)) });
}

/**
 * Follows `region` (source pixels) through clip `clipId` from the frame at
 * `timeTicks`, for a new blur of `shape`, or to correct blur `effectId`;
 * `onEvent` hears the progress, then the result. Only in the project of
 * `openingIdentity` (`projectChanged` otherwise).
 */
export function startRegionTracking(
  clipId: number,
  timeTicks: number,
  region: SourceRegion,
  shape: BlurShapeChoice,
  effectId: number | null,
  openingIdentity: number | null,
  onEvent: (event: TrackingEvent) => void,
): Promise<{ clipId: number }> {
  const channel = new Channel<TrackingEvent>();
  channel.onmessage = onEvent;
  return invoke("start_region_tracking", {
    clipId,
    timeTicks: Math.max(0, Math.round(timeTicks)),
    region,
    shape,
    effectId,
    openingIdentity,
    onEvent: channel,
  });
}

/** Stops the running analysis; nothing is added. */
export function cancelRegionTracking(): Promise<void> {
  return invoke("cancel_region_tracking");
}

/**
 * Measures how loud clips `clipIds` sound, then sets their volumes so each
 * sounds as loud as `targetLufs` (one undo step, `loudness_commands.rs`).
 * `onProgress` receives the fraction measured. Refused (`loudnessClipChanged`)
 * when a measured clip changed meanwhile; a newer measure or
 * `stopLoudnessMeasure` ends it with a `superseded` error.
 */
export function normalizeClipLoudness(
  clipIds: number[],
  targetLufs: number,
  openingIdentity: number | null,
  onProgress: (fraction: number) => void,
): Promise<NormalizeLoudnessResponse> {
  const channel = new Channel<number>();
  channel.onmessage = onProgress;
  return invoke("normalize_clip_loudness", { clipIds, targetLufs, openingIdentity, onProgress: channel });
}

/** Stops the running loudness measure; no volume changes. */
export function stopLoudnessMeasure(): Promise<void> {
  return invoke("stop_loudness_measure");
}

/**
 * Finds what removing clip `clipId`'s silences would cut, in the project of
 * `openingIdentity` as it is now (`sound_tool_commands.rs`); changes nothing.
 * A newer search or `stopSilenceSearch` ends it with a `superseded` error.
 */
export function findClipSilences(
  clipId: number,
  settings: SilenceSearchSettings,
  openingIdentity: number | null,
  onProgress: (fraction: number) => void,
): Promise<SilencePlan> {
  const channel = new Channel<number>();
  channel.onmessage = onProgress;
  return invoke("find_clip_silences", { clipId, settings, openingIdentity, onProgress: channel });
}

/** Stops the running silence search. */
export function stopSilenceSearch(): Promise<void> {
  return invoke("stop_silence_search");
}

/**
 * Finds clip `clipId`'s beats and keeps them on it as markers, one undo step,
 * in the project of `openingIdentity` only. A newer detection or
 * `stopBeatDetection` ends it with a `superseded` error.
 */
export function detectClipBeats(
  clipId: number,
  openingIdentity: number | null,
  onProgress: (fraction: number) => void,
): Promise<ProjectView> {
  const channel = new Channel<number>();
  channel.onmessage = onProgress;
  return invoke("detect_clip_beats", { clipId, openingIdentity, onProgress: channel });
}

/** Stops the running beat detection; nothing changes. */
export function stopBeatDetection(): Promise<void> {
  return invoke("stop_beat_detection");
}

/**
 * Adds the cues of the media folder's `.srt` file `fileName` (copied there by
 * `pickMedia("subtitles")`) on a new subtitle track, one undo step, then
 * deletes the copy (`subtitle_file_commands.rs`).
 */
export function importSubtitleFile(fileName: string, openingIdentity: number | null): Promise<EditResponse> {
  return invoke("import_subtitle_file", { fileName, openingIdentity });
}

/**
 * Where title `clipId`'s picture is on the canvas at `timeTicks`
 * (`title_commands.rs`); `null` when it does not show then.
 */
export function getTitleOverlay(clipId: number, timeTicks: number): Promise<TitleOverlay | null> {
  return invoke("get_title_overlay", { clipId, timeTicks: Math.max(0, Math.round(timeTicks)) });
}

/**
 * Measures the camera's motion through clip `clipId` in the background (phase
 * 9n): when it ends, the clip is steadied (or its stabilisation analysed
 * again) as one undo step; `onEvent` hears the progress and the end. Only in
 * the project of `openingIdentity`.
 */
export function startClipStabilization(
  clipId: number,
  openingIdentity: number | null,
  onEvent: (event: StabilizationEvent) => void,
): Promise<void> {
  const channel = new Channel<StabilizationEvent>();
  channel.onmessage = onEvent;
  return invoke("start_clip_stabilization", { clipId, openingIdentity, onEvent: channel });
}

/** Stops the running stabilisation, if any; nothing is added. */
export function cancelClipStabilization(): Promise<void> {
  return invoke("cancel_clip_stabilization");
}

/**
 * Opens the system's file picker and copies the chosen `.cube` file into the
 * app's `Looks` folder: its name there, for `chooseClipLutFile`, or `null` when
 * the picker was closed. Changes no project.
 */
export function pickLookFile(): Promise<string | null> {
  return invoke("pick_look_file");
}

/** Clip `clipId`'s own frame at `timeTicks`, plain and with each of Kadr's looks, in the order of `LOOK_TILES`. */
export async function getLookTiles(clipId: number, timeTicks: number, openingIdentity: number | null): Promise<RgbaPicture[]> {
  return decodeRgbaPictures(
    await invoke<ArrayBuffer>("get_look_tiles", { clipId, timeTicks, openingIdentity }),
    LOOK_TILES.length,
  );
}

/** Gives clip `clipId` one of Kadr's own looks, as one undo step. */
export function chooseReadyLook(clipId: number, lookId: ReadyLookId, openingIdentity: number | null): Promise<EditResponse> {
  return invoke("choose_ready_look", { clipId, lookId, openingIdentity });
}

/** Gives clip `clipId` the colour look of the file `fileName` of the app's `Looks` folder. */
export function chooseClipLutFile(
  clipId: number,
  fileName: string,
  openingIdentity: number | null,
): Promise<EditResponse> {
  return invoke("choose_clip_lut_file", { clipId, fileName, openingIdentity });
}

/**
 * Makes clip `clipId` show another video, as one undo step: `mediaFileName`
 * of the media folder, or (`null`) one chosen with the photo picker; `null`
 * when the picker was closed.
 */
export function replaceClipVideo(
  clipId: number,
  mediaFileName: string | null,
  openingIdentity: number | null,
): Promise<EditResponse | null> {
  return invoke("replace_clip_video", { clipId, mediaFileName, openingIdentity });
}

/** The colour of clip `clipId`'s own picture around a point of its source, `#RRGGBB`. */
export function pickClipColor(clipId: number, timeTicks: number, sourceX: number, sourceY: number): Promise<string> {
  return invoke("pick_clip_color", { clipId, timeTicks: Math.max(0, Math.round(timeTicks)), sourceX, sourceY });
}

/**
 * Looks for music or sound effects on the internet (decision record 0156).
 * Rows come through `onEvent` as the sites answer; a newer search, or
 * `stopSoundWork`, ends this one. Resolves once nothing more can come.
 */
export function searchSounds(
  request: SoundSearchRequest,
  onEvent: (event: SoundSearchEvent) => void,
): Promise<void> {
  const channel = new Channel<SoundSearchEvent>();
  channel.onmessage = onEvent;
  return invoke("search_sounds", { request, onEvent: channel });
}

/**
 * The MP3 bytes to listen to a sound: the start of a piece of music, or a
 * whole effect. A newer listening ends this one with a `superseded` error.
 */
export function listenToSound(soundId: string): Promise<ArrayBuffer> {
  return invoke("listen_to_sound", { soundId });
}

/**
 * Fetches a sound into the app's media folder, then puts it on the timeline
 * (one undo step). A download that stopped (`soundDownloadStopped`) goes on
 * from there when asked again.
 */
export function addFoundSound(
  request: AddFoundSoundRequest,
  onProgress: (progress: SoundAdditionProgress) => void,
): Promise<EditResponse> {
  const channel = new Channel<SoundAdditionProgress>();
  channel.onmessage = onProgress;
  return invoke("add_found_sound", { request, onProgress: channel });
}

/** What the link in `text` leads to; `null` when it is not a YouTube video's. Asks nothing on the internet. */
export function readVideoLink(text: string): Promise<VideoLinkView | null> {
  return invoke("read_video_link", { text });
}

/**
 * Fetches the sound of a YouTube video, turns it into an MP3 file of the app's
 * media folder, then puts it on the timeline (one undo step; decision record 0162).
 */
export function addVideoSound(
  request: AddVideoSoundRequest,
  onProgress: (progress: VideoSoundProgress) => void,
): Promise<EditResponse> {
  const channel = new Channel<VideoSoundProgress>();
  channel.onmessage = onProgress;
  return invoke("add_video_sound", { request, onProgress: channel });
}

/** Stops a search, a listening, a sound being added, or all of them. */
export function stopSoundWork(work: SoundWork): Promise<void> {
  return invoke("stop_sound_work", { work });
}

/** The credits owed for the sounds the project of `openingIdentity` plays. */
export function projectSoundCredits(openingIdentity: number): Promise<ProjectSoundCredits> {
  return invoke("project_sound_credits", { openingIdentity });
}

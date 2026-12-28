// Typed calls to the Rust back end (`src-tauri/src/commands/`). Every function
// here is a thin wrapper around one Tauri command; failures throw a
// `CommandError` (see `types.ts`).

import { Channel, invoke } from "@tauri-apps/api/core";

import {
  decodeRgbaPicture,
  decodeRgbaPictures,
  decodeSound,
  decodeWaveform,
  decodeYuvFrame,
  type RgbaPicture,
  type Waveform,
  type YuvFrame,
} from "./binaryMessages";
import { LOOK_TILES, type ReadyLookId } from "../color/readyLooks";
import type {
  AddFoundSoundRequest,
  AddVideoSoundRequest,
  BlurShapeChoice,
  ClaudeSetupView,
  ClipOverlay,
  CopyChoices,
  CopyEstimate,
  EditRequest,
  EditResponse,
  ExportEvent,
  ExportFormats,
  ExportSettings,
  ExportStarted,
  FontFacesView,
  ImportResponse,
  LoudnessReport,
  NormalizeLoudnessResponse,
  PreviewFrameKind,
  ProjectFormatChoice,
  ProjectSoundCredits,
  ProjectView,
  ProxyCacheCleared,
  ProxyOverview,
  RecentProject,
  SavedTitleStyleResponse,
  SaveOutcome,
  SilencePlan,
  SilenceSearchSettings,
  SoundAdditionProgress,
  SoundSearchEvent,
  SoundSearchRequest,
  SoundWork,
  SpeechModelsView,
  SourceRegion,
  StabilizationEvent,
  TextLibraryView,
  TextTileRequest,
  TitleOverlay,
  TitleStylesView,
  TrackingEvent,
  TranscribedSubtitles,
  Transcript,
  TranscriptionProgress,
  TranscriptionSettings,
  VideoLinkView,
  VideoSoundProgress,
} from "./types";

export const backend = {
  listRecentProjects: () => invoke<RecentProject[]>("list_recent_projects"),
  forgetRecentProject: (filePath: string) => invoke<void>("forget_recent", { filePath }),
  createProject: (name: string, format: ProjectFormatChoice) =>
    invoke<ProjectView>("create_project", { name, format }),
  openProject: (filePath: string) => invoke<ProjectView>("open_project", { filePath }),
  getProjectView: () => invoke<ProjectView | null>("get_project_view"),
  /** Refused (`projectFileNotSaved`) when the last changes cannot be saved, unless `leavesUnsaved`. */
  closeProject: (leavesUnsaved: boolean) => invoke<void>("close_project", { leavesUnsaved }),
  renameProject: (newName: string) => invoke<ProjectView>("rename_project", { newName }),
  saveProjectAs: (filePath: string) => invoke<ProjectView>("save_project_as", { filePath }),
  saveProject: () => invoke<ProjectView>("save_project"),
  /**
   * Waits until the changes made so far are saved, and answers how it ended: an
   * edit is answered before its file is written (decision record 0076).
   */
  waitUntilSaved: () => invoke<SaveOutcome | null>("wait_until_saved"),
  /**
   * Waits until the project is on the disk, trying a failed save once more.
   * Throws `projectFileNotSaved` when it cannot be.
   */
  finishSaving: () => invoke<void>("finish_saving"),
  /** Closes the window as its close button does; with `leavesUnsaved`, whatever could not be saved. */
  closeWindow: (leavesUnsaved: boolean) => invoke<void>("close_window", { leavesUnsaved }),

  /**
   * Changes the project of `openingIdentity` (the view's, when the gesture was
   * made): a project opened since (by Claude) refuses them with `projectChanged`.
   */
  applyEdit: (request: EditRequest, openingIdentity: number | null) =>
    invoke<EditResponse>("apply_edit", { request, openingIdentity }),
  /** With `revision`, undoes only the step on top at that revision (`undoStepNotLast` otherwise). */
  undo: (openingIdentity: number | null, revision: number | null = null) =>
    invoke<ProjectView>("undo", { openingIdentity, revision }),
  redo: (openingIdentity: number | null) => invoke<ProjectView>("redo", { openingIdentity }),
  importMedia: (filePaths: string[]) => invoke<ImportResponse>("import_media", { filePaths }),
  /**
   * Reads a `.cube` file, then gives the clip its look (one undo step), in the
   * project of `openingIdentity` only (see `applyEdit`).
   */
  chooseClipLutFile: (clipId: number, filePath: string, openingIdentity: number | null) =>
    invoke<EditResponse>("choose_clip_lut_file", { clipId, filePath, openingIdentity }),
  /** Gives the clip one of Kadr's own looks (one undo step), in the project of `openingIdentity` only. */
  chooseReadyLook: (clipId: number, lookId: ReadyLookId, openingIdentity: number | null) =>
    invoke<EditResponse>("choose_ready_look", { clipId, lookId, openingIdentity }),
  /** The clip's own frame at `timeTicks`, in the order of `LOOK_TILES`. */
  getLookTiles: async (clipId: number, timeTicks: number, openingIdentity: number | null) =>
    decodeRgbaPictures(
      await invoke<ArrayBuffer>("get_look_tiles", { clipId, timeTicks, openingIdentity }),
      LOOK_TILES.length,
    ),
  /** Reads an `.srt` file, then adds its cues on a new subtitle track (one undo step). */
  importSubtitleFile: (filePath: string) => invoke<EditResponse>("import_subtitle_file", { filePath }),
  /** Writes a subtitle track's cues to an `.srt` file; answers how many. */
  exportSubtitleFile: (trackId: number, filePath: string) =>
    invoke<number>("export_subtitle_file", { trackId, filePath }),
  /** The named title styles: Kadr's, then those the user saved. */
  listTitleStyles: () => invoke<TitleStylesView>("list_title_styles"),
  /** Gives a title a named style's look (one undo step), in the project of `openingIdentity` only. */
  applyTitleStyle: (clipId: number, name: string, openingIdentity: number | null) =>
    invoke<EditResponse>("apply_title_style", { clipId, name, openingIdentity }),
  /** Saves a title's look (as the project has it) under `name`, replacing the saved style of that name. */
  saveTitleStyle: (clipId: number, name: string, openingIdentity: number | null) =>
    invoke<SavedTitleStyleResponse>("save_title_style", { clipId, name, openingIdentity }),
  /** Deletes a saved title style. */
  deleteTitleStyle: (name: string) => invoke<TitleStylesView>("delete_title_style", { name }),
  /** Everything the title tools offer: templates, looks, animations, fonts. */
  textLibrary: () => invoke<TextLibraryView>("get_text_library"),
  /** The moving tiles of the title tools' lists, in the order asked. */
  textTiles: async (requests: TextTileRequest[]) =>
    decodeRgbaPictures(await invoke<ArrayBuffer>("get_text_tiles", { requests }), requests.length),
  /** The computer's own font families, sorted by name (slow the first time). */
  installedFonts: () => invoke<string[]>("list_installed_fonts"),
  /** Whether a font is installed, and whether its bold and italic are its own. */
  fontFaces: (family: string) => invoke<FontFacesView>("font_faces", { family }),

  /**
   * The preview frame at `timeTicks`. A playback frame waits behind the frames
   * asked before it; any other replaces every frame still waiting, which is
   * answered "superseded" (decision record 0131). A quick still frame may show a
   * video without a proxy a little earlier than `timeTicks`, much sooner (decision
   * record 0077). With `trial`, it shows what that edit would make of the project
   * (decision record 0159).
   */
  async renderPreviewFrame(
    timeTicks: number,
    maxWidth: number,
    maxHeight: number,
    kind: PreviewFrameKind,
    trial: EditRequest | null = null,
  ): Promise<YuvFrame> {
    const buffer = await invoke<ArrayBuffer>("render_preview_frame", {
      timeTicks: Math.max(0, Math.round(timeTicks)),
      maxWidth: Math.round(maxWidth),
      maxHeight: Math.round(maxHeight),
      kind,
      trial,
    });
    return decodeYuvFrame(buffer);
  },

  async getThumbnail(
    mediaId: number,
    sourceTimeTicks: number,
    maxWidth: number,
    maxHeight: number,
  ): Promise<RgbaPicture> {
    const buffer = await invoke<ArrayBuffer>("get_thumbnail", {
      mediaId,
      sourceTimeTicks: Math.max(0, Math.round(sourceTimeTicks)),
      maxWidth: Math.round(maxWidth),
      maxHeight: Math.round(maxHeight),
    });
    return decodeRgbaPicture(buffer);
  },

  /** The proxies' setting, the cache's size and every video's proxy (decision record 0055). */
  getProxyOverview: () => invoke<ProxyOverview>("get_proxy_overview"),
  /** Stops making the proxy of a video of the open project. */
  stopProxy: (mediaId: number) => invoke<void>("stop_proxy", { mediaId }),
  /** Makes the proxy of a video again, after it was stopped or failed. */
  makeProxyAgain: (mediaId: number) => invoke<void>("make_proxy_again", { mediaId }),
  setAutomaticProxies: (isAutomatic: boolean) => invoke<ProxyOverview>("set_automatic_proxies", { isAutomatic }),
  /** Deletes every proxy; the preview reads the originals until they are made again. */
  clearProxyCache: () => invoke<ProxyCacheCleared>("clear_proxy_cache"),

  /** What an export with `choices` would copy without encoding it again, or why nothing. */
  getCopyEstimate: (choices: CopyChoices) => invoke<CopyEstimate>("get_copy_estimate", { choices }),
  /** The video codecs and sound formats this computer can export, and why not the others. */
  getExportFormats: () => invoke<ExportFormats>("get_export_formats"),
  /** Starts an export; `onEvent` receives its progress, then how it ended. */
  startExport(settings: ExportSettings, onEvent: (event: ExportEvent) => void): Promise<ExportStarted> {
    const channel = new Channel<ExportEvent>();
    channel.onmessage = onEvent;
    return invoke<ExportStarted>("start_export", { settings, onEvent: channel });
  },
  cancelExport: () => invoke<void>("cancel_export"),

  /**
   * What removing a clip's silences would cut; changes nothing. `onProgress`
   * receives the fraction analysed (0 to 1). A newer search, or
   * `stopSilenceSearch`, ends this one with a `superseded` error.
   */
  findClipSilences(
    clipId: number,
    settings: SilenceSearchSettings,
    onProgress: (fraction: number) => void,
  ): Promise<SilencePlan> {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return invoke<SilencePlan>("find_clip_silences", { clipId, settings, onProgress: channel });
  },
  stopSilenceSearch: () => invoke<void>("stop_silence_search"),

  /**
   * Measures how loud clips sound (every clip with sound when `clipIds` is
   * empty), in the project of `openingIdentity` as it is now; changes nothing.
   * A newer measure, `stopLoudnessMeasure` or the project closing ends this
   * one with a `superseded` error.
   */
  measureClipLoudness(
    clipIds: number[],
    openingIdentity: number | null,
    onProgress: (fraction: number) => void,
  ): Promise<LoudnessReport> {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return invoke<LoudnessReport>("measure_clip_loudness", { clipIds, openingIdentity, onProgress: channel });
  },
  /**
   * Measures like `measureClipLoudness`, then sets the volumes so that each
   * clip sounds as loud as `targetLufs` (one undo step). Refused
   * (`loudnessClipChanged`) when a measured clip changed meanwhile.
   */
  normalizeClipLoudness(
    clipIds: number[],
    targetLufs: number,
    openingIdentity: number | null,
    onProgress: (fraction: number) => void,
  ): Promise<NormalizeLoudnessResponse> {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return invoke<NormalizeLoudnessResponse>("normalize_clip_loudness", {
      clipIds,
      targetLufs,
      openingIdentity,
      onProgress: channel,
    });
  },
  stopLoudnessMeasure: () => invoke<void>("stop_loudness_measure"),

  /**
   * Finds a clip's beats in the project of `openingIdentity` as it is now and
   * keeps them on the clip (one undo step); answers the project after. Refused
   * (`beatClipChanged`) when the clip was removed or plays another file
   * meanwhile. A newer detection, `stopBeatDetection` or the project closing
   * ends this one with a `superseded` error.
   */
  detectClipBeats(
    clipId: number,
    openingIdentity: number | null,
    onProgress: (fraction: number) => void,
  ): Promise<ProjectView> {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return invoke<ProjectView>("detect_clip_beats", { clipId, openingIdentity, onProgress: channel });
  },
  stopBeatDetection: () => invoke<void>("stop_beat_detection"),

  /**
   * Looks for music or sound effects on the internet (decision record 0156).
   * Rows come through `onEvent` as the sites answer; a newer search, or
   * `stopSoundWork`, ends this one. Resolves once nothing more can come.
   */
  searchSounds(request: SoundSearchRequest, onEvent: (event: SoundSearchEvent) => void): Promise<void> {
    const channel = new Channel<SoundSearchEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("search_sounds", { request, onEvent: channel });
  },
  /**
   * The MP3 bytes to listen to a sound: the start of a piece of music, or a
   * whole effect. A newer listening ends this one with a `superseded` error.
   */
  listenToSound: (soundId: string) => invoke<ArrayBuffer>("listen_to_sound", { soundId }),
  /**
   * Fetches a sound into the folder beside the project's file, then puts it on
   * the timeline (one undo step). A download that stopped
   * (`soundDownloadStopped`) goes on from there when asked again.
   */
  addFoundSound(
    request: AddFoundSoundRequest,
    onProgress: (progress: SoundAdditionProgress) => void,
  ): Promise<EditResponse> {
    const channel = new Channel<SoundAdditionProgress>();
    channel.onmessage = onProgress;
    return invoke<EditResponse>("add_found_sound", { request, onProgress: channel });
  },
  stopSoundWork: (work: SoundWork) => invoke<void>("stop_sound_work", { work }),
  /** What the link in `text` leads to; `null` when it is not a YouTube video's. Asks nothing on the internet. */
  readVideoLink: (text: string) => invoke<VideoLinkView | null>("read_video_link", { text }),
  /**
   * Turns a YouTube video's sound into an MP3 file beside the project's, then puts
   * it on the timeline (one undo step). `stopSoundWork` stops it, by its sound id.
   */
  addVideoSound(
    request: AddVideoSoundRequest,
    onProgress: (progress: VideoSoundProgress) => void,
  ): Promise<EditResponse> {
    const channel = new Channel<VideoSoundProgress>();
    channel.onmessage = onProgress;
    return invoke<EditResponse>("add_video_sound", { request, onProgress: channel });
  },
  /** The credits owed for the sounds the project of `openingIdentity` plays. */
  projectSoundCredits: (openingIdentity: number) =>
    invoke<ProjectSoundCredits>("project_sound_credits", { openingIdentity }),

  /** The speech models, their sizes and which ones are on this computer. */
  listSpeechModels: () => invoke<SpeechModelsView>("list_speech_models"),
  /**
   * Transcribes the project as it is now (downloading the model first if
   * allowed); changes nothing. A newer transcription, `stopTranscription`, or
   * the project closed or replaced, ends this one with a `superseded` error.
   * Like `applyEdit`, only in the project of `openingIdentity`
   * (`projectChanged` otherwise); the transcript names it.
   */
  transcribeSpeech(
    settings: TranscriptionSettings,
    openingIdentity: number | null,
    onProgress: (progress: TranscriptionProgress) => void,
  ): Promise<Transcript> {
    const channel = new Channel<TranscriptionProgress>();
    channel.onmessage = onProgress;
    return invoke<Transcript>("transcribe_speech", { settings, openingIdentity, onProgress: channel });
  },
  stopTranscription: () => invoke<void>("stop_transcription"),
  /**
   * Adds the cues a transcription found (one undo step), to the opening it
   * transcribed only (`projectChanged` otherwise); refused with
   * `timelineChangedWhileTranscribing` if the sound heard moved meanwhile.
   */
  addTranscribedSubtitles: (subtitles: TranscribedSubtitles) =>
    invoke<EditResponse>("add_transcribed_subtitles", { subtitles }),
  revealExportedFile: (filePath: string) => invoke<void>("reveal_exported_file", { filePath }),
  openExportedFile: (filePath: string) => invoke<void>("open_exported_file", { filePath }),

  /**
   * The colour clip `clipId` shows at `timeTicks` around source point
   * (`sourceX`, `sourceY`), as `#RRGGBB`: the chroma key's eyedropper.
   */
  pickClipColor: (clipId: number, timeTicks: number, sourceX: number, sourceY: number) =>
    invoke<string>("pick_clip_color", {
      clipId,
      timeTicks: Math.max(0, Math.round(timeTicks)),
      sourceX,
      sourceY,
    }),

  /** Where a clip's picture is on the canvas at `timeTicks`, and its blurs' boxes; `null` without a picture then. */
  getClipOverlay: (clipId: number, timeTicks: number) =>
    invoke<ClipOverlay | null>("get_clip_overlay", { clipId, timeTicks: Math.max(0, Math.round(timeTicks)) }),

  /** Where a title's box is on the canvas at `timeTicks`; `null` when it does not show then. */
  getTitleOverlay: (clipId: number, timeTicks: number) =>
    invoke<TitleOverlay | null>("get_title_overlay", { clipId, timeTicks: Math.max(0, Math.round(timeTicks)) }),

  /**
   * Follows `region` (source pixels) through the clip, for a new blur, or to correct
   * blur `effectId`; `onEvent` receives the progress, then the result. Like
   * `applyEdit`, only in the project of `openingIdentity` (`projectChanged` otherwise).
   */
  startRegionTracking(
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
    return invoke<{ clipId: number }>("start_region_tracking", {
      clipId,
      timeTicks: Math.max(0, Math.round(timeTicks)),
      region,
      shape,
      effectId,
      openingIdentity,
      onEvent: channel,
    });
  },
  cancelRegionTracking: () => invoke<void>("cancel_region_tracking"),

  /**
   * Measures the camera's motion through clip `clipId` to steady it; `onEvent`
   * receives the progress, then the result (the stabilisation is then in the project).
   * Like `applyEdit`, only in the project of `openingIdentity` (`projectChanged` otherwise).
   */
  startClipStabilization(
    clipId: number,
    openingIdentity: number | null,
    onEvent: (event: StabilizationEvent) => void,
  ): Promise<void> {
    const channel = new Channel<StabilizationEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("start_clip_stabilization", { clipId, openingIdentity, onEvent: channel });
  },
  cancelClipStabilization: () => invoke<void>("cancel_clip_stabilization"),

  getClaudeSetup: (configPath: string | null) => invoke<ClaudeSetupView>("get_claude_setup", { configPath }),
  addClaudeFolder: (folder: string, configPath: string | null) =>
    invoke<ClaudeSetupView>("add_claude_folder", { folder, configPath }),
  removeClaudeFolder: (folder: string, configPath: string | null) =>
    invoke<ClaudeSetupView>("remove_claude_folder", { folder, configPath }),
  connectClaudeDesktop: (configPath: string | null) =>
    invoke<ClaudeSetupView>("connect_claude_desktop", { configPath }),

  async getWaveform(mediaId: number): Promise<Waveform> {
    return decodeWaveform(await invoke<ArrayBuffer>("get_waveform", { mediaId }));
  },

  async getTimelineSound(firstSample: number, sampleCount: number): Promise<Float32Array> {
    const buffer = await invoke<ArrayBuffer>("get_timeline_sound", {
      firstSample: Math.max(0, Math.floor(firstSample)),
      sampleCount: Math.max(0, Math.floor(sampleCount)),
    });
    return decodeSound(buffer);
  },
  /**
   * Has the back end make ready the sound `getTimelineSound` would give, without
   * waiting for it. The next call to either stops it.
   */
  prepareTimelineSound: (firstSample: number, sampleCount: number) =>
    invoke<void>("prepare_timeline_sound", {
      firstSample: Math.max(0, Math.floor(firstSample)),
      sampleCount: Math.max(0, Math.floor(sampleCount)),
    }),
};

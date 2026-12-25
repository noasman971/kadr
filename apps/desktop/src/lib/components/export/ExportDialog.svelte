<!--
  The export dialog (docs/ux.md, "Export"): what to export (a video, a GIF,
  the sound alone or the picture at the playhead), its size and settings, then
  the progress, then the finished file or a human explanation of what went
  wrong. The export itself lives in `state/exportJob.svelte.ts`, so the dialog
  can be folded away while it runs.
-->
<script lang="ts">
  import { join, videoDir } from "@tauri-apps/api/path";
  import { open } from "@tauri-apps/plugin-dialog";
  import { onMount } from "svelte";

  import { backend } from "../../api/backend";
  import type {
    CopyEstimate,
    ExportFileFormat,
    ExportFormats,
    ExportQuality,
    ExportSize,
    FrameRateChoice,
    ExportVideoCodec,
    ProjectView,
  } from "../../api/types";
  import { copiedPercentOf, copySentenceOf, estimatedBytesWithCopies } from "../../export/copying";
  import {
    CUSTOM_MEGABITS_PER_SECOND,
    DEFAULT_GIF_FRAME_RATE,
    DEFAULT_GIF_SHORTER_SIDE,
    GIF_FRAME_RATES,
    GIF_SHORTER_SIDES,
    MAXIMUM_GIF_SECONDS,
    SOUND_BITS_PER_SECOND,
    estimatedFileSizeInBytes,
    estimatedGifSizeInBytes,
    estimatedSoundFileSizeInBytes,
    exportChoicesFor,
    gifPictureSize,
    hasShapeOf,
    pictureSizeOf,
    shapeOf,
    type PictureSize,
  } from "../../export/exportSizes";
  import { t, translations } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import { exportJob, fileNameOf, folderOf, type FinishedExport } from "../../state/exportJob.svelte";
  import { preferences } from "../../state/preferences.svelte";
  import { TICKS_PER_SECOND, formatShortDuration, formatTimecode, secondsToTicks } from "../../time/ticks";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Icon from "../../ui/Icon.svelte";
  import type { IconName } from "../../ui/icons";
  import KeyCap from "../../ui/KeyCap.svelte";
  import NumberField from "../../ui/NumberField.svelte";
  import CopyCreditsButton from "../editor/CopyCreditsButton.svelte";
  import { formatFrameRate } from "../editor/projectFormat";
  import { FRAME_RATE_CHOICES, frameRateChoiceOf } from "../editor/projectShapes";

  interface Props {
    view: ProjectView;
  }

  let { view }: Props = $props();

  type ExportKind = "video" | "gif" | "sound" | "picture";
  type SoundFormat = "m4a" | "wav" | "mp3";
  type PictureFormat = "png" | "jpeg";

  const KINDS: ReadonlyArray<{ kind: ExportKind; label: MessageKey; icon: IconName }> = [
    { kind: "video", label: "export.kind.video", icon: "film" },
    { kind: "gif", label: "export.kind.gif", icon: "image" },
    { kind: "sound", label: "export.kind.sound", icon: "music" },
    { kind: "picture", label: "export.kind.picture", icon: "frame" },
  ];
  const PRESET_LABELS: Record<ExportSize, MessageKey> = {
    project: "export.preset.project",
    resolution480p: "export.preset.resolution480p",
    resolution720p: "export.preset.resolution720p",
    resolution1080p: "export.preset.resolution1080p",
    resolution1440p: "export.preset.resolution1440p",
    resolution2160p: "export.preset.resolution2160p",
    youtube1080p: "export.preset.youtube1080p",
    youtube4k: "export.preset.youtube4k",
    verticalReelsShorts: "export.preset.verticalReelsShorts",
    square1080: "export.preset.square1080",
  };
  const SHAPE_ICONS: Record<ReturnType<typeof shapeOf>, IconName> = {
    horizontal: "monitor",
    vertical: "smartphone",
    square: "square",
  };
  const QUALITIES: ReadonlyArray<{ quality: ExportQuality; label: MessageKey }> = [
    { quality: "smaller", label: "export.quality.smaller" },
    { quality: "recommended", label: "export.quality.recommended" },
    { quality: "higher", label: "export.quality.higher" },
    { quality: "draft", label: "export.quality.draft" },
    { quality: "custom", label: "export.quality.custom" },
  ];
  const CODECS: ReadonlyArray<{ codec: ExportVideoCodec; label: MessageKey; hint: MessageKey }> = [
    { codec: "h264", label: "export.codec.h264", hint: "export.codec.h264Hint" },
    { codec: "hevc", label: "export.codec.hevc", hint: "export.codec.hevcHint" },
  ];
  const SOUND_FORMATS: ReadonlyArray<{ format: SoundFormat; label: MessageKey; hint: MessageKey }> = [
    { format: "m4a", label: "export.sound.m4a", hint: "export.sound.m4aHint" },
    { format: "wav", label: "export.sound.wav", hint: "export.sound.wavHint" },
    { format: "mp3", label: "export.sound.mp3", hint: "export.sound.mp3Hint" },
  ];
  const PICTURE_FORMATS: ReadonlyArray<{ format: PictureFormat; label: MessageKey; hint: MessageKey }> = [
    { format: "png", label: "export.picture.png", hint: "export.picture.pngHint" },
    { format: "jpeg", label: "export.picture.jpeg", hint: "export.picture.jpegHint" },
  ];
  const GIF_SIZE_LABELS: Record<(typeof GIF_SHORTER_SIDES)[number], MessageKey> = {
    240: "export.gif.size.240",
    320: "export.gif.size.320",
    480: "export.gif.size.480",
  };
  /** The file name extension of each format. */
  const EXTENSIONS: Record<ExportFileFormat, string> = {
    mp4: "mp4",
    gif: "gif",
    m4a: "m4a",
    wav: "wav",
    mp3: "mp3",
    png: "png",
    jpeg: "jpg",
  };
  /** A GIF part starts this long when the dialog opens. */
  const DEFAULT_GIF_PART_SECONDS = 5;
  /** Characters Windows refuses in file names. */
  const FORBIDDEN_FILE_NAME_CHARACTERS = /[\\/:*?"<>|]/g;

  const canvas: PictureSize = $derived({ width: view.settings.canvasWidth, height: view.settings.canvasHeight });
  const frameRate = $derived({
    numerator: view.settings.frameRateNumerator,
    denominator: view.settings.frameRateDenominator,
  });
  const projectFramesPerSecond = $derived(frameRate.numerator / frameRate.denominator);
  const durationSeconds = $derived(view.durationTicks / TICKS_PER_SECOND);

  let kind = $state<ExportKind>("video");
  let size = $state<ExportSize>("project");
  let fileName = $state("");
  let folder = $state("");
  let videoCodec = $state<ExportVideoCodec>("h264");
  /** The video's frames per second: the project's, or one chosen for this export. */
  let exportFrameRate = $state<FrameRateChoice | "project">("project");
  let quality = $state<ExportQuality>("recommended");
  let customMegabitsPerSecond = $state(8);
  let usesHardwareEncoder = $state(true);
  let gifShorterSide = $state<number>(DEFAULT_GIF_SHORTER_SIDE);
  let gifFramesPerSecond = $state(DEFAULT_GIF_FRAME_RATE);
  let gifUsesWholeTimeline = $state(true);
  let gifStartSeconds = $state(0);
  let gifEndSeconds = $state(DEFAULT_GIF_PART_SECONDS);
  let soundFormat = $state<SoundFormat>("m4a");
  let pictureFormat = $state<PictureFormat>("png");
  /** What this computer can write; `null` until the back end answered. */
  let formats = $state<ExportFormats | null>(null);
  /** What copying the unchanged parts would copy; `null` until the back end answered. */
  let copyEstimate = $state<CopyEstimate | null>(null);

  const format: ExportFileFormat = $derived(
    kind === "video" ? "mp4" : kind === "gif" ? "gif" : kind === "sound" ? soundFormat : pictureFormat,
  );
  const choices = $derived(exportChoicesFor(canvas));
  /** The chosen rate, unless it is the project's own. */
  const chosenFrameRate = $derived(
    exportFrameRate === "project" || exportFrameRate === frameRateChoiceOf(view.settings) ? null : exportFrameRate,
  );
  const framesPerSecond = $derived.by(() => {
    const chosen = FRAME_RATE_CHOICES.find((entry) => entry.choice === chosenFrameRate);
    return chosen ? chosen.numerator / chosen.denominator : projectFramesPerSecond;
  });
  const picture = $derived(pictureSizeOf(size, canvas));
  const isSized = $derived(kind === "video" || kind === "picture");
  const changesShape = $derived(isSized && !hasShapeOf(picture, canvas));
  const cleanFileName = $derived(fileName.replace(FORBIDDEN_FILE_NAME_CHARACTERS, "").trim());

  const copiesUnchangedParts = $derived(kind === "video" && preferences.copiesUnchangedParts);
  /** What is copied, when something is. */
  const copies = $derived(copiesUnchangedParts && copyEstimate?.videoCodec ? copyEstimate : null);
  const copyLine = $derived.by(() => {
    if (!preferences.copiesUnchangedParts) {
      return t("export.copy.hint");
    }
    if (!copyEstimate) {
      return t("export.copy.looking");
    }
    const { key, copiedSeconds, durationSeconds: total } = copySentenceOf(copyEstimate);
    return t(key, { copied: formatSeconds(copiedSeconds), total: formatSeconds(total) });
  });
  /** The file's codec: that of the videos copied, or the one chosen. */
  const writtenCodec = $derived<ExportVideoCodec>(copies?.videoCodec ?? videoCodec);
  const codecAvailability = $derived(formats?.videoCodecs.find((candidate) => candidate.codec === writtenCodec) ?? null);
  const codecProblem = $derived(codecAvailability && !codecAvailability.isAvailable ? codecAvailability.unavailableReason : null);
  const customBitRateIsValid = $derived(
    customMegabitsPerSecond >= CUSTOM_MEGABITS_PER_SECOND.minimum && customMegabitsPerSecond <= CUSTOM_MEGABITS_PER_SECOND.maximum,
  );

  /** The GIF sizes worth offering: one row per distinct size (a small project has fewer). */
  const gifChoices = $derived.by(() => {
    const seen = new Set<string>();
    return GIF_SHORTER_SIDES.flatMap((shorterSide) => {
      const gifPicture = gifPictureSize(canvas, shorterSide);
      const key = `${gifPicture.width}x${gifPicture.height}`;
      if (seen.has(key)) {
        return [];
      }
      seen.add(key);
      return [{ shorterSide, picture: gifPicture }];
    });
  });
  const gifPicture = $derived(gifPictureSize(canvas, gifShorterSide));
  const gifRange = $derived(
    gifUsesWholeTimeline
      ? { startSeconds: 0, endSeconds: durationSeconds }
      : { startSeconds: gifStartSeconds, endSeconds: Math.min(gifEndSeconds, durationSeconds) },
  );
  const gifSeconds = $derived(Math.max(0, gifRange.endSeconds - gifRange.startSeconds));
  const gifProblem: MessageKey | null = $derived(
    gifRange.endSeconds <= gifRange.startSeconds || gifEndSeconds > durationSeconds + 1e-6
      ? "export.gif.emptyRange"
      : gifSeconds > MAXIMUM_GIF_SECONDS + 1e-6
        ? "export.gif.tooLong"
        : null,
  );
  const soundAvailability = $derived(formats?.soundFormats.find((candidate) => candidate.format === soundFormat) ?? null);

  const settingsProblem = $derived.by(() => {
    switch (kind) {
      case "video":
        return codecProblem !== null || (quality === "custom" && !customBitRateIsValid);
      case "gif":
        return gifProblem !== null;
      case "sound":
        return soundAvailability !== null && !soundAvailability.isAvailable;
      case "picture":
        return false;
    }
  });
  const canStart = $derived(cleanFileName !== "" && folder !== "" && view.durationTicks > 0 && !settingsProblem);

  const estimatedBytes = $derived.by(() => {
    switch (kind) {
      case "video": {
        const encodedBytes = estimatedFileSizeInBytes(picture, framesPerSecond, durationSeconds, {
          codec: writtenCodec,
          quality,
          customMegabitsPerSecond,
        });
        return copies ? estimatedBytesWithCopies(copies, encodedBytes) : encodedBytes;
      }
      case "gif":
        return estimatedGifSizeInBytes(gifPicture, gifFramesPerSecond, gifSeconds);
      case "sound":
        return estimatedSoundFileSizeInBytes(soundFormat, durationSeconds, view.settings.audioSampleRate);
      case "picture":
        return null;
    }
  });

  const formatSummary = $derived.by(() => {
    switch (kind) {
      case "video":
        return `MP4 · ${writtenCodec === "hevc" ? "HEVC" : "H.264"} · AAC`;
      case "gif":
        return t("export.gif.summary");
      case "sound":
        return soundFormat === "wav"
          ? `WAV · 16-bit · ${translations.formatNumber(view.settings.audioSampleRate / 1000, 1)} kHz`
          : `${soundFormat === "m4a" ? "M4A · AAC" : "MP3"} · ${SOUND_BITS_PER_SECOND[soundFormat] / 1000} kb/s`;
      case "picture":
        return pictureFormat === "png" ? "PNG" : "JPEG";
    }
  });

  onMount(async () => {
    fileName = view.name;
    folder = preferences.lastExportFolder || (await videoDir());
    const playheadSeconds = editor.playheadTicks / TICKS_PER_SECOND;
    gifUsesWholeTimeline = durationSeconds <= MAXIMUM_GIF_SECONDS;
    gifStartSeconds = playheadSeconds + 1 <= durationSeconds ? roundToTenths(playheadSeconds) : 0;
    gifEndSeconds = roundToTenths(Math.min(gifStartSeconds + DEFAULT_GIF_PART_SECONDS, durationSeconds));
    try {
      formats = await backend.getExportFormats();
    } catch {
      // Without the list every format is offered; the back end refuses one it cannot write.
      formats = null;
    }
  });

  // What can be copied depends on the project, on the size and on the frame rate. Only the
  // answer to the last question counts.
  $effect(() => {
    void view.revision;
    // Another shape switches the project itself: it is then exported at its own size.
    const asked = { size: changesShape ? ("project" as const) : size, frameRate: chosenFrameRate };
    copyEstimate = null;
    if (!copiesUnchangedParts || changesShape) {
      return;
    }
    let isLastAsked = true;
    backend.getCopyEstimate(asked).then(
      (estimate) => {
        if (isLastAsked) {
          copyEstimate = estimate;
        }
      },
      // The export copies what it can all the same; only the line stays unsaid.
      () => {},
    );
    return () => {
      isLastAsked = false;
    };
  });

  function roundToTenths(seconds: number): number {
    return Math.round(seconds * 10) / 10;
  }

  const SHAPE_NAMES: Record<ReturnType<typeof shapeOf>, MessageKey> = {
    horizontal: "export.shape.horizontal",
    vertical: "export.shape.vertical",
    square: "export.shape.square",
  };

  function shapeName(shape: ReturnType<typeof shapeOf>): string {
    return t(SHAPE_NAMES[shape]);
  }

  function formatMegabytes(bytes: number): string {
    return t("export.megabytes", { value: translations.formatNumber(bytes / 1_000_000, bytes < 10_000_000 ? 1 : 0) });
  }

  function formatSeconds(seconds: number): string {
    return formatShortDuration(Math.max(0, seconds) * TICKS_PER_SECOND);
  }

  function isSoundFormatAvailable(candidate: SoundFormat): boolean {
    return formats?.soundFormats.find((entry) => entry.format === candidate)?.isAvailable ?? true;
  }

  function soundFormatProblem(candidate: SoundFormat): string | undefined {
    return formats?.soundFormats.find((entry) => entry.format === candidate)?.unavailableReason ?? undefined;
  }

  function codecEntry(candidate: ExportVideoCodec) {
    return formats?.videoCodecs.find((entry) => entry.codec === candidate) ?? null;
  }

  async function chooseFolder(): Promise<void> {
    const chosen = await open({ directory: true, multiple: false, defaultPath: folder, title: t("export.folder") });
    if (typeof chosen === "string") {
      folder = chosen;
    }
  }

  /** The name typed, with the format's extension (kept when already there). */
  function fileNameWithExtension(): string {
    const extensions = format === "jpeg" ? ["jpg", "jpeg"] : [EXTENSIONS[format]];
    const lowerCase = cleanFileName.toLowerCase();
    return extensions.some((extension) => lowerCase.endsWith(`.${extension}`))
      ? cleanFileName
      : `${cleanFileName}.${EXTENSIONS[format]}`;
  }

  async function startExport(): Promise<void> {
    if (!canStart) {
      return;
    }
    if (changesShape) {
      // Another shape: the project itself switches (one undo step), then exports at its new size.
      await editor.edit({ type: "setCanvasSize", width: picture.width, height: picture.height });
    }
    preferences.update({ lastExportFolder: folder });
    await exportJob.start({
      filePath: await join(folder, fileNameWithExtension()),
      format,
      size: changesShape ? "project" : size,
      frameRate: kind === "video" ? chosenFrameRate : null,
      videoCodec,
      quality,
      customMegabitsPerSecond,
      gifShorterSideInPixels: gifShorterSide,
      gifFramesPerSecond,
      gifRange: gifUsesWholeTimeline
        ? null
        : {
            startTicks: secondsToTicks(gifRange.startSeconds),
            endTicks: Math.min(secondsToTicks(gifRange.endSeconds), view.durationTicks),
          },
      pictureTimeTicks: Math.min(editor.playheadTicks, view.durationTicks),
      usesHardwareEncoder,
      copiesUnchangedParts,
      replacesExistingFile: false,
    });
  }

  /** What made the file: how much was copied, then the encoder and what drew the rest. */
  function resultDetails(finished: FinishedExport): string {
    const copiedPercent = copiedPercentOf(finished);
    const copied = copiedPercent > 0 ? [t("export.copy.done", { percent: copiedPercent })] : [];
    const encoded = copiedPercent < 100 ? [finished.encoderName, finished.rendererDescription] : [];
    return [...copied, ...encoded].filter((detail) => detail !== "").join(" · ");
  }

  function copyDetails(): void {
    void navigator.clipboard.writeText(exportJob.failure?.details ?? "");
  }

  function handleKeydown(event: KeyboardEvent): void {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "e" && exportJob.phase === "setup") {
      event.preventDefault();
      void startExport();
    }
  }

  const READY_TITLES: Record<ExportFileFormat, MessageKey> = {
    mp4: "export.done.ready",
    gif: "export.done.readyGif",
    m4a: "export.done.readySound",
    wav: "export.done.readySound",
    mp3: "export.done.readySound",
    png: "export.done.readyPicture",
    jpeg: "export.done.readyPicture",
  };
</script>

{#snippet presetChoice(presetSize: ExportSize, presetPicture: PictureSize)}
  <label class="preset" class:selected={size === presetSize}>
    <input type="radio" name="preset" value={presetSize} bind:group={size} />
    <span class="preset-icon"><Icon name={SHAPE_ICONS[shapeOf(presetPicture)]} size={18} /></span>
    <span class="preset-text">
      <strong>{t(PRESET_LABELS[presetSize])}</strong>
      <small class="tabular">
        {presetPicture.width} × {presetPicture.height}{presetSize === "project" && kind === "video"
          ? ` · ${formatFrameRate(view.settings)} ${t("export.fps")}`
          : ""}{!hasShapeOf(presetPicture, canvas) ? ` · ${shapeName(shapeOf(presetPicture))}` : ""}
      </small>
    </span>
    {#if presetSize === "project"}<span class="suggested">{t("export.suggested")}</span>{/if}
  </label>
{/snippet}

{#snippet optionRow(name: string, value: string, selected: boolean, label: string, hint: string, disabled: boolean, problem: string | undefined, onpick: () => void)}
  <label class="preset" class:selected class:disabled title={problem}>
    <input type="radio" {name} {value} checked={selected} {disabled} onchange={onpick} />
    <span class="preset-text">
      <strong>{label}</strong>
      <small>{disabled ? t("export.sound.unavailable") : hint}</small>
    </span>
  </label>
{/snippet}

<Dialog title={t("export.title")} widthInPixels={780} onClose={() => exportJob.closeDialog()}>
  {#if exportJob.phase === "setup"}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="setup-area" onkeydown={handleKeydown}>
      <div class="kinds" role="radiogroup" aria-label={t("export.kinds")}>
        {#each KINDS as entry (entry.kind)}
          <label class="kind" class:selected={kind === entry.kind}>
            <input type="radio" name="kind" value={entry.kind} bind:group={kind} />
            <Icon name={entry.icon} size={16} />{t(entry.label)}
          </label>
        {/each}
      </div>
      <div class="setup">
        <fieldset class="presets">
          {#if isSized}
            <legend class="visually-hidden">{t(kind === "video" ? "export.presets" : "export.pictureSizes")}</legend>
            <span class="group-name">{t("export.group.projectShape")}</span>
            {#each choices.projectShape as preset (preset.size)}
              {@render presetChoice(preset.size, preset.picture)}
            {/each}
            {#if choices.otherShapes.length > 0}
              <span class="group-name">{t("export.group.otherShapes")}</span>
              {#each choices.otherShapes as preset (preset.size)}
                {@render presetChoice(preset.size, preset.picture)}
              {/each}
            {/if}
          {:else if kind === "gif"}
            <legend class="visually-hidden">{t("export.gif.sizes")}</legend>
            <span class="group-name">{t("export.gif.sizes")}</span>
            {#each gifChoices as choice (choice.shorterSide)}
              <label class="preset" class:selected={gifShorterSide === choice.shorterSide}>
                <input type="radio" name="gif-size" value={choice.shorterSide} bind:group={gifShorterSide} />
                <span class="preset-icon"><Icon name={SHAPE_ICONS[shapeOf(choice.picture)]} size={18} /></span>
                <span class="preset-text">
                  <strong>{t(GIF_SIZE_LABELS[choice.shorterSide])}</strong>
                  <small class="tabular">{choice.picture.width} × {choice.picture.height}</small>
                </span>
              </label>
            {/each}
          {:else}
            <legend class="visually-hidden">{t("export.sound.formats")}</legend>
            <span class="group-name">{t("export.sound.formats")}</span>
            {#each SOUND_FORMATS as entry (entry.format)}
              {@render optionRow(
                "sound-format",
                entry.format,
                soundFormat === entry.format,
                t(entry.label),
                t(entry.hint),
                !isSoundFormatAvailable(entry.format),
                soundFormatProblem(entry.format),
                () => (soundFormat = entry.format),
              )}
            {/each}
          {/if}
        </fieldset>

        <div class="settings">
          {#if changesShape}
            <p class="notice">
              <Icon name="info" size={16} />
              {t("export.shapeChange", {
                presetShape: shapeName(shapeOf(picture)),
                projectShape: shapeName(shapeOf(canvas)),
              })}
            </p>
          {/if}
          <label class="field">
            <span>{t("export.fileName")}</span>
            <span class="file-name"
              ><input bind:value={fileName} spellcheck="false" /><span class="extension">.{EXTENSIONS[format]}</span></span
            >
          </label>
          <div class="field">
            <span>{t("export.folder")}</span>
            <span class="folder">
              <span class="folder-path" title={folder}><Icon name="folder" size={14} />{folder}</span>
              <Button onclick={chooseFolder}>{t("export.choose")}</Button>
            </span>
          </div>

          {#if kind === "video"}
            <label class="field">
              <span>{t("export.frameRate")}</span>
              <select bind:value={exportFrameRate}>
                <option value="project">{t("export.frameRate.project", { value: formatFrameRate(view.settings) })}</option>
                {#each FRAME_RATE_CHOICES as entry (entry.choice)}
                  <option value={entry.choice}>{t("export.frameRate.value", { value: translations.formatNumber(entry.numerator / entry.denominator, 3) })}</option>
                {/each}
              </select>
              {#if chosenFrameRate !== null && framesPerSecond > projectFramesPerSecond}
                <small class="muted">{t("export.frameRate.higherHint")}</small>
              {/if}
            </label>
            <div class="field">
              <label class="switch">
                <input
                  type="checkbox"
                  role="switch"
                  checked={preferences.copiesUnchangedParts}
                  aria-describedby="copy-line"
                  onchange={(event) => preferences.update({ copiesUnchangedParts: event.currentTarget.checked })}
                />{t("export.copy")}
              </label>
              <small id="copy-line" class="muted" aria-live="polite">{copyLine}</small>
            </div>
            <fieldset class="field">
              <legend>{t("export.codec")}</legend>
              <div class="choices">
                {#each CODECS as entry (entry.codec)}
                  {@const availability = codecEntry(entry.codec)}
                  {@const isUnavailable = availability !== null && !availability.isAvailable}
                  <!-- A file with copies is compressed as the videos copied are. -->
                  <label
                    class:disabled={isUnavailable || (copies !== null && writtenCodec !== entry.codec)}
                    title={availability?.unavailableReason ?? undefined}
                  >
                    <input
                      type="radio"
                      name="codec"
                      value={entry.codec}
                      checked={writtenCodec === entry.codec}
                      onchange={() => (videoCodec = entry.codec)}
                      disabled={isUnavailable || copies !== null}
                    />{t(entry.label)}
                    <small class="muted">
                      {isUnavailable
                        ? t("export.codec.unavailable")
                        : t(copies !== null && writtenCodec === entry.codec ? "export.copy.codec" : entry.hint)}
                    </small>
                  </label>
                {/each}
              </div>
              {#if writtenCodec === "hevc" && codecAvailability && codecAvailability.isAvailable && !codecAvailability.hasHardwareEncoder}
                <small class="muted">{t("export.codec.softwareOnly")}</small>
              {/if}
            </fieldset>
            <fieldset class="field">
              <legend>{t("export.quality")}</legend>
              <div class="choices">
                {#each QUALITIES as entry (entry.quality)}
                  <label><input type="radio" value={entry.quality} bind:group={quality} />{t(entry.label)}</label>
                {/each}
              </div>
              {#if quality === "custom"}
                <div class="bit-rate">
                  <NumberField
                    label={t("export.quality.custom")}
                    value={customMegabitsPerSecond}
                    unit={t("export.quality.megabitsPerSecond")}
                    step={0.5}
                    min={CUSTOM_MEGABITS_PER_SECOND.minimum}
                    max={CUSTOM_MEGABITS_PER_SECOND.maximum}
                    decimals={1}
                    onCommit={(value) => (customMegabitsPerSecond = value)}
                  />
                  <small class="muted">
                    {t("export.quality.customRange", {
                      minimum: translations.formatNumber(CUSTOM_MEGABITS_PER_SECOND.minimum, 1),
                      maximum: translations.formatNumber(CUSTOM_MEGABITS_PER_SECOND.maximum, 0),
                    })}
                  </small>
                </div>
              {/if}
            </fieldset>
            <details>
              <summary>{t("export.advanced")}</summary>
              <div class="choices">
                <label><input type="radio" value={true} bind:group={usesHardwareEncoder} />{t("export.encoder.hardware")}</label>
                <label><input type="radio" value={false} bind:group={usesHardwareEncoder} />{t("export.encoder.software")}</label>
              </div>
            </details>
          {:else if kind === "gif"}
            <fieldset class="field">
              <legend>{t("export.gif.frameRate")}</legend>
              <div class="choices">
                {#each GIF_FRAME_RATES as rate (rate)}
                  <label><input type="radio" value={rate} bind:group={gifFramesPerSecond} />{rate}</label>
                {/each}
              </div>
            </fieldset>
            <fieldset class="field">
              <legend>{t("export.gif.range")}</legend>
              <div class="choices">
                <label><input type="radio" value={true} bind:group={gifUsesWholeTimeline} />{t("export.gif.range.whole")}</label>
                <label><input type="radio" value={false} bind:group={gifUsesWholeTimeline} />{t("export.gif.range.choose")}</label>
              </div>
              {#if !gifUsesWholeTimeline}
                <div class="range">
                  <NumberField
                    label={t("export.gif.range.part")}
                    value={gifStartSeconds}
                    unit={t("export.gif.range.seconds")}
                    step={0.1}
                    min={0}
                    max={durationSeconds}
                    decimals={1}
                    onCommit={(value) => (gifStartSeconds = value)}
                  />
                  <NumberField
                    label={t("export.gif.range.to")}
                    value={gifEndSeconds}
                    unit={t("export.gif.range.seconds")}
                    step={0.1}
                    min={0}
                    max={durationSeconds}
                    decimals={1}
                    onCommit={(value) => (gifEndSeconds = value)}
                  />
                </div>
              {/if}
              {#if gifProblem}
                <p class="notice"><Icon name="info" size={16} />{t(gifProblem, { seconds: MAXIMUM_GIF_SECONDS })}</p>
              {/if}
            </fieldset>
            <small class="muted">{t("export.gif.hint")}</small>
          {:else if kind === "picture"}
            <fieldset class="field">
              <legend>{t("export.picture.format")}</legend>
              <div class="choices">
                {#each PICTURE_FORMATS as entry (entry.format)}
                  <label
                    ><input type="radio" value={entry.format} bind:group={pictureFormat} />{t(entry.label)}
                    <small class="muted">{t(entry.hint)}</small></label
                  >
                {/each}
              </div>
            </fieldset>
          {/if}

          <dl class="summary">
            {#if kind === "picture"}
              <div>
                <dt>{t("export.picture.at")}</dt>
                <dd class="tabular">{formatTimecode(Math.min(editor.playheadTicks, view.durationTicks), frameRate)}</dd>
              </div>
              <div><dt>{t("export.picture.size")}</dt><dd class="tabular">{picture.width} × {picture.height}</dd></div>
            {:else}
              <div>
                <dt>{t("export.length")}</dt>
                <dd class="tabular">{kind === "gif" ? formatSeconds(gifSeconds) : formatShortDuration(view.durationTicks)}</dd>
              </div>
            {/if}
            {#if estimatedBytes !== null}
              <div>
                <dt>{t("export.estimatedSize")}</dt>
                <dd class="tabular">≈ {formatMegabytes(estimatedBytes)}</dd>
              </div>
            {/if}
            <div><dt></dt><dd class="muted">{formatSummary}</dd></div>
          </dl>
        </div>
      </div>
    </div>
  {:else if exportJob.phase === "running"}
    <div class="running" aria-live="polite">
      <div class="running-head">
        <strong>{t("export.running")}</strong>
        <span class="percent tabular">{exportJob.percentDone} %</span>
      </div>
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={exportJob.percentDone}>
        <span style:width="{exportJob.percentDone}%"></span>
      </div>
      <div class="running-numbers tabular">
        {#if exportJob.format === "mp4"}
          <span>
            {t("export.frames", {
              current: exportJob.progress.encodedFrameCount,
              total: exportJob.progress.totalFrameCount,
            })}
          </span>
        {/if}
        <span>{t("export.elapsed", { time: formatSeconds(exportJob.progress.elapsedSeconds) })}</span>
        {#if exportJob.secondsLeft !== null}
          <span>{t("export.timeLeft", { time: formatSeconds(exportJob.secondsLeft) })}</span>
        {/if}
      </div>
      <p class="muted">{t("export.keepEditingHint")}</p>
      <p class="file tabular"><Icon name="film" size={14} />{exportJob.filePath}</p>
    </div>
  {:else if exportJob.phase === "finished" && exportJob.finished}
    {@const finished = exportJob.finished}
    {@const isPicture = exportJob.format === "png" || exportJob.format === "jpeg"}
    <div class="result">
      <span class="result-icon done"><Icon name="circleCheck" size={32} /></span>
      <div>
        <strong class="result-title">{t(READY_TITLES[exportJob.format])}</strong>
        <p class="result-file">{fileNameOf(finished.filePath)}</p>
        <p class="muted tabular">
          {#if isPicture}
            {t("export.done.pictureSummary", {
              folder: folderOf(finished.filePath),
              size: formatMegabytes(finished.fileSizeInBytes),
              time: formatSeconds(finished.elapsedSeconds),
            })}
          {:else}
            {t("export.done.summary", {
              folder: folderOf(finished.filePath),
              length: formatSeconds(finished.durationSeconds),
              size: formatMegabytes(finished.fileSizeInBytes),
              time: formatSeconds(finished.elapsedSeconds),
            })}
          {/if}
        </p>
        <p class="muted small">
          {resultDetails(finished)}
        </p>
        {#if exportJob.creditsText !== null}
          <div class="credits">
            <p>{t("sounds.creditNeeded")}</p>
            <CopyCreditsButton text={exportJob.creditsText} />
          </div>
        {/if}
        {#if finished.warnings.length > 0}
          <div class="warnings">
            <strong>{t("export.warnings")}</strong>
            <ul>{#each finished.warnings as warning (warning)}<li>{warning}</li>{/each}</ul>
          </div>
        {/if}
      </div>
    </div>
  {:else if exportJob.phase === "failed" && exportJob.failure}
    <div class="result">
      <span class="result-icon failed"><Icon name="circleAlert" size={32} /></span>
      <div>
        <strong class="result-title">{t("export.failed.title")}</strong>
        <p>{exportJob.failure.message}</p>
        <details>
          <summary>{t("error.details")}</summary>
          <pre>{exportJob.failure.details}</pre>
        </details>
      </div>
    </div>
  {/if}

  {#snippet footer()}
    {#if exportJob.phase === "setup"}
      <span class="hint"><KeyCap text="Ctrl" /> <KeyCap text="E" /></span>
      <span class="spacer"></span>
      <Button onclick={() => exportJob.closeDialog()}>{t("common.cancel")}</Button>
      <Button variant="primary" disabled={!canStart} onclick={startExport}><Icon name="download" />{t("export.start")}</Button>
    {:else if exportJob.phase === "running"}
      <span class="spacer"></span>
      <Button variant="danger" onclick={() => exportJob.cancel()}>{t("export.cancel")}</Button>
      <Button variant="primary" onclick={() => exportJob.keepEditing()}>{t("export.keepEditing")}</Button>
    {:else if exportJob.phase === "finished" && exportJob.finished}
      {@const filePath = exportJob.finished.filePath}
      <Button onclick={() => void backend.revealExportedFile(filePath)}><Icon name="folderOpen" />{t("export.showInFolder")}</Button>
      <Button onclick={() => void backend.openExportedFile(filePath)}
        ><Icon name="play" />{t(exportJob.format === "mp4" ? "export.play" : "export.openFile")}</Button
      >
      <span class="spacer"></span>
      <Button variant="primary" onclick={() => exportJob.closeDialog()}>{t("common.close")}</Button>
    {:else}
      <Button onclick={copyDetails}><Icon name="copy" />{t("export.copyDetails")}</Button>
      <span class="spacer"></span>
      <Button onclick={() => exportJob.closeDialog()}>{t("common.close")}</Button>
      <Button variant="primary" onclick={() => void exportJob.tryAgain()}>{t("export.tryAgain")}</Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .setup-area {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  .kinds {
    display: flex;
    gap: var(--space-1);
    padding: 3px;
    border-radius: var(--radius-lg);
    background: var(--color-bg-inset);
    align-self: flex-start;
  }
  .kind {
    position: relative;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px var(--space-3);
    border-radius: var(--radius-md);
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  .kind input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .kind.selected {
    background: var(--color-bg-raised);
    color: var(--color-text);
    box-shadow: 0 0 0 1px var(--color-border);
  }
  .kind:focus-within {
    outline: 2px solid var(--color-focus-ring);
    outline-offset: 1px;
  }
  .preset.disabled,
  .choices label.disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }
  .choices small {
    margin-left: 2px;
  }
  .switch {
    display: flex;
    align-items: center;
    gap: 6px;
    align-self: flex-start;
  }
  .switch input {
    accent-color: var(--color-accent);
  }
  .bit-rate,
  .range {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-2);
    max-width: 360px;
  }
  .setup {
    display: grid;
    grid-template-columns: 260px minmax(0, 1fr);
    gap: var(--space-5);
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  .presets {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .group-name {
    margin-top: var(--space-2);
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
  }
  .group-name:first-of-type {
    margin-top: 0;
  }
  .preset {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-lg);
    cursor: pointer;
  }
  .preset:hover {
    background: var(--color-bg-raised);
  }
  .preset.selected {
    border-color: var(--color-accent);
    background: var(--color-accent-soft);
  }
  .preset input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .preset:focus-within {
    outline: 2px solid var(--color-focus-ring);
    outline-offset: 2px;
  }
  .preset-icon {
    color: var(--color-text-secondary);
    display: grid;
    place-items: center;
  }
  .preset-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .preset-text small {
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
  }
  .suggested {
    margin-left: auto;
    padding: 2px 6px;
    border-radius: var(--radius-sm);
    background: var(--color-bg-active);
    color: var(--color-accent-text);
    font-size: var(--font-size-xs);
  }
  .settings {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    min-width: 0;
  }
  .notice {
    display: flex;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-3);
    border-radius: var(--radius-md);
    background: var(--color-accent-soft);
    font-size: var(--font-size-sm);
    line-height: 1.5;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .field select {
    height: 30px;
    padding: 0 var(--space-2);
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    font: inherit;
  }
  .field > span:first-child,
  legend {
    font-size: var(--font-size-sm);
    color: var(--color-text-secondary);
    padding: 0;
  }
  .file-name {
    display: flex;
    align-items: center;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
  }
  .file-name input {
    flex: 1;
    min-width: 0;
    height: var(--control-height);
    padding: 0 var(--space-2);
    border: 0;
    background: transparent;
  }
  .extension {
    padding: 0 var(--space-2);
    color: var(--color-text-muted);
  }
  .folder {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .folder-path {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--color-text-secondary);
  }
  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-4);
  }
  .choices label {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  details summary {
    cursor: pointer;
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
    margin-bottom: var(--space-2);
  }
  .summary {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding-top: var(--space-3);
    border-top: 1px solid var(--color-border);
  }
  .summary div {
    display: flex;
    justify-content: space-between;
  }
  .summary dt {
    color: var(--color-text-secondary);
  }
  .summary dd {
    margin: 0;
  }
  .muted {
    color: var(--color-text-muted);
  }
  .small {
    font-size: var(--font-size-xs);
  }
  .running {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .running-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
  }
  .percent {
    font-size: 28px;
    font-weight: var(--font-weight-semibold);
  }
  .bar {
    height: 8px;
    border-radius: 4px;
    background: var(--color-bg-inset);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--color-accent);
    transition: width var(--duration-fast) linear;
  }
  .running-numbers {
    display: flex;
    gap: var(--space-5);
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
  }
  .running p,
  .result p {
    margin: 0;
  }
  .file {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    overflow-wrap: anywhere;
  }
  .result {
    display: flex;
    gap: var(--space-4);
    align-items: flex-start;
  }
  .result > div {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }
  .result-icon.done {
    color: var(--color-success);
  }
  .result-icon.failed {
    color: var(--color-danger);
  }
  .result-title {
    font-size: var(--font-size-lg);
  }
  .result-file {
    font-weight: var(--font-weight-medium);
    overflow-wrap: anywhere;
  }
  .credits {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-top: var(--space-3);
  }
  .credits p {
    margin: 0;
  }
  .warnings ul {
    margin: 4px 0 0;
    padding-left: var(--space-5);
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
  }
  pre {
    margin: 0;
    padding: var(--space-2);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    white-space: pre-wrap;
    font-size: var(--font-size-xs);
  }
  .hint {
    color: var(--color-text-muted);
  }
  .spacer {
    flex: 1;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>

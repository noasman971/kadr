<!--
  The export sheet's choices (phase 9p, decision record 0152): the video, its
  sound alone, a GIF or the picture at the playhead; a video's resolution
  (480p to 4K in the project's shape), frame rate, quality and compression
  (HEVC only when the phone has an encoder for it); a GIF's size and frames
  per second; a picture's file. *Export* starts it; the back end refuses at
  once what the phone cannot write.
-->
<script lang="ts">
  import type { ExportSize, FrameRateChoice } from "$desktop/api/types";
  import { GIF_FRAME_RATES, GIF_SHORTER_SIDES } from "$desktop/export/exportSizes";

  import ChoiceChips from "./ChoiceChips.svelte";
  import Icon from "./Icon.svelte";
  import {
    EXPORT_FRAME_RATES,
    MOBILE_EXPORT_QUALITIES,
    type ExportKind,
    type MobileExportQuality,
    type PictureFormat,
  } from "../editing/exportChoices";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.exportChoices;
  const choices = $derived(tool.choices);
  const view = $derived(editorSession.view);

  const KINDS: Array<{ kind: ExportKind; icon: "film" | "music" | "play" | "image"; name: MobileMessageKey; hint: MobileMessageKey }> = [
    { kind: "video", icon: "film", name: "export.video", hint: "export.videoHint" },
    { kind: "sound", icon: "music", name: "export.sound", hint: "export.soundHint" },
    { kind: "gif", icon: "play", name: "export.gif", hint: "export.gifHint" },
    { kind: "picture", icon: "image", name: "export.picture", hint: "export.pictureHint" },
  ];

  /** "480p" to "4K", by the shorter side, as phones name them. */
  const RESOLUTION_NAMES: Record<string, string> = {
    resolution480p: "480p",
    resolution720p: "720p",
    resolution1080p: "1080p",
    resolution1440p: "2K",
    resolution2160p: "4K",
  };

  const sizeOptions = $derived(
    tool.sizes.map((choice) => ({
      value: choice.size,
      label: choice.size === "project" ? translate("export.sizeOfProject") : (RESOLUTION_NAMES[choice.size] ?? choice.size),
    })),
  );
  const chosenPicture = $derived(tool.sizes.find((choice) => choice.size === choices.size)?.picture ?? null);

  const projectFrameRate = $derived(
    view ? Math.round((view.settings.frameRateNumerator / view.settings.frameRateDenominator) * 1000) / 1000 : 0,
  );
  const PROJECT_FRAME_RATE = "project";
  const frameRateOptions = $derived([
    { value: PROJECT_FRAME_RATE, label: translate("export.frameRateOfProject", { value: projectFrameRate }) },
    ...EXPORT_FRAME_RATES.map((rate) => ({ value: rate, label: rate })),
  ]);

  const qualityOptions = MOBILE_EXPORT_QUALITIES.map((quality) => ({
    value: quality,
    label: translate(`export.quality.${quality}` as MobileMessageKey),
  }));
  const codecOptions = [
    { value: "h264" as const, label: translate("export.codec.h264") },
    { value: "hevc" as const, label: translate("export.codec.hevc") },
  ];
  const gifSizeOptions = GIF_SHORTER_SIDES.map((side) => ({
    value: String(side),
    label: translate("export.gifSide", { side }),
  }));
  const gifRateOptions = GIF_FRAME_RATES.map((rate) => ({ value: String(rate), label: String(rate) }));
  const pictureOptions = [
    { value: "jpeg" as const, label: translate("export.picture.jpeg") },
    { value: "png" as const, label: translate("export.picture.png") },
  ];

  const canExport = $derived(choices.kind !== "sound" || editorSession.hasSound);
  const megabytes = $derived(tool.estimatedBytes === null ? null : Math.max(0.1, tool.estimatedBytes / 1_000_000));
</script>

<div class="choices">
  <div class="kinds" role="radiogroup" aria-label={translate("export.what")}>
    {#each KINDS as entry (entry.kind)}
      <button
        type="button"
        role="radio"
        class="kind"
        class:chosen={choices.kind === entry.kind}
        aria-checked={choices.kind === entry.kind}
        disabled={entry.kind === "sound" && !editorSession.hasSound}
        onclick={() => tool.choose({ kind: entry.kind })}
      >
        <Icon name={entry.icon} size={22} />
        <span class="kind-name">{translate(entry.name)}</span>
      </button>
    {/each}
  </div>
  <p class="hint">{translate(KINDS.find((entry) => entry.kind === choices.kind)?.hint ?? "export.videoHint")}</p>

  {#if choices.kind === "video" || choices.kind === "picture"}
    <div class="setting">
      <span class="label">{translate("export.resolution")}</span>
      <ChoiceChips
        label={translate("export.resolution")}
        options={sizeOptions}
        chosen={choices.size}
        onChoose={(size: ExportSize) => tool.choose({ size })}
        wraps
      />
      {#if chosenPicture}
        <span class="hint">{translate("export.pictureSize", { width: chosenPicture.width, height: chosenPicture.height })}</span>
      {/if}
    </div>
  {/if}

  {#if choices.kind === "video"}
    <div class="setting">
      <span class="label">{translate("export.frameRate")}</span>
      <ChoiceChips
        label={translate("export.frameRate")}
        options={frameRateOptions}
        chosen={choices.frameRate ?? PROJECT_FRAME_RATE}
        onChoose={(rate) => tool.choose({ frameRate: rate === PROJECT_FRAME_RATE ? null : (rate as FrameRateChoice) })}
        wraps
      />
    </div>
    <div class="setting">
      <span class="label">{translate("export.quality")}</span>
      <ChoiceChips
        label={translate("export.quality")}
        options={qualityOptions}
        chosen={choices.quality}
        onChoose={(quality: MobileExportQuality) => tool.choose({ quality })}
      />
    </div>
    {#if tool.offersHevc}
      <div class="setting">
        <span class="label">{translate("export.codec")}</span>
        <ChoiceChips
          label={translate("export.codec")}
          options={codecOptions}
          chosen={choices.codec}
          onChoose={(codec) => tool.choose({ codec })}
        />
      </div>
    {/if}
  {:else if choices.kind === "gif"}
    <div class="setting">
      <span class="label">{translate("export.gifSize")}</span>
      <ChoiceChips
        label={translate("export.gifSize")}
        options={gifSizeOptions}
        chosen={String(choices.gifShorterSide)}
        onChoose={(side) => tool.choose({ gifShorterSide: Number(side) })}
      />
    </div>
    <div class="setting">
      <span class="label">{translate("export.gifFramesPerSecond")}</span>
      <ChoiceChips
        label={translate("export.gifFramesPerSecond")}
        options={gifRateOptions}
        chosen={String(choices.gifFramesPerSecond)}
        onChoose={(rate) => tool.choose({ gifFramesPerSecond: Number(rate) })}
      />
    </div>
    {#if tool.gifIsShortened}
      <p class="hint">{translate("export.gifShortened")}</p>
    {/if}
  {:else if choices.kind === "picture"}
    <div class="setting">
      <span class="label">{translate("export.pictureFormat")}</span>
      <ChoiceChips
        label={translate("export.pictureFormat")}
        options={pictureOptions}
        chosen={choices.pictureFormat}
        onChoose={(pictureFormat: PictureFormat) => tool.choose({ pictureFormat })}
      />
    </div>
  {/if}

  {#if megabytes !== null}
    <p class="hint">{translate("export.estimate", { megabytes: megabytes.toFixed(1) })}</p>
  {/if}
  <button type="button" class="primary" disabled={!canExport} onclick={() => void tool.start()}>
    {translate("export.start")}
  </button>
</div>

<style>
  .choices {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .kinds {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }

  .kind {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4px;
    min-height: 64px;
    border: 1px solid var(--color-border);
    border-radius: 12px;
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  .kind.chosen {
    border-color: var(--color-accent);
    background: var(--color-accent-soft);
    font-weight: var(--font-weight-semibold);
  }

  .kind:disabled {
    opacity: 0.35;
  }

  .kind-name {
    font-size: var(--font-size-label);
  }

  .setting {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .label {
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .hint {
    margin: 0;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .primary {
    min-height: var(--touch-target);
    border: none;
    border-radius: 12px;
    background: var(--color-accent);
    color: var(--color-on-accent);
    font-weight: 600;
  }

  .primary:disabled {
    opacity: 0.35;
  }
</style>

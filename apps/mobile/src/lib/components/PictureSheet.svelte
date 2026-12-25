<!--
  A clip's picture (phase 9n, decision record 0153): its colour (exposure,
  contrast, saturation and temperature first, the rest under *Advanced*), a look
  (`LookTiles.svelte`), its frame (mirror, a quarter turn, crop on the preview,
  reset), the background around it, a chroma key, its blend mode and its
  stabilisation. Each change is one undo step on the clip and the project the
  sheet was opened on (`pictureTool.svelte.ts`); a slider sends its value when
  the finger leaves it.
  *On every clip*, beside the title, gives the other clips of the video what the
  shown part sets.
-->
<script lang="ts">
  import { STABILIZATION_SMOOTHING_RANGE, type BackgroundFillKind, type BlendModeName } from "$desktop/api/types";
  import type { MessageKey } from "$desktop/i18n/messages.en";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import Icon from "./Icon.svelte";
  import LookTiles from "./LookTiles.svelte";
  import Slider from "./Slider.svelte";
  import {
    ADVANCED_COLOR_SLIDERS,
    BASIC_COLOR_SLIDERS,
    BLEND_MODES,
    KEY_COLORS,
    colorSettingsOf,
    hasColorChanges,
    settingOfShown,
    shownValueOf,
    type ColorSlider,
  } from "../editing/pictureSettings";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { BACKGROUND_COLORS } from "../state/formatTool.svelte";
  import type { PictureTab } from "../state/pictureTool.svelte";

  const tool = editorSession.picture;
  const clip = $derived(tool.clip);
  const color = $derived(clip ? colorSettingsOf(clip) : null);

  const tabOptions = $derived(tool.tabs.map((tab) => ({ value: tab, label: translate(`picture.tab.${tab}` as MobileMessageKey) })));
  const UNITS: Partial<Record<ColorSlider["name"], string>> = { contrast: " %", saturation: " %", hue: "°", sharpen: " %", vignette: " %" };
  const SLIDER_LABELS: Record<ColorSlider["name"], MessageKey> = {
    exposure: "inspector.exposure",
    contrast: "inspector.contrast",
    saturation: "inspector.saturation",
    temperature: "inspector.temperature",
    tint: "inspector.tint",
    hue: "inspector.hue",
    highlights: "inspector.highlights",
    shadows: "inspector.shadows",
    sharpen: "inspector.sharpen",
    vignette: "inspector.vignette",
    vignetteSoftness: "inspector.vignetteSoftness",
  };
  const FILL_OPTIONS: Array<{ value: BackgroundFillKind; label: string }> = [
    { value: "none", label: translateDesktopText("compositing.fill.none") },
    { value: "blurredCopy", label: translateDesktopText("compositing.fill.blurredCopy") },
    { value: "color", label: translateDesktopText("compositing.fill.color") },
  ];
  const BLEND_OPTIONS = BLEND_MODES.map((mode) => ({
    value: mode,
    label: translateDesktopText(`compositing.blend.${mode}` as MessageKey),
  }));

  const steadying = $derived(tool.steadying);
  const steadyingPercent = $derived(
    steadying && steadying.totalFrameCount > 0 ? Math.floor((100 * steadying.analysedFrameCount) / steadying.totalFrameCount) : 0,
  );

  let tabs: HTMLElement | undefined = $state();

  /** Another part starts at its top, wherever the one before was scrolled. */
  function chooseTab(tab: PictureTab): void {
    tool.chooseTab(tab);
    tabs?.closest(".sheet")?.querySelector(".content")?.scrollTo(0, 0);
  }

  function commitColor(slider: ColorSlider, shown: number): void {
    void tool.setColor({ [slider.name]: settingOfShown(slider, shown) });
  }
</script>

{#snippet colorSlider(slider: ColorSlider)}
  {#if color}
    <Slider
      label={translateDesktopText(SLIDER_LABELS[slider.name])}
      value={shownValueOf(slider, color)}
      minimum={slider.minimum}
      maximum={slider.maximum}
      step={slider.step}
      neutral={slider.name === "contrast" || slider.name === "saturation" ? 100 : 0}
      unit={UNITS[slider.name] ?? ""}
      showsLive
      onCommit={(shown) => commitColor(slider, shown)}
    />
  {/if}
{/snippet}

<BottomSheet title={translate("picture.title")} onClose={() => tool.close()} grows={tool.tab === "look"}>
  {#snippet heading()}
    <div class="heading">
      <h2>{translate("picture.title")}</h2>
      {#if tool.copiedSetting}
        <button class="everywhere" type="button" onclick={() => void tool.copyToOtherClips()}>
          {translate("picture.onEveryClip")}
        </button>
      {/if}
    </div>
  {/snippet}

  {#snippet pinned()}
    <div class="tabs" bind:this={tabs}>
      <ChoiceChips label={translate("picture.tabs")} options={tabOptions} chosen={tool.tab} onChoose={chooseTab} asTabs />
    </div>
  {/snippet}

  {#if clip && tool.tab === "look"}
    <LookTiles {clip} />
  {:else if clip && color}
    <div class="picture">
      {#if tool.tab === "color"}
        {#each BASIC_COLOR_SLIDERS as slider (slider.name)}
          {@render colorSlider(slider)}
        {/each}
        <button class="secondary" type="button" aria-expanded={tool.showsAdvanced} onclick={() => tool.toggleAdvanced()}>
          <Icon name={tool.showsAdvanced ? "chevronDown" : "chevronRight"} size={18} />
          {translate("picture.advanced")}
        </button>
        {#if tool.showsAdvanced}
          {#each ADVANCED_COLOR_SLIDERS as slider (slider.name)}
            {@render colorSlider(slider)}
          {/each}
          {#if color.vignette > 0}
            {@render colorSlider({ name: "vignetteSoftness", minimum: 0, maximum: 100, step: 1, shownPerUnit: 100 })}
          {/if}
        {/if}
        {#if hasColorChanges(clip) || clip.colorLut}
          <button class="delete" type="button" onclick={() => void tool.resetColor()}>
            <Icon name="undo" size={18} />
            {translate("picture.resetColor")}
          </button>
        {/if}
      {:else if tool.tab === "frame"}
        <div class="actions">
          <button class="secondary" type="button" aria-pressed={clip.isFlippedHorizontally} onclick={() => void tool.mirror("horizontally")}>
            <Icon name="flipHorizontal" size={18} />
            {translateDesktopText("inspector.flipHorizontally")}
          </button>
          <button class="secondary" type="button" aria-pressed={clip.isFlippedVertically} onclick={() => void tool.mirror("vertically")}>
            <Icon name="flipVertical" size={18} />
            {translateDesktopText("inspector.flipVertically")}
          </button>
          <button class="secondary" type="button" onclick={() => void tool.turnQuarter()}>
            <Icon name="rotate" size={18} />
            {translate("picture.turn")}
          </button>
          <button class="secondary" type="button" onclick={() => tool.startCropping()}>
            <Icon name="frame" size={18} />
            {translate("picture.crop")}
          </button>
          <button class="delete" type="button" onclick={() => void tool.resetFrame()}>
            <Icon name="undo" size={18} />
            {translate("picture.resetFrame")}
          </button>
        </div>
        <p class="hint">{translate("picture.frameHint")}</p>
      {:else if tool.tab === "background"}
        <ChoiceChips
          label={translateDesktopText("compositing.fill")}
          options={FILL_OPTIONS}
          chosen={clip.backgroundFill?.kind ?? "none"}
          onChoose={(kind: BackgroundFillKind) => void tool.setBackground({ kind })}
        />
        {#if clip.backgroundFill?.kind === "blurredCopy"}
          <Slider
            label={translateDesktopText("compositing.fillBlur")}
            value={Math.round((clip.backgroundFill.blurStrength ?? 0.5) * 100)}
            minimum={0}
            maximum={100}
            step={1}
            unit=" %"
            showsLive
            onCommit={(percent) => void tool.setBackground({ blurStrength: percent / 100 })}
          />
        {:else if clip.backgroundFill?.kind === "color"}
          <div class="swatches" role="radiogroup" aria-label={translateDesktopText("compositing.fillColor")}>
            {#each BACKGROUND_COLORS as swatch (swatch)}
              <button
                type="button"
                role="radio"
                class="swatch"
                class:chosen={clip.backgroundFill.color?.toUpperCase() === swatch.toUpperCase()}
                aria-checked={clip.backgroundFill.color?.toUpperCase() === swatch.toUpperCase()}
                aria-label={translate("format.backgroundNamed", { color: swatch })}
                style:background={swatch}
                onclick={() => void tool.setBackground({ color: swatch })}
              ></button>
            {/each}
          </div>
        {/if}
        <p class="hint">{translateDesktopText("compositing.fillHint")}</p>
      {:else if tool.tab === "key"}
        <div class="actions">
          {#each KEY_COLORS as keyColor, index (keyColor)}
            <button
              class="secondary"
              type="button"
              aria-pressed={clip.chromaKey?.keyColor.toUpperCase() === keyColor}
              onclick={() => void tool.setKeyColor(keyColor)}
            >
              <span class="dot" style:background={keyColor}></span>
              {translate(index === 0 ? "picture.keyGreen" : "picture.keyBlue")}
            </button>
          {/each}
          <button class="secondary" type="button" onclick={() => tool.startPickingKeyColor()}>
            <Icon name="pipette" size={18} />
            {translate("picture.keyPick")}
          </button>
        </div>
        {#if clip.chromaKey}
          <p class="file">
            <span class="dot" style:background={clip.chromaKey.keyColor}></span>
            {translateDesktopText("chromaKey.color")} {clip.chromaKey.keyColor}
          </p>
          <Slider
            label={translateDesktopText("chromaKey.similarity")}
            value={Math.round(clip.chromaKey.similarity * 100)}
            minimum={0}
            maximum={100}
            step={1}
            unit=" %"
            showsLive
            onCommit={(percent) => void tool.setKey({ similarity: percent / 100 })}
          />
          <Slider
            label={translateDesktopText("chromaKey.softness")}
            value={Math.round(clip.chromaKey.softness * 100)}
            minimum={0}
            maximum={100}
            step={1}
            unit=" %"
            showsLive
            onCommit={(percent) => void tool.setKey({ softness: percent / 100 })}
          />
          <Slider
            label={translateDesktopText("chromaKey.spill")}
            value={Math.round(clip.chromaKey.spillSuppression * 100)}
            minimum={0}
            maximum={100}
            step={1}
            unit=" %"
            showsLive
            onCommit={(percent) => void tool.setKey({ spillSuppression: percent / 100 })}
          />
          <button class="delete" type="button" onclick={() => void tool.removeKey()}>
            <Icon name="trash" size={18} />
            {translateDesktopText("chromaKey.remove")}
          </button>
          <p class="hint">{translateDesktopText("chromaKey.tuneHint")}</p>
        {:else}
          <p class="hint">{translateDesktopText("chromaKey.hint")}</p>
        {/if}
      {:else if tool.tab === "blend"}
        <ChoiceChips
          label={translateDesktopText("compositing.blendMode")}
          options={BLEND_OPTIONS}
          chosen={clip.blendMode}
          onChoose={(mode: BlendModeName) => void tool.setBlendMode(mode)}
          wraps
        />
        <p class="hint">{translate("picture.blendHint")}</p>
      {:else if tool.tab === "steady"}
        {#if clip.kind !== "video"}
          <p class="hint">{translateDesktopText("error.stabilizationClipUnsuitable")}</p>
        {:else if steadying}
          <p role="status">{translateDesktopText("stabilize.analysing", { percent: steadyingPercent })}</p>
          <progress max="100" value={steadyingPercent}></progress>
          {#if steadying.clipId === clip.id}
            <button class="secondary" type="button" onclick={() => void tool.stopSteadying()}>
              <Icon name="close" size={18} />
              {translateDesktopText("stabilize.stop")}
            </button>
          {:else}
            <p class="hint">{translateDesktopText("stabilize.busy")}</p>
          {/if}
        {:else if clip.stabilization}
          {@const stabilization = clip.stabilization}
          <p class="file">
            <Icon name="check" size={18} />
            {translateDesktopText("stabilize.enlarged", { percent: Math.round((stabilization.zoomFactor - 1) * 100) })}
          </p>
          {#if !stabilization.coversClip}
            <p class="hint warning">{translateDesktopText("stabilize.notCovered")}</p>
          {/if}
          {#if stabilization.unmeasuredRanges.length > 0}
            <p class="hint">{translateDesktopText("stabilize.unmeasured", { count: stabilization.unmeasuredRanges.length })}</p>
          {/if}
          <Slider
            label={translateDesktopText("stabilize.smoothing")}
            value={stabilization.smoothingInSeconds}
            minimum={STABILIZATION_SMOOTHING_RANGE.minimum}
            maximum={3}
            step={0.1}
            unit=" s"
            showsLive
            onCommit={(seconds) => void tool.setSmoothing(seconds)}
          />
          <div class="actions">
            <button class="secondary" type="button" onclick={() => void tool.setSteadyEnabled(!stabilization.isEnabled)}>
              {translateDesktopText(stabilization.isEnabled ? "stabilize.turnOff" : "stabilize.turnOn")}
            </button>
            <button class="secondary" type="button" onclick={() => void tool.steady()}>
              {translateDesktopText("stabilize.analyseAgain")}
            </button>
            <button class="delete" type="button" onclick={() => void tool.removeSteady()}>
              <Icon name="trash" size={18} />
              {translateDesktopText("stabilize.remove")}
            </button>
          </div>
        {:else}
          <button class="primary" type="button" onclick={() => void tool.steady()}>
            {translateDesktopText("stabilize.start")}
          </button>
          <p class="hint">{translate("picture.steadyHint")}</p>
        {/if}
      {/if}
    </div>
  {/if}
</BottomSheet>

<style>
  .heading {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-width: 0;
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-semibold);
  }

  .everywhere {
    min-height: var(--touch-target-small);
    overflow: hidden;
    padding: 0 10px;
    border: none;
    background: none;
    color: var(--color-text-secondary);
    font: inherit;
    font-size: var(--font-size-label);
    font-weight: var(--font-weight-medium);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .everywhere:active {
    color: var(--color-text);
  }

  .tabs {
    padding: 0 20px 4px;
  }

  .picture {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .hint {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .warning {
    color: var(--color-warning);
  }

  .file {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .dot {
    display: inline-block;
    width: 16px;
    height: 16px;
    border: 1px solid var(--color-border);
    border-radius: 50%;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .swatch {
    width: var(--touch-target-small);
    height: var(--touch-target-small);
    border: 2px solid var(--color-border);
    border-radius: 50%;
  }

  .swatch.chosen {
    border-color: var(--color-bg-raised);
    box-shadow: 0 0 0 2px var(--color-chosen);
  }

  progress {
    width: 100%;
  }

  .primary,
  .secondary,
  .delete {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: var(--touch-target-small);
    padding: 0 16px;
    border-radius: var(--control-radius);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .primary {
    border: none;
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .secondary {
    border: none;
    background: var(--color-bg-active);
    color: var(--color-text);
  }

  .secondary:disabled {
    opacity: 0.4;
  }

  .secondary[aria-pressed="true"] {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
  }

  .delete {
    border: none;
    background: transparent;
    color: var(--color-danger);
  }
</style>

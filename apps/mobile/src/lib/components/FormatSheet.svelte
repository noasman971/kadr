<!--
  The project's format (phase 9p, decision record 0152): its shape (9:16,
  16:9, 1:1, 4:5, the shorter side kept), its background colour and its frame
  rate. Each choice is one undo step for the project the sheet was opened on
  (`formatTool.svelte.ts`).
-->
<script lang="ts">
  import type { FrameRateChoice } from "$desktop/api/types";
  import type { ProjectShape } from "$desktop/components/editor/projectShapes";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import { formatNumber, translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { BACKGROUND_COLORS, MOBILE_FRAME_RATES, MOBILE_SHAPES } from "../state/formatTool.svelte";

  const tool = editorSession.format;
  const view = $derived(tool.view);

  const SHAPE_NAMES: Record<ProjectShape, string> = {
    vertical: "9:16",
    landscape: "16:9",
    square: "1:1",
    portrait: "4:5",
    classic: "4:3",
    cinema: "21:9",
  };
  const shapeOptions = MOBILE_SHAPES.map((shape) => ({ value: shape, label: SHAPE_NAMES[shape] }));
  const frameRateOptions = MOBILE_FRAME_RATES.map((rate) => ({
    value: rate,
    label: translate("format.framesPerSecond", { value: formatNumber(Number(rate), 3) }),
  }));

  const videoFrameRate = $derived(
    view ? Math.round((view.settings.frameRateNumerator / view.settings.frameRateDenominator) * 1000) / 1000 : 0,
  );
</script>

<BottomSheet title={translate("format.title")} onClose={() => tool.close()}>
  {#if view}
    <div class="format">
      {#if view.adoptsFirstVideoFormat}
        <p class="hint">{translate("format.automatic")}</p>
      {/if}

      <div class="setting">
        <span class="label">{translate("format.shape")}</span>
        <ChoiceChips
          label={translate("format.shape")}
          options={shapeOptions}
          chosen={tool.shape}
          onChoose={(shape) => tool.chooseShape(shape)}
        />
        <span class="hint">
          {translate(tool.shape && MOBILE_SHAPES.includes(tool.shape) ? "format.size" : "format.ownSize", {
            width: view.settings.canvasWidth,
            height: view.settings.canvasHeight,
          })}
        </span>
      </div>

      <div class="setting">
        <span class="label">{translate("format.background")}</span>
        <div class="swatches" role="radiogroup" aria-label={translate("format.background")}>
          {#each BACKGROUND_COLORS as color (color)}
            <button
              type="button"
              role="radio"
              class="swatch"
              class:chosen={tool.backgroundColor === color}
              aria-checked={tool.backgroundColor === color}
              aria-label={translate("format.backgroundNamed", { color })}
              style:background={color}
              onclick={() => tool.chooseBackground(color)}
            ></button>
          {/each}
        </div>
        <span class="hint">{translate("format.backgroundHint")}</span>
      </div>

      <div class="setting">
        <span class="label">{translate("format.frameRate")}</span>
        <ChoiceChips
          label={translate("format.frameRate")}
          options={frameRateOptions}
          chosen={tool.frameRate}
          onChoose={(rate: FrameRateChoice) => tool.chooseFrameRate(rate)}
          wraps
        />
        {#if tool.frameRate === null}
          <span class="hint">{translate("format.videoFrameRate", { value: formatNumber(videoFrameRate, 3) })}</span>
        {/if}
      </div>
    </div>
  {/if}
</BottomSheet>

<style>
  .format {
    display: flex;
    flex-direction: column;
    gap: 16px;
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
</style>

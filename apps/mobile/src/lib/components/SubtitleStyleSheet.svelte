<!--
  The style of the selected cue's subtitle track (phase 9q, decision record
  0143): its size, colour, bold, what is behind the letters, top or bottom,
  and capitals. Shared by every cue of the track. Each change is one undo step,
  sent for the track and the project the sheet was opened on
  (`subtitleTools.svelte.ts`); the size is sent when the finger leaves the
  slider.
-->
<script lang="ts">
  import type { SubtitleBackdrop, SubtitlePlacement } from "$desktop/api/types";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import Slider from "./Slider.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { TITLE_COLORS } from "../state/titleTool.svelte";
  import {
    LARGEST_SUBTITLE_SIZE_FRACTION,
    SMALLEST_SUBTITLE_SIZE_FRACTION,
    hasTextColor,
  } from "../state/subtitleTools.svelte";

  const tools = editorSession.subtitleTools;
  const style = $derived(tools.styleTrack?.subtitleStyle ?? null);
  const canvasHeight = $derived(editorSession.view?.settings.canvasHeight ?? 1080);

  const backdropOptions: Array<{ value: SubtitleBackdrop; label: string }> = [
    { value: "none", label: translateDesktopText("subtitles.backdrop.none") },
    { value: "outline", label: translateDesktopText("subtitles.backdrop.outline") },
    { value: "box", label: translateDesktopText("subtitles.backdrop.box") },
  ];
  const placementOptions: Array<{ value: SubtitlePlacement; label: string }> = [
    { value: "bottom", label: translateDesktopText("subtitles.placement.bottom") },
    { value: "top", label: translateDesktopText("subtitles.placement.top") },
  ];

  const smallest = $derived(Math.round(canvasHeight * SMALLEST_SUBTITLE_SIZE_FRACTION));
  const largest = $derived(
    Math.max(Math.round(canvasHeight * LARGEST_SUBTITLE_SIZE_FRACTION), Math.round(style?.fontSize ?? 0)),
  );
</script>

<BottomSheet title={translateDesktopText("subtitles.style")} onClose={() => tools.closeStyle()}>
  {#if style}
    <div class="style">
      <p class="hint">{translateDesktopText("subtitles.styleHint")}</p>

      <Slider
        label={translate("title.size")}
        value={Math.round(style.fontSize)}
        minimum={smallest}
        maximum={largest}
        step={1}
        showsLive
        onCommit={(pixels) => void tools.setFontSize(pixels)}
      />

      <div class="setting">
        <span class="label">{translate("title.color")}</span>
        <div class="swatches" role="radiogroup" aria-label={translate("title.color")}>
          {#each TITLE_COLORS as color (color)}
            <button
              type="button"
              role="radio"
              class="swatch"
              class:chosen={hasTextColor(style, color)}
              aria-checked={hasTextColor(style, color)}
              aria-label={translate("title.colorNamed", { color })}
              style:background={color}
              onclick={() => void tools.setTextColor(color)}
            ></button>
          {/each}
        </div>
      </div>

      <div class="setting">
        <span class="label">{translateDesktopText("subtitles.backdrop")}</span>
        <ChoiceChips
          label={translateDesktopText("subtitles.backdrop")}
          options={backdropOptions}
          chosen={style.backdrop}
          onChoose={(backdrop) => void tools.setBackdrop(backdrop)}
        />
      </div>

      <div class="setting">
        <span class="label">{translateDesktopText("subtitles.placement")}</span>
        <ChoiceChips
          label={translateDesktopText("subtitles.placement")}
          options={placementOptions}
          chosen={style.placement}
          onChoose={(placement) => void tools.setPlacement(placement)}
        />
      </div>

      <label class="switch">
        <span>{translateDesktopText("subtitles.bold")}</span>
        <input
          type="checkbox"
          role="switch"
          checked={style.isBold}
          onchange={(event) => void tools.setBold(event.currentTarget.checked)}
        />
      </label>

      <label class="switch">
        <span>{translate("subtitles.uppercase")}</span>
        <input
          type="checkbox"
          role="switch"
          checked={style.letterCase === "uppercase"}
          onchange={(event) => void tools.setUppercase(event.currentTarget.checked)}
        />
      </label>
    </div>
  {/if}
</BottomSheet>

<style>
  .style {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .setting {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .label,
  .hint {
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .hint {
    margin: 0;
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

  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: var(--touch-target);
  }
</style>

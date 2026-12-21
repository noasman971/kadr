<!--
  The selected title's look (phase 9l, decision record 0150): Kadr's
  built-in looks (the computer's, `built_in_title_style_presets`), then its
  colour, size and bold. Each change is one undo step, sent for the title and
  the project the sheet was opened on (`titleTool.svelte.ts`); the size is
  sent when the finger leaves the slider.
-->
<script lang="ts">
  import type { MessageKey } from "$desktop/i18n/messages.en";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { LARGEST_TITLE_SIZE_FRACTION, SMALLEST_TITLE_SIZE_FRACTION, TITLE_COLORS } from "../state/titleTool.svelte";

  const tool = editorSession.title;
  const text = $derived(tool.title?.text ?? null);
  const canvasHeight = $derived(editorSession.view?.settings.canvasHeight ?? 1080);

  /** Kadr's built-in looks, in the computer's order (`kadr_core::text_style`). */
  const LOOKS = ["soft_shadow", "bold_outline", "caption_box", "highlight", "neon", "cinematic", "pop"];
  const lookOptions = LOOKS.map((name) => ({
    value: name,
    label: translateDesktopText(`titleStyle.preset.${name}` as MessageKey),
  }));

  /** The size shown while a finger moves the slider, before it is sent. */
  let movingSize = $state<number | null>(null);
  const sizeShown = $derived(movingSize ?? Math.round(text?.fontSize ?? 0));
  const smallest = $derived(Math.round(canvasHeight * SMALLEST_TITLE_SIZE_FRACTION));
  const largest = $derived(Math.max(Math.round(canvasHeight * LARGEST_TITLE_SIZE_FRACTION), Math.round(text?.fontSize ?? 0)));

  function isChosenColor(color: string): boolean {
    return text?.color.slice(0, 7).toUpperCase() === color.toUpperCase();
  }

  function commitSize(pixels: number): void {
    movingSize = null;
    void tool.setFontSize(pixels);
  }
</script>

<BottomSheet title={translate("title.style")} onClose={() => tool.close()}>
  {#if text}
    <div class="style">
      <div class="setting">
        <span class="label">{translate("title.looks")}</span>
        <ChoiceChips
          label={translate("title.looks")}
          options={lookOptions}
          chosen={null}
          onChoose={(name) => void tool.applyLook(name)}
          wraps
        />
      </div>

      <div class="setting">
        <span class="label">{translate("title.color")}</span>
        <div class="swatches" role="radiogroup" aria-label={translate("title.color")}>
          {#each TITLE_COLORS as color (color)}
            <button
              type="button"
              role="radio"
              class="swatch"
              class:chosen={isChosenColor(color)}
              aria-checked={isChosenColor(color)}
              aria-label={translate("title.colorNamed", { color })}
              style:background={color}
              onclick={() => void tool.setColor(color)}
            ></button>
          {/each}
        </div>
      </div>

      <label class="setting">
        <span class="label">{translate("title.size")} <span class="value">{sizeShown}</span></span>
        <input
          type="range"
          min={smallest}
          max={largest}
          step="1"
          value={sizeShown}
          oninput={(event) => (movingSize = Number(event.currentTarget.value))}
          onchange={(event) => commitSize(Number(event.currentTarget.value))}
        />
      </label>

      <label class="switch">
        <span>{translate("title.bold")}</span>
        <input
          type="checkbox"
          role="switch"
          checked={text.isBold}
          onchange={(event) => void tool.setBold(event.currentTarget.checked)}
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

  .label {
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .value {
    color: var(--color-text);
    font-variant-numeric: tabular-nums;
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
    border-color: var(--color-accent);
    box-shadow: 0 0 0 2px var(--color-accent);
  }

  input[type="range"] {
    width: 100%;
    min-height: var(--touch-target-small);
    accent-color: var(--color-accent);
  }

  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: var(--touch-target);
  }

  .switch input {
    width: 44px;
    height: 26px;
    accent-color: var(--color-accent);
  }
</style>

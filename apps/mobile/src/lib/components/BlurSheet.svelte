<!--
  A clip's blurs (phase 9j, decision record 0140): for each one, whether it
  hides the face here, the moments its tracker was unsure of (and a button to
  go to the next one), *Correct here*, its look, strength and shape, and
  *Delete*; then *New blur*. Every change is one undo step, sent for the clip
  and the project the tool was opened on (`blurTool.svelte.ts`).
-->
<script lang="ts">
  import type { BlurShapeChoice, BlurStyleChoice, TrackedBlurView } from "$desktop/api/types";

  import BottomSheet from "./BottomSheet.svelte";
  import Icon from "./Icon.svelte";
  import { translate } from "../i18n/translate";
  import { strengthLimitsOf } from "../state/blurTool.svelte";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.blur;

  const STYLES: Array<{ value: BlurStyleChoice; label: "blur.style.blur" | "blur.style.pixels" | "blur.style.mask" }> = [
    { value: "blur", label: "blur.style.blur" },
    { value: "pixels", label: "blur.style.pixels" },
    { value: "mask", label: "blur.style.mask" },
  ];
  const SHAPES: Array<{ value: BlurShapeChoice; label: "blur.shape.ellipse" | "blur.shape.rectangle" }> = [
    { value: "ellipse", label: "blur.shape.ellipse" },
    { value: "rectangle", label: "blur.shape.rectangle" },
  ];
  /** The slider goes this far, or to the blur's own strength when it is stronger (set on the computer). */
  const SLIDER_MAXIMUM = 150;

  /** The strength shown while a finger moves the slider, before it is sent. */
  let movingStrength = $state<{ effectId: number; value: number } | null>(null);

  function strengthShown(blur: TrackedBlurView): number {
    return movingStrength?.effectId === blur.effectId ? movingStrength.value : blur.settings.strength;
  }

  function sliderMaximum(blur: TrackedBlurView): number {
    return Math.min(Math.max(SLIDER_MAXIMUM, blur.settings.strength), strengthLimitsOf(blur.settings.style).maximum);
  }

  function commitStrength(blur: TrackedBlurView, value: number): void {
    movingStrength = null;
    void tool.setStrength(blur, value);
  }
</script>

<BottomSheet title={translate("blur.title")} onClose={() => tool.close()}>
  <div class="blurs">
    {#each tool.blurs as blur, index (blur.effectId)}
      {@const toCheck = blur.isEnabled ? blur.unsureRanges.length : 0}
      <section class="blur" aria-label={translate("blur.number", { number: index + 1 })}>
        <header>
          <h3>{translate("blur.number", { number: index + 1 })}</h3>
          <label class="switch">
            <span>{translate("blur.enabled")}</span>
            <input
              type="checkbox"
              role="switch"
              checked={blur.isEnabled}
              onchange={(event) => void tool.setEnabled(blur.effectId, event.currentTarget.checked)}
            />
          </label>
        </header>

        <p class="status" class:to-check={toCheck > 0}>
          <Icon name={toCheck > 0 ? "alert" : "circleCheck"} size={18} />
          {toCheck === 0
            ? translate("blur.nothingToCheck")
            : toCheck === 1
              ? translate("blur.oneToCheck")
              : translate("blur.toCheck", { count: toCheck })}
        </p>

        <div class="actions">
          {#if toCheck > 0}
            <button class="secondary" type="button" onclick={() => tool.lookAtNextMomentToCheck()}>
              {translate("blur.nextToCheck")}
            </button>
          {/if}
          <button class="secondary" type="button" disabled={!blur.isEnabled} onclick={() => void tool.startDrawing(blur.effectId)}>
            {translate("blur.correctHere")}
          </button>
        </div>

        <div class="setting">
          <span class="label">{translate("blur.style")}</span>
          <div class="choices" role="radiogroup" aria-label={translate("blur.style")}>
            {#each STYLES as style (style.value)}
              <button
                type="button"
                role="radio"
                aria-checked={blur.settings.style === style.value}
                class:chosen={blur.settings.style === style.value}
                onclick={() => void tool.setStyle(blur, style.value)}
              >
                {translate(style.label)}
              </button>
            {/each}
          </div>
        </div>

        <label class="setting">
          <span class="label">{translate("blur.strength")} <span class="value">{strengthShown(blur)}</span></span>
          <input
            type="range"
            min={strengthLimitsOf(blur.settings.style).minimum}
            max={sliderMaximum(blur)}
            step="1"
            value={strengthShown(blur)}
            oninput={(event) => (movingStrength = { effectId: blur.effectId, value: Number(event.currentTarget.value) })}
            onchange={(event) => commitStrength(blur, Number(event.currentTarget.value))}
          />
        </label>

        <div class="setting">
          <span class="label">{translate("blur.shape")}</span>
          <div class="choices" role="radiogroup" aria-label={translate("blur.shape")}>
            {#each SHAPES as shape (shape.value)}
              <button
                type="button"
                role="radio"
                aria-checked={blur.settings.shape === shape.value}
                class:chosen={blur.settings.shape === shape.value}
                onclick={() => void tool.setShape(blur, shape.value)}
              >
                {translate(shape.label)}
              </button>
            {/each}
          </div>
        </div>

        <button class="delete" type="button" onclick={() => void tool.remove(blur.effectId)}>
          <Icon name="trash" size={18} />
          {translate("blur.delete")}
        </button>
      </section>
    {/each}

    <button class="primary" type="button" onclick={() => void tool.startDrawing(null)}>
      <Icon name="plus" size={20} />
      {translate("blur.new")}
    </button>
  </div>
</BottomSheet>

<style>
  .blurs {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .blur {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-bottom: 16px;
    border-bottom: 1px solid var(--color-border);
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  h3 {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-semibold);
  }

  .switch {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: var(--touch-target);
  }

  .switch input {
    width: 44px;
    height: 26px;
    accent-color: var(--color-accent);
  }

  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .status.to-check {
    color: var(--color-warning);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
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

  input[type="range"] {
    width: 100%;
    min-height: var(--touch-target-small);
    accent-color: var(--color-accent);
  }

  .choices {
    display: flex;
    gap: 6px;
  }

  .choices button {
    flex: 1 1 0;
    min-height: var(--touch-target-small);
    border: 1px solid var(--color-border);
    border-radius: 12px;
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  .choices button.chosen {
    border-color: var(--color-accent);
    background: var(--color-accent-soft);
    font-weight: var(--font-weight-semibold);
  }

  .secondary,
  .primary,
  .delete {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: var(--touch-target-small);
    padding: 0 16px;
    border-radius: 22px;
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .secondary {
    border: 1px solid var(--color-border-strong);
    background: transparent;
    color: var(--color-text);
  }

  .secondary:disabled {
    opacity: 0.4;
  }

  .primary {
    min-height: var(--touch-target);
    border: none;
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .delete {
    align-self: flex-start;
    border: none;
    background: transparent;
    color: var(--color-danger);
    padding: 0 4px;
  }
</style>

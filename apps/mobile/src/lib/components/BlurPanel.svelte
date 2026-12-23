<!--
  The blur tool's panel in place of the tools (phase 9j, decision record
  0140), so that the timeline stays within reach to find the frame where the
  face shows best. While a box is drawn: what to do, the new blur's shape,
  *Cancel*, *Only this frame* (a correction) and *Follow*. While it is
  followed: the progress and *Stop*.
-->
<script lang="ts">
  import type { BlurShapeChoice } from "$desktop/api/types";

  import { onMount } from "svelte";

  import { translate } from "../i18n/translate";
  import { addBackStep } from "../state/backSteps";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.blur;

  onMount(() => addBackStep(() => (tool.state.phase === "tracking" ? void tool.stop() : tool.cancelDrawing())));

  const SHAPES: Array<{ value: BlurShapeChoice; label: "blur.shape.ellipse" | "blur.shape.rectangle" }> = [
    { value: "ellipse", label: "blur.shape.ellipse" },
    { value: "rectangle", label: "blur.shape.rectangle" },
  ];

  const correctedEffectId = $derived(tool.state.phase === "drawing" || tool.state.phase === "tracking" ? tool.state.correctedEffectId : null);

  /** Whether the playhead is on the clip: its overlay may not have come yet. */
  const isPlayheadOnClip = $derived.by(() => {
    const clip = tool.clip;
    const playhead = editorSession.playheadTicks;
    return clip !== null && playhead >= clip.startTicks && playhead < clip.startTicks + clip.durationTicks;
  });

  const hint = $derived.by(() => {
    if (!isPlayheadOnClip) {
      return translate("blur.notOnClip");
    }
    if (tool.region && !tool.isReadyToFollow) {
      return translate("blur.tooSmall");
    }
    if (correctedEffectId !== null) {
      return translate("blur.correctHint");
    }
    return tool.region ? translate("blur.adjustHint") : translate("blur.drawHint");
  });

  const progress = $derived(
    tool.state.phase === "tracking" && tool.state.totalFrameCount > 0
      ? { analysed: tool.state.analysedFrameCount, total: tool.state.totalFrameCount }
      : null,
  );
</script>

<section class="panel" aria-label={translate("blur.title")}>
  {#if tool.state.phase === "tracking"}
    <p class="hint" role="status">{translate("blur.tracking")}</p>
    <progress max={progress?.total ?? 1} value={progress?.analysed ?? 0}></progress>
    {#if progress}
      <p class="count">{translate("blur.progress", { analysed: progress.analysed, total: progress.total })}</p>
    {/if}
    <div class="buttons">
      <button class="secondary" type="button" onclick={() => void tool.stop()}>{translate("blur.stop")}</button>
    </div>
  {:else}
    <p class="hint">{hint}</p>
    {#if correctedEffectId === null}
      <div class="choices" role="radiogroup" aria-label={translate("blur.shape")}>
        {#each SHAPES as shape (shape.value)}
          <button
            type="button"
            role="radio"
            aria-checked={tool.shape === shape.value}
            class:chosen={tool.shape === shape.value}
            onclick={() => (tool.shape = shape.value)}
          >
            {translate(shape.label)}
          </button>
        {/each}
      </div>
    {/if}
    <div class="buttons">
      <button class="secondary" type="button" onclick={() => tool.cancelDrawing()}>{translate("blur.cancel")}</button>
      {#if correctedEffectId !== null}
        <button class="secondary" type="button" disabled={!tool.isReadyToFollow} onclick={() => void tool.placeHere()}>
          {translate("blur.placeHere")}
        </button>
      {/if}
      <button class="primary" type="button" disabled={!tool.isReadyToFollow} onclick={() => void tool.follow()}>
        {correctedEffectId === null ? translate("blur.follow") : translate("blur.followAgain")}
      </button>
    </div>
  {/if}
</section>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px 16px calc(12px + var(--safe-bottom));
    background: var(--color-bg-raised);
    border-radius: var(--sheet-radius) var(--sheet-radius) 0 0;
  }

  .hint,
  .count {
    margin: 0;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
    text-align: center;
  }

  /* Two lines whatever the hint says: a panel changing height would resize the
     preview under the finger drawing the box. */
  .hint {
    min-height: calc(2 * 1.35em);
    line-height: 1.35;
  }

  progress {
    width: 100%;
    height: 8px;
  }

  .choices {
    display: flex;
    gap: 8px;
  }

  .choices button {
    flex: 1 1 0;
    min-height: var(--touch-target-small);
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  .choices button.chosen {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
    font-weight: var(--font-weight-semibold);
  }

  .buttons {
    display: flex;
    gap: 8px;
  }

  .secondary,
  .primary {
    flex: 1 1 0;
    min-height: var(--touch-target);
    padding: 0 12px;
    border-radius: var(--control-radius);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .secondary {
    border: none;
    background: var(--color-bg-active);
    color: var(--color-text);
  }

  .primary {
    border: none;
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .secondary:disabled,
  .primary:disabled {
    opacity: 0.4;
  }
</style>

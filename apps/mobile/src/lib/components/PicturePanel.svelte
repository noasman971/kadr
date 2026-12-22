<!--
  The picture tool's panel in place of the tools (phase 9n, decision record
  0153), while the preview crops the picture or picks the chroma key's
  colour: what to do there, and the way back to the sheet. The timeline stays
  within reach, to find the frame to work on.
-->
<script lang="ts">
  import { onMount } from "svelte";

  import { translate } from "../i18n/translate";
  import { addBackStep } from "../state/backSteps";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.picture;

  onMount(() => addBackStep(() => (tool.phase === "cropping" ? tool.finishCropping() : tool.cancelPickingKeyColor())));
</script>

<section class="panel" aria-label={translate("picture.title")}>
  {#if tool.phase === "cropping"}
    <p class="hint">{tool.overlay ? translate("picture.cropHint") : translate("picture.notOnClip")}</p>
    <div class="buttons">
      <button class="primary" type="button" onclick={() => tool.finishCropping()}>{translate("picture.cropDone")}</button>
    </div>
  {:else}
    <p class="hint">{tool.overlay ? translate("picture.keyPickHint") : translate("picture.notOnClip")}</p>
    <div class="buttons">
      <button class="secondary" type="button" onclick={() => tool.cancelPickingKeyColor()}>{translate("picture.keyPickCancel")}</button>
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

  .hint {
    margin: 0;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
    text-align: center;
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
</style>

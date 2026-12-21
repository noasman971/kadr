<!--
  The picture tool's panel in place of the tools (phase 9n, decision record
  0153), while the preview crops the picture or picks the chroma key's
  colour: what to do there, and the way back to the sheet. The timeline stays
  within reach, to find the frame to work on.
-->
<script lang="ts">
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.picture;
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
    padding: 8px 16px calc(8px + var(--safe-bottom));
    background: var(--color-bg-raised);
    border-top: 1px solid var(--color-border);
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
    justify-content: flex-end;
  }

  .secondary,
  .primary {
    min-height: var(--touch-target);
    padding: 0 18px;
    border-radius: 24px;
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .secondary {
    border: 1px solid var(--color-border-strong);
    background: transparent;
    color: var(--color-text);
  }

  .primary {
    border: none;
    background: var(--color-accent);
    color: var(--color-on-accent);
  }
</style>

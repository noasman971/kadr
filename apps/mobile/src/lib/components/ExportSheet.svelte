<!--
  The export's progress and result: an MP4 of the project in the app's exports'
  folder (decision record 0047). Cancelling stops it; the previous file, if
  any, is untouched.
-->
<script lang="ts">
  import BottomSheet from "./BottomSheet.svelte";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const state = $derived(editorSession.exportState);

  function close(): void {
    if (state.phase === "running") {
      void editorSession.cancelExport();
    } else {
      editorSession.dismissExport();
    }
  }
</script>

<BottomSheet title={translate("export.title")} onClose={close}>
  <div class="body">
    {#if state.phase === "running"}
      <p role="status">{translate("export.running", { percent: Math.floor(state.fraction * 100) })}</p>
      <progress max="1" value={state.fraction}></progress>
      <button type="button" class="secondary" onclick={() => editorSession.cancelExport()}>{translate("export.cancel")}</button>
    {:else if state.phase === "finished"}
      <p role="status">{translate("export.finished", { seconds: state.elapsedSeconds.toFixed(1) })}</p>
      <p class="detail">{translate("export.where", { path: state.filePath })}</p>
      <p class="detail">
        {translate("export.size", { megabytes: (state.fileSizeInBytes / 1_000_000).toFixed(1), encoder: state.encoderName })}
      </p>
      <button type="button" class="primary" onclick={() => editorSession.dismissExport()}>{translate("export.close")}</button>
    {:else if state.phase === "failed"}
      <p role="alert">{translate("export.failed")}</p>
      <p class="detail">{state.details}</p>
      <button type="button" class="primary" onclick={() => editorSession.dismissExport()}>{translate("export.close")}</button>
    {:else if state.phase === "cancelled"}
      <p role="status">{translate("export.cancelled")}</p>
      <button type="button" class="primary" onclick={() => editorSession.dismissExport()}>{translate("export.close")}</button>
    {/if}
  </div>
</BottomSheet>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 8px 20px 20px;
  }

  p {
    margin: 0;
  }

  .detail {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    overflow-wrap: anywhere;
  }

  progress {
    width: 100%;
    height: 8px;
    accent-color: var(--color-accent);
  }

  button {
    min-height: var(--touch-target);
    border: none;
    border-radius: 12px;
    font-weight: 600;
  }

  .primary {
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .secondary {
    background: var(--color-bg-active);
  }
</style>

<!--
  The export: first its choices (`ExportChoicesPanel`, decision record 0152:
  the video, its sound alone in MP3, a GIF or a picture), then its progress
  and result, moved into the phone's gallery once written (decision record
  0049: the videos, the music for a sound, the pictures for a GIF or a
  picture; it stays in the app's exports' folder on Android 9 and on the
  computer), with a button to share it. Cancelling stops the export; the
  previous file, if any, is untouched.
-->
<script lang="ts">
  import type { MobileExportFormat } from "../api/editorBackend";
  import BottomSheet from "./BottomSheet.svelte";
  import ExportChoicesPanel from "./ExportChoicesPanel.svelte";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const state = $derived(editorSession.exportState);

  function savingMessageOf(format: MobileExportFormat): MobileMessageKey {
    switch (format) {
      case "mp3":
        return "export.savingSound";
      case "mp4":
        return "export.saving";
      default:
        return "export.savingPicture";
    }
  }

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
    {#if state.phase === "choosing"}
      <ExportChoicesPanel />
    {:else if state.phase === "running"}
      <p role="status">{translate("export.running", { percent: Math.floor(state.fraction * 100) })}</p>
      <progress max="1" value={state.fraction}></progress>
      <button type="button" class="secondary" onclick={() => editorSession.cancelExport()}>{translate("export.cancel")}</button>
    {:else if state.phase === "saving"}
      <p role="status">{translate(savingMessageOf(state.format))}</p>
      <progress></progress>
    {:else if state.phase === "finished"}
      <p role="status">{translate("export.finished", { seconds: state.video.elapsedSeconds.toFixed(1) })}</p>
      {#if state.gallery}
        <p class="detail">{translate("export.inGallery", { place: `${state.gallery.folder}/${state.gallery.name}` })}</p>
      {:else}
        <p class="detail">{translate("export.where", { path: state.video.filePath })}</p>
      {/if}
      {#if state.galleryFailure}
        <p class="detail" role="alert">{translate("export.galleryFailed", { details: state.galleryFailure })}</p>
      {/if}
      <p class="detail">
        {translate("export.size", {
          megabytes: (state.video.fileSizeInBytes / 1_000_000).toFixed(1),
          encoder: state.video.encoderName,
        })}
      </p>
      {#if editorSession.facts.canShare}
        <button type="button" class="primary" onclick={() => editorSession.shareExport()}>{translate("export.share")}</button>
        <button type="button" class="secondary" onclick={() => editorSession.dismissExport()}>{translate("export.close")}</button>
      {:else}
        <button type="button" class="primary" onclick={() => editorSession.dismissExport()}>{translate("export.close")}</button>
      {/if}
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

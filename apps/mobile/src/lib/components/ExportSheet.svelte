<!--
  The export: first the choice between the video (MP4) and its sound alone
  (MP3, decision record 0126), then its progress and result, moved into the
  phone's gallery once written (decision record 0049: the videos, or the music
  for a sound; it stays in the app's exports' folder on Android 9 and on the
  computer), with a button to share it. Cancelling stops the export; the
  previous file, if any, is untouched.
-->
<script lang="ts">
  import BottomSheet from "./BottomSheet.svelte";
  import Icon from "./Icon.svelte";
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
    {#if state.phase === "choosing"}
      <button type="button" class="choice" onclick={() => editorSession.startExport("mp4")}>
        <Icon name="film" size={26} />
        <span class="choice-text">
          <span class="choice-name">{translate("export.video")}</span>
          <span class="detail">{translate("export.videoHint")}</span>
        </span>
      </button>
      <button
        type="button"
        class="choice"
        disabled={!editorSession.hasSound}
        onclick={() => editorSession.startExport("mp3")}
      >
        <Icon name="music" size={26} />
        <span class="choice-text">
          <span class="choice-name">{translate("export.sound")}</span>
          <span class="detail">{translate("export.soundHint")}</span>
        </span>
      </button>
    {:else if state.phase === "running"}
      <p role="status">{translate("export.running", { percent: Math.floor(state.fraction * 100) })}</p>
      <progress max="1" value={state.fraction}></progress>
      <button type="button" class="secondary" onclick={() => editorSession.cancelExport()}>{translate("export.cancel")}</button>
    {:else if state.phase === "saving"}
      <p role="status">{translate(state.format === "mp3" ? "export.savingSound" : "export.saving")}</p>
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

  .choice {
    display: flex;
    align-items: center;
    gap: 14px;
    min-height: 64px;
    padding: 8px 16px;
    background: var(--color-bg-active);
    color: var(--color-text);
    text-align: start;
    font-weight: normal;
  }

  .choice:disabled {
    opacity: 0.35;
  }

  .choice-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .choice-name {
    font-weight: 600;
  }
</style>

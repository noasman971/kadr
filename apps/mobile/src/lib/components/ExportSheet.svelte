<!--
  The export: first its choices (`ExportChoicesPanel`, decision record 0152:
  the video, its sound alone in MP3, a GIF or a picture), then its progress
  and result, moved into the phone's gallery once written (decision record
  0049: the videos, the music for a sound, the pictures for a GIF or a
  picture; it stays in the app's exports' folder on Android 9 and on the
  computer), with a button to share it, and the credits its sounds owe
  (decision record 0156). Cancelling stops the export; the
  previous file, if any, is untouched.
-->
<script lang="ts">
  import { copiedPercentOf } from "$desktop/export/copying";

  import type { MobileExportFormat } from "../api/editorBackend";
  import BottomSheet from "./BottomSheet.svelte";
  import ExportChoicesPanel from "./ExportChoicesPanel.svelte";
  import Icon from "./Icon.svelte";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { formatNumber, translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const state = $derived(editorSession.exportState);
  const credits = editorSession.exportCredits;
  const percent = $derived(state.phase === "running" ? Math.floor(state.fraction * 100) : 0);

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
</script>

<BottomSheet
  dims
  isLocked={state.phase === "running" || state.phase === "saving"}
  title={translate("export.title")}
  onClose={() => editorSession.dismissExport()}
>
  <div class:centred={state.phase !== "choosing"}>
    {#if state.phase === "choosing"}
      <ExportChoicesPanel />
    {:else if state.phase === "running"}
      <p class="percent" role="status" aria-label={translate("export.running", { percent })}>{percent}<span>%</span></p>
      <progress max="1" value={state.fraction}></progress>
      <p class="detail">{translate("export.stayOpen")}</p>
      <button type="button" class="secondary" onclick={() => editorSession.cancelExport()}>{translate("export.cancel")}</button>
    {:else if state.phase === "saving"}
      <p class="percent" aria-hidden="true">100<span>%</span></p>
      <progress></progress>
      <p class="detail" role="status">{translate(savingMessageOf(state.format))}</p>
    {:else if state.phase === "finished"}
      <span class="mark"><Icon name="check" size={30} /></span>
      <p class="outcome" role="status">
        {state.gallery ? translate("export.inGallery") : translate("export.finished")}
      </p>
      {#if state.hasGalleryFailed}
        <p class="detail" role="alert">{translate("export.galleryFailed")}</p>
      {:else if !state.gallery}
        <p class="detail">{translate("export.where", { path: state.video.filePath })}</p>
      {/if}
      <p class="detail">
        {translate("export.size", {
          megabytes: formatNumber(state.video.fileSizeInBytes / 1_000_000, 1),
          seconds: formatNumber(state.video.elapsedSeconds, 0),
        })}
      </p>
      {#if copiedPercentOf(state.video) > 0}
        <p class="detail">{translateDesktopText("export.copy.done", { percent: copiedPercentOf(state.video) })}</p>
      {/if}
      {#if credits.text !== null}
        <div class="credits">
          <p>{translateDesktopText("sounds.creditNeeded")}</p>
          <button type="button" class="secondary" onclick={() => void credits.copy()}>
            <Icon name={credits.hasJustBeenCopied ? "check" : "copy"} size={18} />
            <span aria-live="polite">
              {translateDesktopText(credits.hasJustBeenCopied ? "sounds.creditsCopied" : "sounds.copyCredits")}
            </span>
          </button>
          {#if credits.isToBeCopiedByHand}
            <p class="detail" role="alert">{translate("export.copyCreditsByHand")}</p>
            <p class="credit-text">{credits.text}</p>
          {/if}
        </div>
      {/if}
      <div class="actions">
        <button type="button" class={editorSession.facts.canShare ? "secondary" : "primary"} onclick={() => editorSession.dismissExport()}>
          {translate("export.close")}
        </button>
        {#if editorSession.facts.canShare}
          <button type="button" class="primary" onclick={() => editorSession.shareExport()}>{translate("export.share")}</button>
        {/if}
      </div>
    {:else if state.phase === "failed"}
      <p class="outcome" role="alert">{translate("export.failed")}</p>
      {#if state.unreadableFileName}
        <p>{translate("export.unreadableFile", { name: state.unreadableFileName })}</p>
      {/if}
      <p class="detail">{state.details}</p>
      <button type="button" class="secondary" onclick={() => editorSession.dismissExport()}>{translate("export.close")}</button>
    {:else if state.phase === "cancelled"}
      <p class="outcome" role="status">{translate("export.cancelled")}</p>
      <button type="button" class="secondary" onclick={() => editorSession.dismissExport()}>{translate("export.close")}</button>
    {/if}
  </div>
</BottomSheet>

<style>
  .centred {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 14px;
    padding-top: 4px;
    text-align: center;
  }

  p {
    margin: 0;
  }

  .percent {
    font-size: 52px;
    font-weight: 300;
    font-variant-numeric: tabular-nums;
    line-height: 1.1;
  }

  .percent span {
    margin-left: 4px;
    color: var(--color-text-secondary);
    font-size: 22px;
  }

  .outcome {
    font-size: 18px;
    font-weight: var(--font-weight-semibold);
  }

  .detail {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    overflow-wrap: anywhere;
  }

  .mark {
    display: grid;
    place-items: center;
    width: 64px;
    height: 64px;
    border-radius: 50%;
    background: var(--color-chosen);
    color: var(--color-on-chosen);
  }

  progress {
    appearance: none;
    width: 100%;
    height: 4px;
    border: none;
    border-radius: 2px;
    overflow: hidden;
    background: var(--color-bg-active);
  }

  progress::-webkit-progress-bar {
    background: var(--color-bg-active);
  }

  progress::-webkit-progress-value {
    background: var(--color-chosen);
    transition: width var(--duration-normal) linear;
  }

  progress:indeterminate {
    animation: breathe 1.2s ease-in-out infinite alternate;
  }

  @keyframes breathe {
    to {
      background: var(--color-chosen);
    }
  }

  .credits {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 14px 16px;
    border-radius: var(--control-radius);
    background: var(--color-bg-inset);
  }

  /* As it is to be pasted; one long press takes all of it. */
  .credit-text {
    -webkit-user-select: all;
    user-select: all;
    width: 100%;
    text-align: start;
    white-space: pre-line;
    overflow-wrap: anywhere;
  }

  .credits button {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .actions {
    display: flex;
    gap: 10px;
    width: 100%;
    padding-top: 6px;
  }

  .actions button {
    flex: 1;
  }

  button {
    min-width: 148px;
    min-height: var(--touch-target);
    padding: 0 24px;
    border: none;
    border-radius: var(--radius-full);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .primary {
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .secondary {
    background: var(--color-bg-active);
    color: var(--color-text);
  }
</style>

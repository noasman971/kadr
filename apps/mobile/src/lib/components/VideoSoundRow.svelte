<!--
  A YouTube video whose sound is being added (decision record 0162): what is being
  done and how far, with the ring that stops it; or why it failed, with the button
  that tries again. In the card of its link, or above the list once a search or
  another link has taken its place.
-->
<script lang="ts">
  import { videoStepFraction, videoStepLabel } from "$desktop/sounds/videoLink";
  import type { VideoSoundAddition } from "$desktop/sounds/videoSounds";

  import DownloadRing from "./DownloadRing.svelte";
  import { describeEditorFailure, translateDesktopText } from "../i18n/translate";

  interface Props {
    addition: VideoSoundAddition;
    onRetry: () => void;
    onGiveUp: () => void;
  }

  let { addition, onRetry, onGiveUp }: Props = $props();

  const title = $derived(addition.title ?? translateDesktopText("sounds.video.title"));
  const fraction = $derived(videoStepFraction(addition.progress));
  const step = $derived.by(() => {
    const words = translateDesktopText(videoStepLabel(addition.progress));
    return fraction === null
      ? `${words}…`
      : translateDesktopText("sounds.video.step", { step: words, percent: Math.round(fraction * 100) });
  });
</script>

<div class="line">
  <div class="words">
    <span class="title">{title}</span>
    {#if addition.failure}
      <span class="details" role="alert">{describeEditorFailure(addition.failure)}</span>
    {:else}
      <span class="details">{step}</span>
    {/if}
  </div>
  {#if !addition.failure}
    <button type="button" class="stop" aria-label={translateDesktopText("sounds.video.stop")} onclick={onGiveUp}>
      <DownloadRing {fraction} />
    </button>
  {/if}
</div>
{#if addition.failure}
  <div class="choices">
    <button type="button" class="main" onclick={onRetry}>
      {translateDesktopText(
        addition.failure.code === "videoToolOutdated" ? "sounds.video.update" : "sounds.video.retry",
      )}
    </button>
    <button type="button" onclick={onGiveUp}>{translateDesktopText("sounds.giveUp")}</button>
  </div>
{/if}

<style>
  .line {
    display: flex;
    align-items: center;
    min-height: 60px;
    padding: 6px 0;
  }

  .words {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .details {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    font-variant-numeric: tabular-nums;
    line-height: 1.45;
  }

  button {
    border: none;
    background: none;
    font: inherit;
  }

  .stop {
    flex: none;
    display: grid;
    place-items: center;
    width: var(--touch-target);
    height: 60px;
    margin: -6px -10px -6px 0;
    border-radius: var(--control-radius);
  }

  .stop:active {
    background: var(--color-bg-hover);
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    padding: 4px 0 10px;
  }

  .choices button {
    min-height: var(--touch-target-small);
    padding: 0 16px;
    border-radius: var(--radius-full);
    background: var(--color-bg-active);
    font-size: var(--font-size-label);
  }

  .choices .main {
    background: var(--color-accent);
    color: var(--color-on-accent);
    font-weight: var(--font-weight-semibold);
  }
</style>

<!--
  A YouTube video whose sound is being added (decision record 0161): what is
  being done and how far, with the button that stops it; or why it failed, with
  the one that tries again. Inside the card of its link, or under the list of the
  Sounds tab once another link or search has taken its place.
-->
<script lang="ts">
  import { t, translations } from "../../i18n/i18n.svelte";
  import { ignoreHeldEnter, videoStepFraction, videoStepLabel } from "../../sounds/videoLink";
  import { describeError } from "../../state/errors";
  import type { VideoSoundAddition } from "../../state/videoSounds.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import DownloadRing from "./DownloadRing.svelte";

  interface Props {
    addition: VideoSoundAddition;
    /** Whether trying again downloads the programs that read a link. */
    needsDownload?: boolean;
    onRetry: () => void;
    onGiveUp: () => void;
  }

  let { addition, needsDownload = false, onRetry, onGiveUp }: Props = $props();

  const fraction = $derived(videoStepFraction(addition.progress));
  const title = $derived(addition.title ?? t("sounds.video.title"));
  const failure = $derived(addition.failure ? describeError(addition.failure) : null);
  const retryLabel = $derived.by(() => {
    if (needsDownload) {
      return t("sounds.video.downloadAndAdd");
    }
    return t(addition.failure?.code === "videoToolOutdated" ? "sounds.video.update" : "sounds.video.retry");
  });
  const step = $derived.by(() => {
    const words = t(videoStepLabel(addition.progress));
    return fraction === null
      ? `${words}…`
      : t("sounds.video.step", { step: words, percent: translations.formatNumber(fraction * 100, 0) });
  });
</script>

<div class="row">
  <div class="words">
    <span class="title" {title}>{title}</span>
    {#if failure}
      <span class="failure" role="alert" title={failure.details}>{failure.message}</span>
      <button type="button" onclick={onRetry} onkeydown={ignoreHeldEnter} data-add-video>{retryLabel}</button>
    {:else}
      <span class="step">{step}</span>
    {/if}
  </div>
  {#if failure}
    <IconButton label={t("sounds.giveUp")} size="small" onclick={onGiveUp}><Icon name="close" size={14} /></IconButton>
  {:else}
    <IconButton label={t("sounds.video.stop")} size="small" onclick={onGiveUp}>
      <DownloadRing progress={fraction} />
    </IconButton>
  {/if}
</div>

<style>
  .row {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
  }
  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }
  .title {
    max-width: 100%;
    overflow: hidden;
    font-size: var(--font-size-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .step,
  .failure {
    font-size: var(--font-size-xs);
    line-height: 1.5;
    color: var(--color-text-muted);
    font-variant-numeric: tabular-nums;
  }
  .failure {
    color: var(--color-danger);
  }
  button {
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--color-accent-text);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    text-align: left;
    cursor: pointer;
  }
  button:hover {
    text-decoration: underline;
  }
</style>

<!--
  What the link in the field of the Sounds tab leads to (decision record 0161): a
  YouTube video, whose sound one button adds as an MP3 file. The first time, it
  says what must be downloaded for that, and from where.
-->
<script lang="ts">
  import { t, translations } from "../../i18n/i18n.svelte";
  import { ignoreHeldEnter } from "../../sounds/videoLink";
  import type { TypedLink } from "../../sounds/videoSounds";
  import { videoSounds } from "../../state/videoSounds.svelte";
  import { soundSearch } from "../../state/soundSearch.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import VideoSoundRow from "./VideoSoundRow.svelte";

  interface Props {
    typed: TypedLink;
  }

  let { typed }: Props = $props();

  const video = $derived(typed.video);
  const addition = $derived(video ? (videoSounds.additions[video.soundId] ?? null) : null);
  const toolBytes = $derived(video?.toolDownloadBytes ?? null);
  const isRunning = $derived(addition !== null && addition.failure === null);
</script>

{#if video === null}
  <p class="notice">{t("sounds.video.otherLink")}</p>
{:else if video}
  <section class="card" aria-label={t("sounds.video.title")}>
    {#if addition}
      <VideoSoundRow
        {addition}
        needsDownload={toolBytes !== null}
        onRetry={() => soundSearch.addVideo()}
        onGiveUp={() => videoSounds.giveUp(addition.soundId)}
      />
    {:else}
      <h3><Icon name="music" size={14} />{t("sounds.video.title")}</h3>
      <p>{t("sounds.video.what")}</p>
    {/if}
    {#if toolBytes !== null && !isRunning}
      <p>
        {t("sounds.video.tool", {
          size: t("common.megabytes", { value: translations.formatNumber(toolBytes / 1_000_000, 0) }),
        })}
      </p>
    {/if}
    {#if !addition}
      <Button variant="primary" onclick={() => soundSearch.addVideo()} onkeydown={ignoreHeldEnter} data-add-video>
        {t(toolBytes === null ? "sounds.video.add" : "sounds.video.downloadAndAdd")}
      </Button>
    {/if}
  </section>
  <p class="notice">{t("sounds.video.rights")}</p>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0 var(--space-1);
    padding: var(--space-3);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-bg-raised);
  }
  h3 {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }
  .card p {
    margin: 0;
    font-size: var(--font-size-xs);
    line-height: 1.5;
    color: var(--color-text-secondary);
  }
  .card > :global(.button) {
    height: auto;
    min-height: var(--control-height);
    margin-top: var(--space-1);
    white-space: normal;
  }
  .notice {
    margin: 0;
    padding: 0 var(--space-1);
    font-size: var(--font-size-xs);
    line-height: 1.5;
    color: var(--color-text-muted);
  }
</style>

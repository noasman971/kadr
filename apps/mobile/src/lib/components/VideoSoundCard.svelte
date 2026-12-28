<!--
  What the link in the field of *Music and sounds* leads to (decision record
  0162): a YouTube video, whose sound one button adds as an MP3 file. It takes the
  place of the search. The same app on a computer first downloads yt-dlp, and
  says so; a phone downloads no program.
-->
<script lang="ts">
  import type { TypedLink } from "$desktop/sounds/videoSounds";

  import Icon from "./Icon.svelte";
  import VideoSoundRow from "./VideoSoundRow.svelte";
  import { translateDesktopText } from "../i18n/translate";
  import type { SoundFinder } from "../state/soundFinder.svelte";

  interface Props {
    finder: SoundFinder;
    typed: TypedLink;
  }

  let { finder, typed }: Props = $props();

  const video = $derived(typed.video);
  const addition = $derived(video ? (finder.videos.additions[video.soundId] ?? null) : null);
  const megabytes = $derived(video?.toolDownloadBytes ? Math.round(video.toolDownloadBytes / 1_000_000) : null);
</script>

{#if video === null}
  <p>{translateDesktopText("sounds.video.otherLink")}</p>
{:else if video}
  <section aria-label={translateDesktopText("sounds.video.title")}>
    {#if addition}
      <VideoSoundRow
        {addition}
        onRetry={() => finder.addVideo(video.soundId, typed.text)}
        onGiveUp={() => finder.giveUpVideo(video.soundId)}
      />
    {:else}
      <h3><span class="mark"><Icon name="music" size={18} /></span>{translateDesktopText("sounds.video.title")}</h3>
      <p>{translateDesktopText("sounds.video.what")}</p>
      {#if megabytes !== null}
        <p>
          {translateDesktopText("sounds.video.tool", {
            size: translateDesktopText("common.megabytes", { value: megabytes }),
          })}
        </p>
      {/if}
      <button type="button" onclick={() => finder.addVideo(video.soundId, typed.text)}>
        {translateDesktopText(megabytes === null ? "sounds.video.add" : "sounds.video.downloadAndAdd")}
      </button>
    {/if}
  </section>
  <p>{translateDesktopText("sounds.video.rights")}</p>
{/if}

<style>
  section {
    margin: 12px 0 4px;
    padding: 4px 16px;
    border-radius: var(--control-radius);
    background: var(--color-bg-inset);
  }

  h3 {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 12px 0 0;
    font-size: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .mark {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-full);
    background: var(--color-bg-hover);
  }

  p {
    margin: 10px 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    line-height: 1.45;
  }

  button {
    width: 100%;
    min-height: var(--touch-target);
    margin: 4px 0 12px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-accent);
    color: var(--color-on-accent);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }
</style>

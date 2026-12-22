<!--
  The videos of the trial folder, one large row each. Empty, it says where to
  copy videos and which script does it.
-->
<script lang="ts">
  import Icon from "./Icon.svelte";

  import { session } from "../state/trialSession.svelte";
  import BottomSheet from "./BottomSheet.svelte";

  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();

  const BYTES_PER_MEGABYTE = 1_000_000;

  async function choose(name: string): Promise<void> {
    onClose();
    await session.open(name);
  }
</script>

<BottomSheet dims title="Videos" {onClose}>
  {#if session.listing && session.listing.videos.length > 0}
    <ul>
      {#each session.listing.videos as video (video.name)}
        <li>
          <button type="button" class:current={session.video?.name === video.name} onclick={() => choose(video.name)}>
            <Icon name="film" size={22} />
            <span class="name">{video.name}</span>
            <span class="size">{(video.sizeInBytes / BYTES_PER_MEGABYTE).toFixed(1)} MB</span>
          </button>
        </li>
      {/each}
    </ul>
  {:else}
    <p>No video yet. Copy videos into the app's folder:</p>
    <p class="folder">{session.listing?.folder ?? "…"}</p>
    <p class="hint">
      <code>scripts/run-android-trial.ps1</code> does it with <code>adb push</code> (docs/android.md, "Tauri app (trial)").
    </p>
  {/if}
  <button class="refresh" type="button" onclick={() => session.loadVideos()}>Look again</button>
</BottomSheet>

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li button {
    width: 100%;
    min-height: var(--touch-target);
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 4px;
    border: none;
    border-bottom: 1px solid var(--color-border);
    background: transparent;
    text-align: left;
  }

  li button:active {
    background: var(--color-bg-active);
  }

  li button.current {
    color: var(--color-accent-text);
  }

  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .size {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    font-variant-numeric: tabular-nums;
  }

  p {
    color: var(--color-text-secondary);
    line-height: 1.4;
  }

  .folder {
    font-family: ui-monospace, monospace;
    font-size: var(--font-size-label);
    color: var(--color-text);
    word-break: break-all;
  }

  .refresh {
    margin-top: 12px;
    width: 100%;
    min-height: var(--touch-target);
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-lg);
    background: transparent;
  }
</style>

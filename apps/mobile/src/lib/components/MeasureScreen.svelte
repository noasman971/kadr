<!--
  The measurement screen of the phase 9 trial (docs/android.md, "Tauri app
  (trial)"): a video of the trial folder opened as a one-clip project, the
  preview, the scrub bar and the timeline strip, and the measurement a script
  or the user starts. Built for a phone held upright, the tools at the bottom.
-->
<script lang="ts">
  import { onMount } from "svelte";

  import Icon from "./Icon.svelte";
  import MeasureSheet from "./MeasureSheet.svelte";
  import PreviewSurface from "./PreviewSurface.svelte";
  import ScrubBar from "./ScrubBar.svelte";
  import TimelineStrip from "./TimelineStrip.svelte";
  import VideoSheet from "./VideoSheet.svelte";
  import { addBackStep } from "../state/backSteps";
  import { session } from "../state/trialSession.svelte";

  interface Props {
    /** Goes back to the projects. */
    onBack: () => void;
  }

  let { onBack }: Props = $props();

  let openSheet = $state<"none" | "videos" | "measure">("none");

  const video = $derived(session.video);
  const measurement = $derived(session.measurement);

  // The phone's back button does what the arrow does, which waits for a measurement to end.
  onMount(() => addBackStep(leaveUnlessMeasuring));

  function leaveUnlessMeasuring(): void {
    if (!session.isMeasuring) {
      onBack();
    }
  }

  // Results appear when a measurement ends, whoever started it.
  $effect(() => {
    if (measurement.phase === "done" || measurement.phase === "failed") {
      openSheet = "measure";
    }
  });

  const placeholder = $derived(
    session.isOpening ? "Opening the video…" : video ? "Loading the frame…" : "No video open",
  );
</script>

<main class="app">
  <header class="top-bar">
    <button class="back" type="button" aria-label="Back to the projects" onclick={onBack} disabled={session.isMeasuring}>
      <Icon name="chevronLeft" size={26} />
    </button>
    <button class="video-button" type="button" onclick={() => (openSheet = "videos")} disabled={session.isMeasuring}>
      <Icon name="film" size={20} />
      <span class="video-name">{video?.name ?? "Choose a video"}</span>
      <Icon name="chevronDown" size={18} />
    </button>
    {#if video}
      <span class="facts">
        {video.widthInPixels}×{video.heightInPixels} · {Math.round((video.frameRate.numerator / video.frameRate.denominator) * 100) / 100} fps ·
        {video.renderer}{#if session.proxyLabel}
          · {session.proxyLabel}{/if}
      </span>
    {/if}
  </header>

  <PreviewSurface
    target={session}
    label={video ? `Frame of ${video.name}` : "No video"}
    {placeholder}
  />

  {#if measurement.phase === "running"}
    <p class="status" role="status">{measurement.progress}</p>
  {:else if session.failure}
    <p class="status failure" role="alert">{session.failure}</p>
  {/if}

  <ScrubBar />
  <TimelineStrip />

  <nav class="toolbar" aria-label="Tools">
    <button class="tool" type="button" onclick={() => (openSheet = "videos")} disabled={session.isMeasuring}>
      <Icon name="folder" size={24} />
      <span>Videos</span>
    </button>
    <button class="tool" type="button" aria-label="Previous frame" onclick={() => session.step(-1)} disabled={!video || session.isMeasuring}>
      <Icon name="skipBack" size={24} />
    </button>
    <button
      class="play"
      type="button"
      aria-label={session.isPlaying ? "Pause" : "Play"}
      onclick={() => session.togglePlayback()}
      disabled={!video || session.isMeasuring}
    >
      <Icon name={session.isPlaying ? "pause" : "play"} size={30} filled />
    </button>
    <button class="tool" type="button" aria-label="Next frame" onclick={() => session.step(1)} disabled={!video || session.isMeasuring}>
      <Icon name="skipForward" size={24} />
    </button>
    <button class="tool" type="button" onclick={() => (openSheet = "measure")} disabled={session.isMeasuring}>
      <Icon name="cpu" size={24} />
      <span>Measure</span>
    </button>
  </nav>

  {#if openSheet === "videos"}
    <VideoSheet onClose={() => (openSheet = "none")} />
  {:else if openSheet === "measure"}
    <MeasureSheet onClose={() => (openSheet = "none")} />
  {/if}
</main>

<style>
  .app {
    height: 100%;
    display: flex;
    flex-direction: column;
    padding-top: var(--safe-top);
    padding-bottom: var(--safe-bottom);
  }

  .top-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 12px;
    min-height: var(--touch-target);
  }

  .back {
    display: grid;
    place-items: center;
    min-width: var(--touch-target);
    min-height: var(--touch-target);
    border: none;
    background: none;
  }

  .video-button {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: var(--touch-target-small);
    max-width: 60%;
    padding: 0 12px;
    border: none;
    border-radius: var(--radius-full);
    background: var(--color-bg-raised);
    font-weight: var(--font-weight-semibold);
  }

  .video-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .facts {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    text-align: right;
  }

  .status {
    margin: 0;
    padding: 6px 20px 0;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .status.failure {
    color: var(--color-danger);
  }

  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-around;
    padding: 10px 8px 14px;
    background: var(--color-bg-panel);
  }

  .tool {
    min-width: var(--touch-target);
    min-height: var(--touch-target);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    padding: 4px 8px;
    border: none;
    border-radius: var(--radius-lg);
    background: transparent;
    font-size: 11px;
    color: var(--color-text-secondary);
  }

  .play {
    width: var(--touch-target-large);
    height: var(--touch-target-large);
    display: grid;
    place-items: center;
    border: none;
    border-radius: 50%;
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .tool:active,
  .video-button:active {
    background: var(--color-bg-active);
  }

  .play:active {
    background: var(--color-accent-hover);
  }

  button:disabled {
    opacity: 0.45;
  }
</style>

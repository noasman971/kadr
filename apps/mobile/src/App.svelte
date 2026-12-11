<!--
  The trial app's one screen, built for a phone held upright: the preview on
  top, the scrub bar and the timeline strip under it, and the main tools at
  the bottom within thumb reach.
-->
<script lang="ts">
  import { onMount } from "svelte";

  import Icon from "./lib/components/Icon.svelte";

  import MeasureSheet from "./lib/components/MeasureSheet.svelte";
  import PreviewSurface from "./lib/components/PreviewSurface.svelte";
  import ScrubBar from "./lib/components/ScrubBar.svelte";
  import TimelineStrip from "./lib/components/TimelineStrip.svelte";
  import VideoSheet from "./lib/components/VideoSheet.svelte";
  import { describeFailure } from "./lib/api/mobileBackend";
  import { parseMeasurementRequest } from "./lib/measurement/measurementRun";
  import { session } from "./lib/state/trialSession.svelte";

  let openSheet = $state<"none" | "videos" | "measure">("none");

  const video = $derived(session.video);
  const measurement = $derived(session.measurement);

  // Results appear when a measurement ends, whoever started it.
  $effect(() => {
    if (measurement.phase === "done" || measurement.phase === "failed") {
      openSheet = "measure";
    }
  });

  onMount(() => {
    // For scripts driving the app through Chrome DevTools (docs/android.md).
    Object.assign(window, {
      kadrTrial: {
        /** Runs a measurement (a request object or its JSON text) and answers the report's path. */
        measure: (request: unknown) =>
          session.measure(parseMeasurementRequest(typeof request === "string" ? request : JSON.stringify(request ?? {}))),
        /** The latest measurement's state, with its report once done. */
        measurement: () => JSON.parse(JSON.stringify(session.measurement)) as unknown,
        /** What the app shows. */
        state: () => ({
          video: session.video,
          proxy: session.proxy,
          playheadTicks: session.playheadTicks,
          isPlaying: session.isPlaying,
          hasFrame: session.hasFrame,
          previewArea: session.previewArea,
          failure: session.failure,
        }),
      },
    });
    session.start().catch((error: unknown) => {
      session.failure = describeFailure(error);
    });
  });
</script>

<main class="app">
  <header class="top-bar">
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

  <PreviewSurface />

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

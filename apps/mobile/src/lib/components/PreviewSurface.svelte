<!--
  The preview: frames drawn with WebGL from their YUV planes by the desktop's
  renderer, fitted inside the area. Reports the area's size, which frames are
  asked at (in device pixels).
-->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";

  import { createFrameRenderer } from "$desktop/preview/yuvFrameRenderer";

  import { session } from "../state/trialSession.svelte";

  let area: HTMLElement | undefined = $state();
  let canvas: HTMLCanvasElement | undefined = $state();
  let resizeObserver: ResizeObserver | null = null;

  const video = $derived(session.video);

  onMount(() => {
    if (canvas) {
      // Nothing reads the canvas back: the web view need not copy its drawing
      // buffer after every frame (docs/android.md, "Measurements").
      const renderer = createFrameRenderer(canvas, { preserveDrawingBuffer: false });
      // The renderer's own context (a canvas has one): null if it fell back
      // to drawing with JavaScript.
      session.attachRenderer(renderer, canvas.getContext("webgl2"));
    }
    if (area) {
      const measure = (width: number, height: number) => {
        session.previewArea = { cssWidth: width, cssHeight: height, devicePixelRatio: window.devicePixelRatio };
      };
      const bounds = area.getBoundingClientRect();
      measure(bounds.width, bounds.height);
      resizeObserver = new ResizeObserver(([entry]) => {
        if (entry) {
          measure(entry.contentRect.width, entry.contentRect.height);
        }
      });
      resizeObserver.observe(area);
    }
  });

  onDestroy(() => {
    resizeObserver?.disconnect();
    session.attachRenderer(null);
  });
</script>

<section class="preview" bind:this={area} aria-label="Preview">
  <canvas
    bind:this={canvas}
    class:hidden={!session.hasFrame}
    aria-label={video ? `Frame of ${video.name}` : "No video"}
  ></canvas>
  {#if !session.hasFrame}
    <p class="placeholder">
      {#if session.isOpening}
        Opening the video…
      {:else if !video}
        No video open
      {:else}
        Loading the frame…
      {/if}
    </p>
  {/if}
</section>

<style>
  .preview {
    position: relative;
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--color-bg-inset);
    overflow: hidden;
  }

  /* The canvas fills the area; its pixels (the frame's size) are fitted inside. */
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  canvas.hidden {
    visibility: hidden;
  }

  .placeholder {
    position: absolute;
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-body);
  }
</style>

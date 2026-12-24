<!--
  The preview: frames drawn with WebGL from their YUV planes by the desktop's
  renderer, fitted inside the area. Reports the area's size, which frames are
  asked at (in device pixels), to its target: the editor or the measurement
  session. What `children` draws lies over the picture (the blur tool's box);
  `pictureTransform` shows part of the picture closer (`previewZoom.ts`).
-->
<script lang="ts">
  import { onDestroy, onMount, untrack, type Snippet } from "svelte";

  import { createFrameRenderer } from "$desktop/preview/yuvFrameRenderer";

  import type { PreviewTarget } from "../preview/previewTarget";

  interface Props {
    target: PreviewTarget;
    /** What the canvas shows, for screen readers. */
    label: string;
    /** Shown while there is no frame. */
    placeholder: string;
    /** A CSS transform of the picture alone, from the area's middle. */
    pictureTransform?: string | null;
    /** Drawn over the picture, filling the area. */
    children?: Snippet;
  }

  let { target, label, placeholder, pictureTransform = null, children }: Props = $props();

  let area: HTMLElement | undefined = $state();
  let canvas: HTMLCanvasElement | undefined = $state();
  let resizeObserver: ResizeObserver | null = null;
  // The target the preview was made for: it does not change while it shows.
  const shownTarget = untrack(() => target);

  onMount(() => {
    if (canvas) {
      const renderer = createFrameRenderer(canvas);
      // The renderer's own context (a canvas has one): null if it fell back
      // to drawing with JavaScript.
      shownTarget.attachRenderer(renderer, canvas.getContext("webgl2"));
    }
    if (area) {
      const measure = (width: number, height: number) => {
        shownTarget.previewArea = { cssWidth: width, cssHeight: height, devicePixelRatio: window.devicePixelRatio };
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
    shownTarget.attachRenderer(null);
  });
</script>

<section class="preview" bind:this={area} aria-label={label}>
  <canvas bind:this={canvas} class:hidden={!target.hasFrame} style:transform={pictureTransform} aria-label={label}></canvas>
  {#if !target.hasFrame}
    <p class="placeholder">{placeholder}</p>
  {/if}
  {@render children?.()}
</section>

<style>
  .preview {
    position: relative;
    flex: 1 1 auto;
    min-height: 0;
    /* The editor's open sheet, if any: the picture stays in sight above it. */
    margin-bottom: var(--preview-cover, 0px);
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

<!--
  A tile's inside: a few words in a template, a lettering, a font or an
  animation, drawn by the back end (`tilePlayer.ts`) while the tile is on the
  screen.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { TextTileSubject, TileCycleView } from "$desktop/api/types";

  import { textTiles } from "../titles/textTiles";

  interface Props {
    subject: TextTileSubject;
    text: string;
    /** How it moves; `null` for a still tile. */
    cycle?: TileCycleView | null;
  }

  let { subject, text, cycle = null }: Props = $props();

  /** Real pixels per CSS pixel, at most: more is not seen on letters this small. */
  const LARGEST_PIXEL_RATIO = 2;

  let canvas: HTMLCanvasElement | undefined = $state();

  $effect(() => {
    if (!canvas) {
      return;
    }
    const shownCanvas = canvas;
    const tile = untrack(() => ({ subject: $state.snapshot(subject) as TextTileSubject, text, cycle }));
    const ratio = Math.min(window.devicePixelRatio, LARGEST_PIXEL_RATIO);
    const width = Math.round(shownCanvas.clientWidth * ratio);
    const height = Math.round(shownCanvas.clientHeight * ratio);
    if (width === 0 || height === 0) {
      return;
    }
    shownCanvas.width = width;
    shownCanvas.height = height;
    const context = shownCanvas.getContext("2d");
    let hide: (() => void) | null = null;
    const observer = new IntersectionObserver((entries) => {
      const isVisible = entries[entries.length - 1]?.isIntersecting ?? false;
      if (isVisible && !hide) {
        hide = textTiles.show({
          ...tile,
          width,
          height,
          draw: (picture) =>
            context?.putImageData(new ImageData(new Uint8ClampedArray(picture.pixels), picture.width, picture.height), 0, 0),
        });
      } else if (!isVisible) {
        hide?.();
        hide = null;
      }
    });
    observer.observe(shownCanvas);
    return () => {
      observer.disconnect();
      hide?.();
    };
  });
</script>

<canvas bind:this={canvas} aria-hidden="true"></canvas>

<style>
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>

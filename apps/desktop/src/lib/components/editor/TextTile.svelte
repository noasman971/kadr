<!--
  A text tile's inside: a few words in a template or an effect, drawn by the
  back end (`titles/tilePlayer.ts`) while the tile is on the screen.
-->
<script lang="ts">
  import type { TextTileSubject, TileCycleView } from "../../api/types";
  import { preferences } from "../../state/preferences.svelte";
  import { textTiles } from "../../titles/textTiles";

  interface Props {
    subject: TextTileSubject;
    text: string;
    /** How it moves; `null` when it never does. */
    cycle: TileCycleView | null;
    /** Shows its words whole, without moving. */
    isStill: boolean;
  }

  let { subject, text, cycle, isStill }: Props = $props();

  /** Real pixels for each of the interface's, at most: more is not seen on letters this small. */
  const LARGEST_PIXEL_RATIO = 2;

  let canvas: HTMLCanvasElement | undefined = $state();
  // The grid makes new subjects at each change of its list: the same one is not drawn anew.
  const subjectKey = $derived(JSON.stringify(subject));

  $effect(() => {
    if (!canvas) {
      return;
    }
    const shownCanvas = canvas;
    const ratio = Math.min(window.devicePixelRatio * preferences.interfaceScale, LARGEST_PIXEL_RATIO);
    const width = Math.round(shownCanvas.clientWidth * ratio);
    const height = Math.round(shownCanvas.clientHeight * ratio);
    if (width === 0 || height === 0) {
      return;
    }
    if (shownCanvas.width !== width || shownCanvas.height !== height) {
      shownCanvas.width = width;
      shownCanvas.height = height;
    }
    const context = shownCanvas.getContext("2d");
    const tile = { subject: JSON.parse(subjectKey) as TextTileSubject, text, cycle, isStill, width, height };
    let hide: (() => void) | null = null;
    const observer = new IntersectionObserver((entries) => {
      const isVisible = entries[entries.length - 1]?.isIntersecting ?? false;
      if (isVisible && !hide) {
        hide = textTiles.show({
          ...tile,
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

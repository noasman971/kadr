<!--
  One transition's moving picture, inside a tile of the transition sheet: the
  two pictures of the cut going from one to the other and back
  (`transitions/transitionDrawing.ts`), on the sheet's shared clock while the
  tile is on the screen. Someone who asked for less motion sees it still,
  partway through.
-->
<script lang="ts">
  import { onMount } from "svelte";

  import type { TileClock, LoopMoment } from "$desktop/transitions/tileClock";
  import {
    drawTransition,
    stillProgressOf,
    type TilePair,
    type TileStyle,
  } from "$desktop/transitions/transitionDrawing";

  interface Props {
    style: TileStyle;
    pair: TilePair;
    /** The tile's side in the screen's pixels. */
    side: number;
    clock: TileClock;
    isStill: boolean;
  }

  let { style, pair, side, clock, isStill }: Props = $props();

  let canvas = $state<HTMLCanvasElement | null>(null);
  let isOnScreen = $state(false);

  function draw({ progress, isReturning }: LoopMoment): void {
    const context = canvas?.getContext("2d");
    if (context) {
      const shown = isReturning ? { leaving: pair.arriving, arriving: pair.leaving } : pair;
      drawTransition(context, style, progress, shown, side);
    }
  }

  onMount(() => {
    if (!canvas) {
      return;
    }
    const observer = new IntersectionObserver(([entry]) => (isOnScreen = entry?.isIntersecting ?? false));
    observer.observe(canvas);
    return () => observer.disconnect();
  });

  $effect(() => {
    if (!isOnScreen) {
      return;
    }
    if (isStill) {
      draw({ progress: stillProgressOf(style.kind), isReturning: false });
      return;
    }
    // At rest, the picture is already there: nothing to draw again.
    let drawnKey = "";
    return clock.add((moment) => {
      const key = `${moment.progress} ${moment.isReturning}`;
      if (key !== drawnKey) {
        drawnKey = key;
        draw(moment);
      }
    });
  });
</script>

<canvas bind:this={canvas} width={side} height={side} aria-hidden="true"></canvas>

<style>
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
</style>

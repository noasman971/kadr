<!--
  One transition's moving picture, inside a tile of the Transitions tab: the two
  pictures of the cut going from one to the other and back
  (`transitions/transitionDrawing.ts`), on the tab's shared clock while the tile
  is on the screen. Someone who asked for less motion sees it still, partway
  through, until the pointer is on it.
-->
<script lang="ts">
  import { onMount } from "svelte";

  import type { LoopMoment, TileClock } from "../../transitions/tileClock";
  import {
    drawTransition,
    stillProgressOf,
    type TilePair,
    type TileStyle,
  } from "../../transitions/transitionDrawing";

  interface Props {
    style: TileStyle;
    pair: TilePair;
    /** The side the pictures were made at, in the screen's pixels. */
    side: number;
    clock: TileClock;
    /** Shown partway through, without moving. */
    isStill: boolean;
    /** Stopped where it is for now: the project plays, or the window is hidden. */
    isAtRest: boolean;
  }

  let { style, pair, side, clock, isStill, isAtRest }: Props = $props();

  let canvas = $state<HTMLCanvasElement | null>(null);
  let isOnScreen = $state(false);
  /** What the canvas shows. */
  let shown: LoopMoment | null = null;

  function draw(moment: LoopMoment): void {
    const context = canvas?.getContext("2d");
    if (context) {
      shown = moment;
      const { progress, isReturning } = moment;
      const pictures = isReturning ? { leaving: pair.arriving, arriving: pair.leaving } : pair;
      drawTransition(context, style, progress, pictures, side);
    }
  }

  onMount(() => {
    if (!canvas) {
      return;
    }
    const observer = new IntersectionObserver((entries) => {
      isOnScreen = entries[entries.length - 1]?.isIntersecting ?? false;
    });
    observer.observe(canvas);
    return () => observer.disconnect();
  });

  $effect(() => {
    if (!isOnScreen) {
      return;
    }
    const partway = { progress: stillProgressOf(style.kind), isReturning: false };
    if (isStill || isAtRest) {
      draw(isStill ? partway : (shown ?? partway));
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

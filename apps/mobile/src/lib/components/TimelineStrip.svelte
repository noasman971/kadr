<!--
  A small timeline under the preview: the clip on a ruler, under a playhead
  fixed in the middle. One finger drags the strip (and moves the playhead with
  it); two fingers pinch to zoom.
-->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";

  import { TICKS_PER_SECOND } from "$desktop/time/ticks";

  import {
    distanceBetween,
    rulerStepSeconds,
    ticksAfterStripDrag,
    zoomAfterPinch,
    type TouchPoint,
  } from "../gestures/timelineGestures";
  import { session } from "../state/trialSession.svelte";

  /** Zoom when a video opens: about ten seconds across a phone. */
  const STARTING_PIXELS_PER_SECOND = 40;

  let canvas: HTMLCanvasElement | undefined = $state();
  let pixelsPerSecond = $state(STARTING_PIXELS_PER_SECOND);
  let cssWidth = $state(0);
  let cssHeight = $state(0);
  let resizeObserver: ResizeObserver | null = null;

  const fingers = new Map<number, TouchPoint>();
  type Gesture =
    | { kind: "none" }
    | { kind: "drag"; startX: number; ticksAtStart: number }
    | { kind: "pinch"; distanceAtStart: number; zoomAtStart: number };
  let gesture: Gesture = { kind: "none" };

  const video = $derived(session.video);

  onMount(() => {
    if (!canvas) {
      return;
    }
    resizeObserver = new ResizeObserver(([entry]) => {
      if (entry) {
        cssWidth = entry.contentRect.width;
        cssHeight = entry.contentRect.height;
      }
    });
    resizeObserver.observe(canvas);
  });

  onDestroy(() => resizeObserver?.disconnect());

  $effect(() => {
    draw(session.playheadTicks, pixelsPerSecond, cssWidth, cssHeight, session.video?.durationTicks ?? 0);
  });

  function draw(playheadTicks: number, zoom: number, width: number, height: number, durationTicks: number): void {
    const context = canvas?.getContext("2d");
    if (!canvas || !context || width === 0 || height === 0) {
      return;
    }
    const ratio = window.devicePixelRatio;
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    const colors = getComputedStyle(canvas);
    const color = (name: string) => colors.getPropertyValue(name).trim();
    context.clearRect(0, 0, width, height);

    const centerX = width / 2;
    const xOf = (ticks: number) => centerX + ((ticks - playheadTicks) / TICKS_PER_SECOND) * zoom;
    const rulerHeight = 22;

    // The clip.
    if (durationTicks > 0) {
      const clipLeft = xOf(0);
      const clipRight = xOf(durationTicks);
      context.fillStyle = color("--color-clip-video");
      context.strokeStyle = color("--color-clip-video-edge");
      context.lineWidth = 1;
      context.beginPath();
      context.roundRect(clipLeft, rulerHeight + 6, clipRight - clipLeft, height - rulerHeight - 14, 6);
      context.fill();
      context.stroke();
    }

    // The ruler.
    const step = rulerStepSeconds(zoom);
    const firstSecond = Math.max(0, Math.floor((playheadTicks / TICKS_PER_SECOND - centerX / zoom) / step) * step);
    const lastSecond = Math.min(durationTicks / TICKS_PER_SECOND, playheadTicks / TICKS_PER_SECOND + centerX / zoom);
    context.fillStyle = color("--color-text-muted");
    context.strokeStyle = color("--color-border-strong");
    context.font = `11px ${color("--font-ui") || "sans-serif"}`;
    context.textBaseline = "top";
    for (let second = firstSecond; second <= lastSecond + 1e-9; second += step) {
      const x = xOf(second * TICKS_PER_SECOND);
      context.beginPath();
      context.moveTo(x, 14);
      context.lineTo(x, rulerHeight);
      context.stroke();
      context.fillText(formatRulerLabel(second, step), x + 3, 2);
    }

    // The playhead.
    context.strokeStyle = color("--color-playhead");
    context.lineWidth = 2;
    context.beginPath();
    context.moveTo(centerX, 0);
    context.lineTo(centerX, height);
    context.stroke();
  }

  function formatRulerLabel(second: number, step: number): string {
    const minutes = Math.floor(second / 60);
    const seconds = second - minutes * 60;
    const decimals = step < 1 ? (step < 0.5 ? 2 : 1) : 0;
    return `${minutes}:${seconds.toFixed(decimals).padStart(decimals > 0 ? 3 + decimals : 2, "0")}`;
  }

  function pointOf(event: PointerEvent): TouchPoint {
    return { x: event.clientX, y: event.clientY };
  }

  /** Starts the gesture the fingers now on the strip make. */
  function restartGesture(): void {
    const points = [...fingers.values()];
    const [first, second] = points;
    if (first && second) {
      gesture = { kind: "pinch", distanceAtStart: distanceBetween(first, second), zoomAtStart: pixelsPerSecond };
    } else if (first) {
      gesture = { kind: "drag", startX: first.x, ticksAtStart: session.playheadTicks };
    } else {
      gesture = { kind: "none" };
    }
  }

  function pressFinger(event: PointerEvent): void {
    if (!video || session.isMeasuring) {
      return;
    }
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    fingers.set(event.pointerId, pointOf(event));
    restartGesture();
  }

  function moveFinger(event: PointerEvent): void {
    if (!fingers.has(event.pointerId) || !video) {
      return;
    }
    fingers.set(event.pointerId, pointOf(event));
    if (gesture.kind === "drag") {
      const finger = fingers.get(event.pointerId);
      if (finger) {
        session.seek(
          ticksAfterStripDrag(
            gesture.ticksAtStart,
            finger.x - gesture.startX,
            pixelsPerSecond,
            video.durationTicks,
            TICKS_PER_SECOND,
          ),
        );
      }
    } else if (gesture.kind === "pinch") {
      const [first, second] = [...fingers.values()];
      if (first && second) {
        pixelsPerSecond = zoomAfterPinch(gesture.zoomAtStart, gesture.distanceAtStart, distanceBetween(first, second));
      }
    }
  }

  function liftFinger(event: PointerEvent): void {
    fingers.delete(event.pointerId);
    restartGesture();
  }
</script>

<canvas
  class="strip"
  bind:this={canvas}
  aria-label="Timeline: drag to move the playhead, pinch to zoom"
  onpointerdown={pressFinger}
  onpointermove={moveFinger}
  onpointerup={liftFinger}
  onpointercancel={liftFinger}
></canvas>

<style>
  .strip {
    display: block;
    width: 100%;
    height: var(--strip-height);
    touch-action: none;
    background: var(--color-bg-panel);
    border-top: 1px solid var(--color-border);
    border-bottom: 1px solid var(--color-border);
  }
</style>

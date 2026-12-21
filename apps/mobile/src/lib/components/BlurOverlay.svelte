<!--
  The blur tool's layer over the preview (phase 9j, decision record 0140),
  laid over the picture with the canvas's own size as its `viewBox`, so that
  it is fitted like the frame (`object-fit: contain`, SVG's default `meet`).
  While a box is drawn, a finger draws it, moves it from inside or resizes it
  by a corner; a tap without a drag gives a box around the tap. The clip's
  other blurs show as outlines, dashed where their tracker was unsure. The box
  is kept in the source video's pixels (`blur/blurGestures.ts`).
-->
<script lang="ts">
  import { untrack } from "svelte";

  import { regionCorners, type Point } from "$desktop/blur/sourceMapping";

  import {
    boxAroundTap,
    CORNER_REACH_IN_CSS_PIXELS,
    gestureStartingAt,
    regionDuringGesture,
    sourcePixelsPerCanvasPixel,
    sourcePointOf,
    type BoxGesture,
  } from "../blur/blurGestures";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  /** A finger that moved less than this (CSS pixels) tapped. */
  const TAP_DISTANCE_IN_CSS_PIXELS = 8;
  /** Corner handles' radius, in CSS pixels. */
  const HANDLE_RADIUS_IN_CSS_PIXELS = 9;

  const tool = editorSession.blur;
  const settings = $derived(editorSession.view?.settings ?? null);
  const overlay = $derived(tool.overlay);
  const phase = $derived(tool.state.phase);

  let surface: SVGSVGElement | undefined = $state();
  /** The finger drawing, and where it went down (screen pixels). */
  let finger: { pointerId: number; gesture: BoxGesture; startX: number; startY: number; moved: boolean } | null = null;
  /** Screen pixels per canvas pixel, measured when a finger goes down and on every frame drawn. */
  let screenScale = $state(1);

  // Where the clip is changes with the playhead and the project; not with an
  // analysis's progress, which changes the tool's state every 150 ms.
  $effect(() => {
    void editorSession.playheadTicks;
    void editorSession.view?.revision;
    void tool.clipId;
    if (phase === "sheet" || phase === "drawing") {
      untrack(() => void tool.refreshOverlay());
    }
  });

  $effect(() => {
    void editorSession.previewArea;
    measureScale();
  });

  const otherBoxes = $derived.by(() => {
    if (!overlay || tool.state.phase !== "drawing") {
      return [];
    }
    const corrected = tool.state.correctedEffectId;
    return overlay.blurBoxes
      .filter((box) => box.effectId !== corrected && box.isEnabled && box.isHidingHere)
      .map((box) => ({
        key: box.effectId,
        points: pointsOf(regionCorners(box.region, overlay.sourceToCanvas)),
        isUnsure: box.confidence !== "confident",
      }));
  });

  const drawn = $derived.by(() => {
    const region = tool.region;
    if (!overlay || !region || tool.state.phase !== "drawing") {
      return null;
    }
    const corners = regionCorners(region, overlay.sourceToCanvas);
    return { points: pointsOf(corners), corners };
  });

  function pointsOf(corners: Point[]): string {
    return corners.map((corner) => `${corner.x},${corner.y}`).join(" ");
  }

  function measureScale(): void {
    const matrix = surface?.getScreenCTM();
    if (matrix && matrix.a > 0) {
      screenScale = matrix.a;
    }
  }

  /** The canvas point under a finger. */
  function canvasPointOf(event: PointerEvent): Point | null {
    const matrix = surface?.getScreenCTM()?.inverse();
    if (!matrix) {
      return null;
    }
    return {
      x: matrix.a * event.clientX + matrix.c * event.clientY + matrix.e,
      y: matrix.b * event.clientX + matrix.d * event.clientY + matrix.f,
    };
  }

  function sourcePointUnder(event: PointerEvent): Point | null {
    const point = canvasPointOf(event);
    return overlay && point ? sourcePointOf(overlay, point) : null;
  }

  function fingerDown(event: PointerEvent): void {
    if (!tool.isDrawing || !overlay || finger) {
      return;
    }
    measureScale();
    const start = sourcePointUnder(event);
    if (!start) {
      return;
    }
    event.preventDefault();
    surface?.setPointerCapture(event.pointerId);
    const reach = (CORNER_REACH_IN_CSS_PIXELS / screenScale) * sourcePixelsPerCanvasPixel(overlay);
    finger = {
      pointerId: event.pointerId,
      gesture: gestureStartingAt(start, tool.region, reach),
      startX: event.clientX,
      startY: event.clientY,
      moved: false,
    };
  }

  function fingerMove(event: PointerEvent): void {
    if (!finger || event.pointerId !== finger.pointerId || !overlay) {
      return;
    }
    const moved = Math.hypot(event.clientX - finger.startX, event.clientY - finger.startY) >= TAP_DISTANCE_IN_CSS_PIXELS;
    finger.moved = finger.moved || moved;
    const point = sourcePointUnder(event);
    if (finger.moved && point) {
      tool.setRegion(regionDuringGesture(finger.gesture, point, overlay));
    }
  }

  function fingerUp(event: PointerEvent): void {
    if (!finger || event.pointerId !== finger.pointerId) {
      return;
    }
    const { gesture, moved } = finger;
    finger = null;
    // A tap away from the box puts a box around it; a tap on the box leaves it.
    if (!moved && gesture.kind === "draw" && overlay) {
      tool.setRegion(boxAroundTap(gesture.start, overlay));
    }
  }

  function fingerCancelled(event: PointerEvent): void {
    if (finger && event.pointerId === finger.pointerId) {
      finger = null;
    }
  }
</script>

{#if settings && tool.state.phase === "drawing"}
  <svg
    bind:this={surface}
    class="surface"
    class:inactive={!overlay}
    viewBox="0 0 {settings.canvasWidth} {settings.canvasHeight}"
    role="application"
    aria-label={translate("blur.box")}
    onpointerdown={fingerDown}
    onpointermove={fingerMove}
    onpointerup={fingerUp}
    onpointercancel={fingerCancelled}
  >
    {#each otherBoxes as box (box.key)}
      <polygon class="other" class:unsure={box.isUnsure} points={box.points} vector-effect="non-scaling-stroke" />
    {/each}
    {#if drawn}
      <polygon class="box" points={drawn.points} vector-effect="non-scaling-stroke" />
      {#each drawn.corners as corner, index (index)}
        <circle class="handle" cx={corner.x} cy={corner.y} r={HANDLE_RADIUS_IN_CSS_PIXELS / screenScale} vector-effect="non-scaling-stroke" />
      {/each}
    {/if}
  </svg>
{/if}

<style>
  .surface {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    /* The finger draws: no scroll, no zoom. */
    touch-action: none;
  }

  .surface.inactive {
    pointer-events: none;
  }

  .box {
    fill: var(--color-over-video-fill);
    stroke: var(--color-over-video);
    stroke-width: 2;
    filter: drop-shadow(0 0 1px var(--color-over-video-shadow));
  }

  .other {
    fill: none;
    stroke: var(--color-over-video);
    stroke-width: 1.5;
    opacity: 0.7;
  }

  .other.unsure {
    stroke: var(--color-over-video-unsure);
    stroke-dasharray: 6 4;
  }

  .handle {
    fill: var(--color-over-video);
    stroke: var(--color-over-video-shadow);
    stroke-width: 1;
  }
</style>

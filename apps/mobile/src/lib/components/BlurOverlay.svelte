<!--
  The blur tool's layer over the preview (phase 9j, decision record 0140),
  laid over the picture: its `viewBox` is the part of the canvas the preview
  shows. Two fingers zoom into the picture and move it (decision record 0149),
  and so does the button in the corner, which goes closer on the box.
  While a box is drawn, a finger draws it, moves it from inside or resizes it
  by a corner; a tap without a drag gives a box around the tap. The clip's
  other blurs show as outlines, dashed where their tracker was unsure. The box
  is kept in the source video's pixels (`blur/blurGestures.ts`).
-->
<script lang="ts">
  import { onDestroy, untrack } from "svelte";

  import type { SourceRegion } from "$desktop/api/types";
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
  import { formatNumber, translate } from "../i18n/translate";
  import { fittedScale, nextZoomStep, shownPart, zoomAfterPinch, type Pinch, type PreviewZoom, type Size } from "../preview/previewZoom";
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
  /** The fingers on the picture, in CSS pixels from the preview's corner. */
  const fingers = new Map<number, Point>();
  /** The finger drawing (or, on a zoomed picture, moving it), where it went down and the box as it was then. */
  let finger: {
    pointerId: number;
    gesture: BoxGesture;
    start: Point;
    moved: boolean;
    regionAtStart: SourceRegion | null;
    zoomAtStart: PreviewZoom | null;
  } | null = null;
  /** Two fingers zooming: what they started from. Kept until every finger is off, so that the last one draws nothing. */
  let pinch: { zoomAtStart: PreviewZoom | null; before: Pinch } | null = null;

  const zoom = $derived(editorSession.previewZoom);
  const canvas = $derived<Size | null>(settings ? { width: settings.canvasWidth, height: settings.canvasHeight } : null);
  /** The preview's size in CSS pixels, once it is on the screen. */
  const area = $derived.by<Size | null>(() => {
    const { cssWidth, cssHeight } = editorSession.previewArea;
    return cssWidth > 0 && cssHeight > 0 ? { width: cssWidth, height: cssHeight } : null;
  });
  const viewBox = $derived.by(() => {
    if (!canvas || !area) {
      return null;
    }
    const part = shownPart(zoom, area, canvas);
    return `${part.left} ${part.top} ${part.width} ${part.height}`;
  });
  /** Screen pixels per canvas pixel. */
  const screenScale = $derived(canvas && area ? fittedScale(area, canvas) * (zoom?.scale ?? 1) : 1);

  // The whole picture again once the box is placed.
  $effect(() => {
    if (phase !== "drawing") {
      untrack(showWholePicture);
    }
  });
  onDestroy(showWholePicture);

  function showWholePicture(): void {
    fingers.clear();
    finger = null;
    pinch = null;
    editorSession.zoomPreview(null, true);
  }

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

  /** Where a finger is, in CSS pixels from the preview's corner. */
  function areaPointOf(event: PointerEvent): Point {
    const corner = surface?.getBoundingClientRect();
    return { x: event.clientX - (corner?.left ?? 0), y: event.clientY - (corner?.top ?? 0) };
  }

  /** The first two fingers, as a pinch. */
  function pinchNow(): Pinch | null {
    const [first, second] = [...fingers.values()];
    return first && second
      ? { middle: { x: (first.x + second.x) / 2, y: (first.y + second.y) / 2 }, distance: Math.hypot(second.x - first.x, second.y - first.y) }
      : null;
  }

  function startPinch(): void {
    const before = pinchNow();
    if (before) {
      pinch = { zoomAtStart: zoom, before };
    }
  }

  function fingerDown(event: PointerEvent): void {
    if (!tool.isDrawing) {
      return;
    }
    event.preventDefault();
    surface?.setPointerCapture(event.pointerId);
    fingers.set(event.pointerId, areaPointOf(event));
    if (fingers.size > 1) {
      // The first finger was not drawing: the box goes back to where it was.
      if (finger) {
        tool.setRegion(finger.regionAtStart);
        finger = null;
      }
      startPinch();
      return;
    }
    const start = sourcePointUnder(event);
    if (!start || !overlay) {
      return;
    }
    const reach = (CORNER_REACH_IN_CSS_PIXELS / screenScale) * sourcePixelsPerCanvasPixel(overlay);
    finger = {
      pointerId: event.pointerId,
      gesture: gestureStartingAt(start, tool.region, reach),
      start: areaPointOf(event),
      moved: false,
      regionAtStart: tool.region,
      zoomAtStart: zoom,
    };
  }

  function fingerMove(event: PointerEvent): void {
    if (!fingers.has(event.pointerId)) {
      return;
    }
    const place = areaPointOf(event);
    fingers.set(event.pointerId, place);
    if (pinch) {
      const now = pinchNow();
      if (now && area && canvas) {
        editorSession.zoomPreview(zoomAfterPinch(pinch.zoomAtStart, area, canvas, pinch.before, now), false);
      }
      return;
    }
    if (!finger || event.pointerId !== finger.pointerId || !overlay) {
      return;
    }
    finger.moved = finger.moved || Math.hypot(place.x - finger.start.x, place.y - finger.start.y) >= TAP_DISTANCE_IN_CSS_PIXELS;
    if (!finger.moved) {
      return;
    }
    if (movesPicture(finger)) {
      if (area && canvas) {
        const still = { distance: 1 };
        const moved = zoomAfterPinch(finger.zoomAtStart, area, canvas, { middle: finger.start, ...still }, { middle: place, ...still });
        editorSession.zoomPreview(moved, false);
      }
      return;
    }
    const point = sourcePointUnder(event);
    if (point) {
      tool.setRegion(regionDuringGesture(finger.gesture, point, overlay));
    }
  }

  /** Beside the box of a zoomed picture, a finger moves the picture: it would lose the box by drawing another. */
  function movesPicture({ gesture, regionAtStart, zoomAtStart }: NonNullable<typeof finger>): boolean {
    return gesture.kind === "draw" && regionAtStart !== null && zoomAtStart !== null;
  }

  function fingerUp(event: PointerEvent): void {
    if (!fingers.delete(event.pointerId)) {
      return;
    }
    if (pinch) {
      if (fingers.size > 1) {
        startPinch();
      } else if (fingers.size === 0) {
        pinch = null;
        editorSession.zoomPreview(zoom, true);
      }
      return;
    }
    if (!finger || event.pointerId !== finger.pointerId) {
      return;
    }
    const { gesture, moved } = finger;
    finger = null;
    // A tap away from the box puts a box around it; a tap on the box leaves it.
    if (!moved && gesture.kind === "draw" && overlay) {
      tool.setRegion(boxAroundTap(gesture.start, overlay, zoom?.scale ?? 1));
    }
  }

  function fingerCancelled(event: PointerEvent): void {
    if (finger && event.pointerId === finger.pointerId) {
      finger = null;
    }
    fingerUp(event);
  }

  /** The button in the corner: closer on the box (on the middle without one), then the whole picture again. */
  function goCloser(): void {
    if (!area || !canvas) {
      return;
    }
    const middleOfPicture = zoom?.centre ?? { x: canvas.width / 2, y: canvas.height / 2 };
    const centre = drawn ? middleOfCorners(drawn.corners) : middleOfPicture;
    editorSession.zoomPreview(nextZoomStep(zoom, area, canvas, centre), true);
  }

  function middleOfCorners(corners: Point[]): Point {
    const sum = corners.reduce((total, corner) => ({ x: total.x + corner.x, y: total.y + corner.y }), { x: 0, y: 0 });
    return { x: sum.x / corners.length, y: sum.y / corners.length };
  }
</script>

{#if viewBox && tool.state.phase === "drawing"}
  <svg
    bind:this={surface}
    class="surface"
    {viewBox}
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
  <button class="zoom" type="button" aria-label={translate("blur.zoom", { zoom: formatNumber(zoom?.scale ?? 1, 1) })} onclick={goCloser}>
    <span>{formatNumber(zoom?.scale ?? 1, 1)}×</span>
  </button>
{/if}

<style>
  .surface {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    /* The fingers draw and zoom: the page does not scroll. */
    touch-action: none;
  }

  /* The finger's target is larger than what is drawn. */
  .zoom {
    position: absolute;
    right: 6px;
    bottom: 6px;
    display: grid;
    place-items: center;
    width: var(--touch-target);
    height: var(--touch-target);
    padding: 0;
    border: none;
    background: none;
  }

  .zoom span {
    min-width: 40px;
    padding: 6px 8px;
    border-radius: 16px;
    background: rgb(0 0 0 / 0.55);
    color: var(--color-over-video);
    font-size: var(--font-size-label);
    font-weight: var(--font-weight-semibold);
    font-variant-numeric: tabular-nums;
    text-align: center;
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

<!--
  The clip's picture over the preview while the picture tool works on it (phase
  9n, decision record 0153), with the canvas's size as its `viewBox`: while it
  crops, a handle in the middle of each edge crops that side; while it picks
  the chroma key's colour, a tap reads the clip's own colour there. Moving and
  turning a clip is `PlaceOverlay`'s.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipOverlay, CropView } from "$desktop/api/types";
  import { applyMatrix, invertMatrix, type AffineMatrix, type Point } from "$desktop/blur/sourceMapping";

  import { cropAfterEdgeDrag, type CropEdge } from "../editing/pictureSettings";
  import { swallowClickAfterLift } from "../gestures/ghostClick";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { placedClip } from "../state/canvasElements";
  import { editorSession } from "../state/editorSession.svelte";

  /** A finger that moved less than this (CSS pixels) tapped. */
  const TAP_DISTANCE_IN_CSS_PIXELS = 8;
  /** A finger this close to a crop handle (CSS pixels) holds it. */
  const HANDLE_REACH_IN_CSS_PIXELS = 36;
  /** A crop handle's radius on the screen (CSS pixels). */
  const HANDLE_RADIUS_IN_CSS_PIXELS = 9;
  const CROP_EDGES: CropEdge[] = ["left", "top", "right", "bottom"];

  const tool = editorSession.picture;
  const settings = $derived(editorSession.view?.settings ?? null);
  /** What a finger does here: crop, pick the key colour, or nothing. */
  const mode = $derived.by<"crop" | "pick" | null>(() => {
    if (editorSession.isPlaying) {
      return null;
    }
    if (tool.phase === "cropping") {
      return "crop";
    }
    return tool.phase === "pickingKey" ? "pick" : null;
  });
  const clip = $derived(mode ? tool.clip : null);

  let surface: SVGSVGElement | undefined = $state();
  /** Screen pixels per canvas pixel. */
  let screenScale = $state(1);

  // Where the clip is changes with the playhead and the project.
  $effect(() => {
    void editorSession.playheadTicks;
    void editorSession.view?.revision;
    void clip?.id;
    void mode;
    if (mode) {
      untrack(() => void tool.refreshOverlay());
    }
  });

  $effect(() => {
    void editorSession.previewArea;
    void mode;
    measureScale();
  });

  const overlay = $derived(tool.overlay && clip && tool.overlay.clipId === clip.id ? tool.overlay : null);

  /** A finger holding a crop handle. */
  interface CropGesture {
    pointerId: number;
    edge: CropEdge;
    cropAtStart: CropView;
    /** Where the finger went down, in source pixels. */
    sourceAtStart: Point;
    canvasToSource: AffineMatrix;
    crop: CropView;
  }

  let gesture: CropGesture | null = null;
  /** The crop shown while a handle moves. */
  let draggedCrop = $state<CropView | null>(null);
  /** A finger down while picking: a tap there. */
  let tapStart: { pointerId: number; point: Point } | null = null;

  /** The outline's corners, in canvas pixels. */
  const corners = $derived.by(() => {
    if (!overlay || !clip) {
      return null;
    }
    if (draggedCrop) {
      const { sourceWidth: width, sourceHeight: height } = overlay;
      const left = draggedCrop.left * width;
      const top = draggedCrop.top * height;
      const right = width - draggedCrop.right * width;
      const bottom = height - draggedCrop.bottom * height;
      return [
        { x: left, y: top },
        { x: right, y: top },
        { x: right, y: bottom },
        { x: left, y: bottom },
      ].map((corner) => applyMatrix(overlay.sourceToCanvas, corner));
    }
    const visible = placedClip(overlay);
    return [
      { x: 0, y: 0 },
      { x: visible.width, y: 0 },
      { x: visible.width, y: visible.height },
      { x: 0, y: visible.height },
    ].map((corner) => applyMatrix(visible.matrix, corner));
  });
  const outline = $derived(corners ? corners.map((corner) => `${corner.x},${corner.y}`).join(" ") : null);
  /** The middle of each edge of the outline: left, top, right, bottom. */
  const handles = $derived.by(() => {
    if (!corners || mode !== "crop") {
      return [];
    }
    const [topLeft, topRight, bottomRight, bottomLeft] = corners as [Point, Point, Point, Point];
    const middle = (first: Point, second: Point): Point => ({ x: (first.x + second.x) / 2, y: (first.y + second.y) / 2 });
    return [
      { edge: "left" as const, point: middle(topLeft, bottomLeft) },
      { edge: "top" as const, point: middle(topLeft, topRight) },
      { edge: "right" as const, point: middle(topRight, bottomRight) },
      { edge: "bottom" as const, point: middle(bottomLeft, bottomRight) },
    ];
  });

  function measureScale(): void {
    const matrix = surface?.getScreenCTM();
    if (matrix && matrix.a > 0) {
      screenScale = matrix.a;
    }
  }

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

  function fingerDown(event: PointerEvent): void {
    const point = canvasPointOf(event);
    if (!point || !editorSession.view) {
      return;
    }
    event.preventDefault();
    surface?.setPointerCapture(event.pointerId);
    measureScale();
    if (mode === "pick") {
      tapStart = { pointerId: event.pointerId, point: { x: event.clientX, y: event.clientY } };
      return;
    }
    if (overlay) {
      startCrop(event.pointerId, point, overlay);
    }
  }

  function startCrop(pointerId: number, point: Point, clipOverlay: ClipOverlay): void {
    const canvasToSource = invertMatrix(clipOverlay.sourceToCanvas);
    const reach = HANDLE_REACH_IN_CSS_PIXELS / screenScale;
    const nearest = handles
      .map((handle) => ({ handle, distance: Math.hypot(handle.point.x - point.x, handle.point.y - point.y) }))
      .sort((first, second) => first.distance - second.distance)[0];
    if (!canvasToSource || !nearest || nearest.distance > reach || !clip || gesture) {
      return;
    }
    gesture = {
      pointerId,
      edge: nearest.handle.edge,
      cropAtStart: { ...clip.crop },
      sourceAtStart: applyMatrix(canvasToSource, point),
      canvasToSource,
      crop: { ...clip.crop },
    };
    draggedCrop = { ...clip.crop };
  }

  function fingerMove(event: PointerEvent): void {
    const point = canvasPointOf(event);
    if (!gesture || !point || !overlay || event.pointerId !== gesture.pointerId) {
      return;
    }
    const source = applyMatrix(gesture.canvasToSource, point);
    const movedX = (source.x - gesture.sourceAtStart.x) / overlay.sourceWidth;
    const movedY = (source.y - gesture.sourceAtStart.y) / overlay.sourceHeight;
    const moved = { left: movedX, right: -movedX, top: movedY, bottom: -movedY }[gesture.edge];
    gesture.crop = cropAfterEdgeDrag(gesture.cropAtStart, gesture.edge, moved);
    draggedCrop = gesture.crop;
  }

  async function fingerUp(event: PointerEvent): Promise<void> {
    if (tapStart && event.pointerId === tapStart.pointerId) {
      const travelled = Math.hypot(event.clientX - tapStart.point.x, event.clientY - tapStart.point.y);
      tapStart = null;
      if (travelled < TAP_DISTANCE_IN_CSS_PIXELS) {
        tapped(event);
      }
      return;
    }
    if (gesture?.pointerId === event.pointerId) {
      const finished = gesture;
      gesture = null;
      await tool.crop(finished.cropAtStart, finished.crop);
      if (gesture === null) {
        draggedCrop = null;
      }
    }
  }

  /** A tap picks the key colour. */
  function tapped(event: PointerEvent): void {
    const point = canvasPointOf(event);
    if (!overlay) {
      editorSession.failure = translateDesktopText("chromaKey.playheadOutside");
      return;
    }
    const canvasToSource = invertMatrix(overlay.sourceToCanvas);
    if (!point || !canvasToSource) {
      return;
    }
    const source = applyMatrix(canvasToSource, point);
    // The picture's sheet comes back under the finger's click.
    swallowClickAfterLift(window, { x: event.clientX, y: event.clientY });
    const [left, top, right, bottom] = overlay.visibleSource;
    if (source.x < left || source.x > right || source.y < top || source.y > bottom) {
      editorSession.notice = translate("picture.keyMissed");
      return;
    }
    void tool.pickKeyColorAt(source.x, source.y);
  }

  function fingerCancelled(event: PointerEvent): void {
    if (tapStart?.pointerId === event.pointerId) {
      tapStart = null;
    }
    if (gesture?.pointerId === event.pointerId) {
      gesture = null;
      draggedCrop = null;
    }
  }
</script>

{#if settings && mode}
  <svg
    bind:this={surface}
    class="surface"
    class:picking={mode === "pick"}
    viewBox="0 0 {settings.canvasWidth} {settings.canvasHeight}"
    role="application"
    aria-label={translate("picture.onPicture")}
    onpointerdown={fingerDown}
    onpointermove={fingerMove}
    onpointerup={(event) => void fingerUp(event)}
    onpointercancel={fingerCancelled}
  >
    {#if outline && mode !== "pick"}
      <polygon class="box" points={outline} vector-effect="non-scaling-stroke" />
    {/if}
    {#each handles as handle (handle.edge)}
      <circle
        class="handle"
        data-edge={handle.edge}
        cx={handle.point.x}
        cy={handle.point.y}
        r={HANDLE_RADIUS_IN_CSS_PIXELS / screenScale}
        vector-effect="non-scaling-stroke"
      />
    {/each}
  </svg>
{/if}

<style>
  .surface {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    /* Fingers crop the picture or point at a colour: no scroll, no zoom. */
    touch-action: none;
  }

  .surface.picking {
    cursor: crosshair;
  }

  .box {
    fill: none;
    stroke: var(--color-over-video);
    stroke-width: 2;
    filter: drop-shadow(0 0 1px var(--color-over-video-shadow));
  }

  .handle {
    fill: var(--color-over-video);
    stroke: var(--color-over-video-shadow);
    stroke-width: 2;
  }
</style>

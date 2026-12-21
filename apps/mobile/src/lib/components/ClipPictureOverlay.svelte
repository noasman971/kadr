<!--
  The selected clip's picture over the preview (phase 9n, decision record
  0153), laid over the picture with the canvas's size as its `viewBox`, like
  the title's box. With no sheet open, one finger moves the picture and two
  pinch it larger or smaller and turn it; the change is sent when the fingers
  lift, as one undo step (a keyframe at the playhead when the clip is
  animated). While the picture tool crops, a handle in the middle of each
  edge crops that side; while it picks the chroma key's colour, a tap reads
  the clip's own colour there.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipOverlay, CropView } from "$desktop/api/types";
  import { applyMatrix, invertMatrix, type AffineMatrix, type Point } from "$desktop/blur/sourceMapping";

  import { cropAfterEdgeDrag, type CropEdge } from "../editing/pictureSettings";
  import { swallowClickAfterLift } from "../gestures/ghostClick";
  import {
    isOnPicture,
    matrixAfterChange,
    pictureCentre,
    pictureValuesAt,
    valuesAfterMove,
    valuesAfterPinch,
    type PictureValues,
  } from "../gestures/pictureGestures";
  import { translate, translateDesktopText } from "../i18n/translate";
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
  /** What a finger does here: move and pinch, crop, pick the key colour, or nothing. */
  const mode = $derived.by<"place" | "crop" | "pick" | null>(() => {
    if (editorSession.isPlaying) {
      return null;
    }
    if (tool.phase === "cropping") {
      return "crop";
    }
    if (tool.phase === "pickingKey") {
      return "pick";
    }
    const nothingElseOpen =
      tool.phase === "closed" &&
      editorSession.blur.state.phase === "closed" &&
      editorSession.title.sheet === "closed" &&
      editorSession.transition.target === null &&
      !editorSession.clipMenu.isOpen &&
      !editorSession.format.isOpen;
    return nothingElseOpen && tool.selectedPictureClip ? "place" : null;
  });
  const clip = $derived(mode === "place" ? tool.selectedPictureClip : mode ? tool.clip : null);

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

  /** The visible part of the source, drawn from its corner: what the fingers hold. */
  interface VisiblePicture {
    matrix: AffineMatrix;
    width: number;
    height: number;
  }

  function visiblePictureOf(clipOverlay: ClipOverlay): VisiblePicture {
    const [left, top, right, bottom] = clipOverlay.visibleSource;
    const [a, b, c, d, e, f] = clipOverlay.sourceToCanvas;
    return {
      matrix: [a, b, c, d, a * left + c * top + e, b * left + d * top + f],
      width: Math.max(right - left, 1),
      height: Math.max(bottom - top, 1),
    };
  }

  /** The fingers on the picture and what they started from. */
  interface PlaceGesture {
    kind: "place";
    clipId: number;
    atStart: PictureValues;
    matrixAtStart: AffineMatrix;
    centre: Point;
    fingers: Map<number, Point>;
    base: { values: PictureValues; points: Point[] };
    values: PictureValues;
    firstScreenPoint: Point;
    moved: boolean;
  }

  /** A finger holding a crop handle. */
  interface CropGesture {
    kind: "crop";
    pointerId: number;
    edge: CropEdge;
    cropAtStart: CropView;
    /** Where the finger went down, in source pixels. */
    sourceAtStart: Point;
    canvasToSource: AffineMatrix;
    crop: CropView;
  }

  let gesture: PlaceGesture | CropGesture | null = null;
  /** The box drawn while fingers move, and after they lift until the edit's answer. */
  let draggedMatrix = $state<AffineMatrix | null>(null);
  /** The crop shown while a handle moves. */
  let draggedCrop = $state<CropView | null>(null);
  /** A finger down beside the picture, or anywhere while picking: a tap there. */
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
    const visible = visiblePictureOf(overlay);
    const matrix = draggedMatrix ?? visible.matrix;
    return [
      { x: 0, y: 0 },
      { x: visible.width, y: 0 },
      { x: visible.width, y: visible.height },
      { x: 0, y: visible.height },
    ].map((corner) => applyMatrix(matrix, corner));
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
    if (!overlay || !clip) {
      return;
    }
    if (mode === "crop") {
      startCrop(event.pointerId, point, overlay);
      return;
    }
    if (gesture?.kind === "place") {
      gesture.fingers.set(event.pointerId, point);
      rebase(gesture);
      return;
    }
    const visible = visiblePictureOf(overlay);
    const reach = HANDLE_RADIUS_IN_CSS_PIXELS / screenScale / (Math.hypot(visible.matrix[0], visible.matrix[1]) || 1);
    if (!isOnPicture(visible.matrix, visible.width, visible.height, point, reach)) {
      tapStart = { pointerId: event.pointerId, point: { x: event.clientX, y: event.clientY } };
      return;
    }
    const atStart = pictureValuesAt(clip, editorSession.playheadTicks);
    gesture = {
      kind: "place",
      clipId: clip.id,
      atStart,
      matrixAtStart: visible.matrix,
      centre: pictureCentre(visible.matrix, visible.width, visible.height),
      fingers: new Map([[event.pointerId, point]]),
      base: { values: atStart, points: [point] },
      values: atStart,
      firstScreenPoint: { x: event.clientX, y: event.clientY },
      moved: false,
    };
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
      kind: "crop",
      pointerId,
      edge: nearest.handle.edge,
      cropAtStart: { ...clip.crop },
      sourceAtStart: applyMatrix(canvasToSource, point),
      canvasToSource,
      crop: { ...clip.crop },
    };
    draggedCrop = { ...clip.crop };
  }

  /** Another finger came or went: the gesture goes on from where the picture is now. */
  function rebase(current: PlaceGesture): void {
    current.base = { values: current.values, points: [...current.fingers.values()].slice(0, 2) };
  }

  function fingerMove(event: PointerEvent): void {
    const point = canvasPointOf(event);
    if (!gesture || !point || !settings) {
      return;
    }
    if (gesture.kind === "crop") {
      if (event.pointerId === gesture.pointerId && overlay) {
        const source = applyMatrix(gesture.canvasToSource, point);
        const movedX = (source.x - gesture.sourceAtStart.x) / overlay.sourceWidth;
        const movedY = (source.y - gesture.sourceAtStart.y) / overlay.sourceHeight;
        const moved = { left: movedX, right: -movedX, top: movedY, bottom: -movedY }[gesture.edge];
        gesture.crop = cropAfterEdgeDrag(gesture.cropAtStart, gesture.edge, moved);
        draggedCrop = gesture.crop;
      }
      return;
    }
    if (!gesture.fingers.has(event.pointerId)) {
      return;
    }
    gesture.fingers.set(event.pointerId, point);
    const travelled = Math.hypot(event.clientX - gesture.firstScreenPoint.x, event.clientY - gesture.firstScreenPoint.y);
    gesture.moved = gesture.moved || travelled >= TAP_DISTANCE_IN_CSS_PIXELS || gesture.fingers.size > 1;
    if (!gesture.moved) {
      return;
    }
    const [first, second] = [...gesture.fingers.values()];
    const base = gesture.base;
    const [baseFirst, baseSecond] = base.points;
    if (!first || !baseFirst) {
      return;
    }
    let values: PictureValues;
    if (second && baseSecond) {
      const pinched = valuesAfterPinch(base.values, [baseFirst, baseSecond], [first, second], true);
      const now = middle(first, second);
      const before = middle(baseFirst, baseSecond);
      values = valuesAfterMove(pinched, { x: now.x - before.x, y: now.y - before.y }, settings.canvasWidth, settings.canvasHeight);
    } else {
      const moved = { x: first.x - baseFirst.x, y: first.y - baseFirst.y };
      values = valuesAfterMove(base.values, moved, settings.canvasWidth, settings.canvasHeight);
    }
    gesture.values = values;
    draggedMatrix = matrixAfterChange(gesture.matrixAtStart, gesture.centre, gesture.atStart, values);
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
    if (!gesture) {
      return;
    }
    if (gesture.kind === "crop") {
      if (event.pointerId === gesture.pointerId) {
        const finished = gesture;
        gesture = null;
        await tool.crop(finished.cropAtStart, finished.crop);
        if (gesture === null) {
          draggedCrop = null;
        }
      }
      return;
    }
    if (!gesture.fingers.has(event.pointerId)) {
      return;
    }
    gesture.fingers.delete(event.pointerId);
    if (gesture.fingers.size > 0) {
      rebase(gesture);
      return;
    }
    const finished = gesture;
    gesture = null;
    if (!finished.moved) {
      draggedMatrix = null;
      return;
    }
    await tool.place(finished.clipId, finished.atStart, finished.values);
    await tool.refreshOverlay();
    if (gesture === null) {
      draggedMatrix = null;
    }
  }

  /** A tap: picks the key colour while picking; beside the picture, lets the clip go. */
  function tapped(event: PointerEvent): void {
    if (mode !== "pick") {
      editorSession.select(null);
      return;
    }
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
    if (gesture?.kind === "crop" && gesture.pointerId === event.pointerId) {
      gesture = null;
      draggedCrop = null;
    } else if (gesture?.kind === "place" && gesture.fingers.has(event.pointerId)) {
      gesture = null;
      draggedMatrix = null;
    }
  }

  function middle(first: Point, second: Point): Point {
    return { x: (first.x + second.x) / 2, y: (first.y + second.y) / 2 };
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
      <polygon class="box" class:cropping={mode === "crop"} points={outline} vector-effect="non-scaling-stroke" />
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
    /* Fingers move, pinch and crop the picture: no scroll, no zoom. */
    touch-action: none;
  }

  .surface.picking {
    cursor: crosshair;
  }

  .box {
    fill: none;
    stroke: var(--color-over-video);
    stroke-width: 2;
    stroke-dasharray: 8 5;
    filter: drop-shadow(0 0 1px var(--color-over-video-shadow));
  }

  .box.cropping {
    stroke-dasharray: none;
  }

  .handle {
    fill: var(--color-over-video);
    stroke: var(--color-accent);
    stroke-width: 2;
  }
</style>

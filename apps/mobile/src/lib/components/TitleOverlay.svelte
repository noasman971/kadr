<!--
  The selected title's box over the preview (phase 9l, decision record 0150),
  laid over the picture with the canvas's size as its `viewBox`, like the
  blur tool's layer. One finger on the title moves it; two fingers pinch it
  larger or smaller and turn it. The box follows the fingers, and the change
  is sent when they lift, as one undo step (a keyframe at the playhead when
  the title is animated). A tap on the title opens its words; a tap beside it
  lets it go.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import { applyMatrix, type AffineMatrix, type Point } from "$desktop/blur/sourceMapping";

  import {
    isOnPicture,
    matrixAfterChange,
    pictureCentre,
    pictureValuesAt,
    valuesAfterMove,
    valuesAfterPinch,
    type PictureValues,
  } from "../gestures/pictureGestures";
  import { translate } from "../i18n/translate";
  import { swallowClickAfterLift } from "../gestures/ghostClick";
  import { editorSession } from "../state/editorSession.svelte";

  /** A finger that moved less than this (CSS pixels) tapped. */
  const TAP_DISTANCE_IN_CSS_PIXELS = 8;
  /** A finger this close to the title (CSS pixels) is on it: titles can be thin. */
  const REACH_IN_CSS_PIXELS = 20;

  const tool = editorSession.title;
  const settings = $derived(editorSession.view?.settings ?? null);
  const selected = $derived(tool.selected);
  const isShown = $derived(
    selected !== null && !editorSession.isPlaying && tool.sheet === "closed" && editorSession.blur.state.phase === "closed",
  );

  let surface: SVGSVGElement | undefined = $state();
  /** Screen pixels per canvas pixel. */
  let screenScale = $state(1);

  /** The fingers on the title and what they started from. */
  interface Gesture {
    clipId: number;
    /** The title's values and box when the first finger went down. */
    atStart: PictureValues;
    matrixAtStart: AffineMatrix;
    centre: Point;
    /** Where each finger is now, in canvas pixels. */
    fingers: Map<number, Point>;
    /** Values and finger points the current count of fingers started from. */
    base: { values: PictureValues; points: Point[] };
    values: PictureValues;
    /** Where the first finger went down, in screen pixels, to tell a tap. */
    firstScreenPoint: Point;
    moved: boolean;
  }

  let gesture: Gesture | null = null;
  /** The box drawn while fingers move, and after they lift until the edit's answer. */
  let draggedMatrix = $state<AffineMatrix | null>(null);
  /** A finger down beside the title: a tap there lets the title go. */
  let besideStart: { pointerId: number; point: Point } | null = null;

  // Where the title is changes with the playhead and the project.
  $effect(() => {
    void editorSession.playheadTicks;
    void editorSession.view?.revision;
    void selected?.title.id;
    if (isShown) {
      untrack(() => void tool.refreshOverlay());
    }
  });

  $effect(() => {
    void editorSession.previewArea;
    void isShown;
    measureScale();
  });

  const overlay = $derived(tool.overlay && selected && tool.overlay.clipId === selected.title.id ? tool.overlay : null);
  const outline = $derived.by(() => {
    if (!overlay) {
      return null;
    }
    const matrix = draggedMatrix ?? overlay.pictureToCanvas;
    const { pictureWidth: width, pictureHeight: height } = overlay;
    const corners = [
      { x: 0, y: 0 },
      { x: width, y: 0 },
      { x: width, y: height },
      { x: 0, y: height },
    ].map((corner) => applyMatrix(matrix, corner));
    return corners.map((corner) => `${corner.x},${corner.y}`).join(" ");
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

  /** The reach around the title, in its picture's pixels. */
  function reachInPicturePixels(matrix: AffineMatrix): number {
    const canvasPerPicturePixel = Math.hypot(matrix[0], matrix[1]) || 1;
    return REACH_IN_CSS_PIXELS / screenScale / canvasPerPicturePixel;
  }

  function fingerDown(event: PointerEvent): void {
    const point = canvasPointOf(event);
    if (!point || !overlay || !selected || !editorSession.view) {
      return;
    }
    event.preventDefault();
    surface?.setPointerCapture(event.pointerId);
    if (gesture) {
      gesture.fingers.set(event.pointerId, point);
      rebase(gesture);
      return;
    }
    measureScale();
    const matrix = overlay.pictureToCanvas;
    if (!isOnPicture(matrix, overlay.pictureWidth, overlay.pictureHeight, point, reachInPicturePixels(matrix))) {
      besideStart = { pointerId: event.pointerId, point: { x: event.clientX, y: event.clientY } };
      return;
    }
    const atStart = pictureValuesAt(selected.title, editorSession.playheadTicks);
    gesture = {
      clipId: selected.title.id,
      atStart,
      matrixAtStart: matrix,
      centre: pictureCentre(matrix, overlay.pictureWidth, overlay.pictureHeight),
      fingers: new Map([[event.pointerId, point]]),
      base: { values: atStart, points: [point] },
      values: atStart,
      firstScreenPoint: { x: event.clientX, y: event.clientY },
      moved: false,
    };
  }

  /** Another finger came or went: the gesture goes on from where the title is now. */
  function rebase(current: Gesture): void {
    current.base = { values: current.values, points: [...current.fingers.values()].slice(0, 2) };
  }

  function fingerMove(event: PointerEvent): void {
    if (!gesture || !gesture.fingers.has(event.pointerId) || !settings) {
      return;
    }
    const point = canvasPointOf(event);
    if (!point) {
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
    if (besideStart && event.pointerId === besideStart.pointerId) {
      const travelled = Math.hypot(event.clientX - besideStart.point.x, event.clientY - besideStart.point.y);
      besideStart = null;
      if (travelled < TAP_DISTANCE_IN_CSS_PIXELS) {
        editorSession.select(null);
      }
      return;
    }
    if (!gesture || !gesture.fingers.has(event.pointerId)) {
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
      // The words' sheet opens under the finger's click.
      swallowClickAfterLift(window, { x: event.clientX, y: event.clientY });
      tool.open("words");
      return;
    }
    await tool.place(finished.clipId, finished.atStart, finished.values);
    await tool.refreshOverlay();
    if (gesture === null) {
      draggedMatrix = null;
    }
  }

  function fingerCancelled(event: PointerEvent): void {
    if (besideStart?.pointerId === event.pointerId) {
      besideStart = null;
    }
    if (gesture?.fingers.has(event.pointerId)) {
      gesture = null;
      draggedMatrix = null;
    }
  }

  function middle(first: Point, second: Point): Point {
    return { x: (first.x + second.x) / 2, y: (first.y + second.y) / 2 };
  }
</script>

{#if settings && isShown}
  <svg
    bind:this={surface}
    class="surface"
    viewBox="0 0 {settings.canvasWidth} {settings.canvasHeight}"
    role="application"
    aria-label={translate("title.onPicture")}
    onpointerdown={fingerDown}
    onpointermove={fingerMove}
    onpointerup={(event) => void fingerUp(event)}
    onpointercancel={fingerCancelled}
  >
    {#if outline}
      <polygon class="box" points={outline} vector-effect="non-scaling-stroke" />
    {/if}
  </svg>
{/if}

<style>
  .surface {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    /* Fingers move and pinch the title: no scroll, no zoom. */
    touch-action: none;
  }

  .box {
    fill: none;
    stroke: var(--color-over-video);
    stroke-width: 2;
    stroke-dasharray: 8 5;
    filter: drop-shadow(0 0 1px var(--color-over-video-shadow));
  }
</style>

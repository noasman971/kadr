<!--
  The selected title's or clip's box over the preview (decision records 0150,
  0153 and 0147), laid over the picture with the canvas's size as its
  `viewBox`. One finger moves it, two pinch and turn it; guides show, and the
  phone ticks, when it is centred or in line with something else. A title's box
  has a button at each corner: delete, change its words, duplicate, and a handle
  that turns and resizes it, dragged or with the arrow keys. The change is sent
  when the fingers lift, as one undo step (a keyframe at the playhead when it is
  animated). A tap selects what is under it, opens the words of the title already
  selected, and beside everything lets the selection go.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import { applyMatrix, type Point } from "$desktop/blur/sourceMapping";

  import Icon from "./Icon.svelte";
  import { duplicateRequestOf } from "../editing/clipMenu";
  import { boundsOf } from "../gestures/alignmentGuides";
  import { swallowClickAfterLift } from "../gestures/ghostClick";
  import {
    LARGEST_PINCHED_SCALE,
    SMALLEST_PINCHED_SCALE,
    isOnPicture,
    pictureValuesAt,
    valuesAfterKey,
  } from "../gestures/pictureGestures";
  import { PlaceGesture, TAP_DISTANCE_IN_CSS_PIXELS, type Placed, type PlaceStart } from "../gestures/placeGesture.svelte";
  import { translate } from "../i18n/translate";
  import { elementUnder, elementsShownAt, placedClip, placedTitle } from "../state/canvasElements";
  import { editorSession } from "../state/editorSession.svelte";
  import { sheetSpace } from "../state/sheetSpace.svelte";

  /** A finger this close to a title or a picture (CSS pixels) is on it: titles can be thin. */
  const REACH_IN_CSS_PIXELS = 16;
  /** How far outside the box its corner buttons stand (CSS pixels). */
  const BUTTON_DISTANCE_IN_CSS_PIXELS = 8;
  /** Half a corner button: they stay whole inside the preview. */
  const BUTTON_RADIUS_IN_CSS_PIXELS = 14;

  const settings = $derived(editorSession.view?.settings ?? null);
  const title = $derived(editorSession.title.selected?.title ?? null);
  const clip = $derived(title ?? editorSession.picture.selectedPictureClip);
  const isSheetOpen = $derived(sheetSpace.height > 0);
  /** While the text sheet is open, the title it works on is still placed, and nothing else. */
  const isShown = $derived(
    settings !== null &&
      !editorSession.isPlaying &&
      editorSession.blur.state.phase === "closed" &&
      editorSession.picture.phase === "closed" &&
      (!isSheetOpen || (editorSession.title.isOpen && title !== null && title.id === editorSession.title.title?.id)),
  );

  const gesture = new PlaceGesture();
  let surface: SVGSVGElement | undefined = $state();
  /** Where the canvas is inside the preview: CSS pixels per canvas pixel, and its corner. */
  let screen = $state.raw({ scale: 1, left: 0, top: 0, width: 0, height: 0 });
  /** A finger holds the handle that turns and resizes: it stays under it. */
  let isTurning = $state(false);
  /** A finger down beside the box: a tap there selects something else, or nothing. */
  let besideStart: { pointerId: number; point: Point } | null = null;

  // Where it is changes with the playhead and the project.
  $effect(() => {
    void editorSession.playheadTicks;
    void editorSession.view?.revision;
    void clip?.id;
    if (isShown) {
      untrack(() => void refresh());
    }
  });

  $effect(() => {
    void editorSession.previewArea;
    void isShown;
    void sheetSpace.height;
    void settings?.canvasWidth;
    void settings?.canvasHeight;
    if (surface) {
      const observer = new ResizeObserver(measureScreen);
      observer.observe(surface);
      return () => observer.disconnect();
    }
  });

  /** What the fingers hold: its box goes with it. */
  const selectedId = $derived(clip?.id ?? null);

  // The overlay or the selection goes under the finger (the back button, a
  // sheet, the full screen): what the finger was doing goes with it.
  $effect(() => {
    void surface;
    void selectedId;
    return letGo;
  });

  function letGo(): void {
    const wasHeld = gesture.isHeld;
    gesture.forget();
    besideStart = null;
    isTurning = false;
    if (wasHeld) {
      editorSession.dropTrial();
    }
  }

  const picture = $derived.by(() => {
    if (!clip) {
      return null;
    }
    const titleBox = editorSession.title.overlay;
    const clipBox = editorSession.picture.overlay;
    if (title) {
      return titleBox?.clipId === title.id ? placedTitle(titleBox) : null;
    }
    return clipBox?.clipId === clip.id ? placedClip(clipBox) : null;
  });

  /** The box's corners in canvas pixels: top left, top right, bottom right, bottom left. */
  const corners = $derived.by(() => {
    if (!picture) {
      return null;
    }
    const matrix = gesture.matrixOf(picture);
    const { width, height } = picture;
    return [
      { x: 0, y: 0 },
      { x: width, y: 0 },
      { x: width, y: height },
      { x: 0, y: height },
    ].map((corner) => applyMatrix(matrix, corner)) as [Point, Point, Point, Point];
  });
  const outline = $derived(corners?.map((corner) => `${corner.x},${corner.y}`).join(" ") ?? null);

  /** The selected title's size in percent and its turn in degrees, which its handle changes. */
  const titleValues = $derived.by(() => {
    if (!title) {
      return null;
    }
    const { scale, rotation } = pictureValuesAt(title, editorSession.playheadTicks);
    return { size: Math.round(scale * 100), turn: Math.round(rotation) };
  });

  /** Where each corner's button stands, in CSS pixels from the preview's corner. */
  const buttonPlaces = $derived.by(() => {
    if (!corners || !title) {
      return null;
    }
    const middle = { x: (corners[0].x + corners[2].x) / 2, y: (corners[0].y + corners[2].y) / 2 };
    const [deletes, changes, turns, duplicates] = corners.map((corner) => {
      const length = Math.hypot(corner.x - middle.x, corner.y - middle.y) || 1;
      const away = BUTTON_DISTANCE_IN_CSS_PIXELS / length;
      const x = screen.left + corner.x * screen.scale + (corner.x - middle.x) * away;
      const y = screen.top + corner.y * screen.scale + (corner.y - middle.y) * away;
      return {
        x: clamp(x, BUTTON_RADIUS_IN_CSS_PIXELS, screen.width - BUTTON_RADIUS_IN_CSS_PIXELS),
        y: clamp(y, BUTTON_RADIUS_IN_CSS_PIXELS, screen.height - BUTTON_RADIUS_IN_CSS_PIXELS),
      };
    }) as [Point, Point, Point, Point];
    return { deletes, changes, turns, duplicates };
  });

  function placeStyle(point: Point): string {
    return `left: ${point.x}px; top: ${point.y}px`;
  }

  async function refresh(): Promise<void> {
    await (title ? editorSession.title.refreshOverlay() : editorSession.picture.refreshOverlay());
  }

  function measureScreen(): void {
    const matrix = surface?.getScreenCTM();
    const area = surface?.getBoundingClientRect();
    if (matrix && area && matrix.a > 0) {
      screen = { scale: matrix.a, left: matrix.e - area.left, top: matrix.f - area.top, width: area.width, height: area.height };
    }
  }

  function canvasPointOf(event: PointerEvent): Point | null {
    const matrix = surface?.getScreenCTM()?.inverse();
    return matrix
      ? {
          x: matrix.a * event.clientX + matrix.c * event.clientY + matrix.e,
          y: matrix.b * event.clientX + matrix.d * event.clientY + matrix.f,
        }
      : null;
  }

  /** What a finger going down now would place, from where the last one left it. */
  function placeStart(): PlaceStart | null {
    if (!picture || !clip || !settings) {
      return null;
    }
    return gesture.startFrom({
      picture,
      values: pictureValuesAt(clip, editorSession.playheadTicks),
      canvas: { width: settings.canvasWidth, height: settings.canvasHeight },
      screenScale: screen.scale,
    });
  }

  function fingerDown(event: PointerEvent): void {
    const point = canvasPointOf(event);
    if (!point) {
      return;
    }
    event.preventDefault();
    surface?.setPointerCapture(event.pointerId);
    if (gesture.isHeld) {
      gesture.addFinger(event.pointerId, point);
      return;
    }
    measureScreen();
    const screenPoint = { x: event.clientX, y: event.clientY };
    const start = placeStart();
    const reach = REACH_IN_CSS_PIXELS / screen.scale;
    if (!start || !elementUnder([start.picture], point, reach)) {
      besideStart = { pointerId: event.pointerId, point: screenPoint };
      return;
    }
    gesture.begin(start, event.pointerId, point, screenPoint);
    void findNeighbours(start.picture.clipId);
  }

  /** What else shows now, for the finger just down to line up with. */
  async function findNeighbours(clipId: number): Promise<void> {
    const view = editorSession.view;
    if (view) {
      const elements = await elementsShownAt(view, editorSession.playheadTicks);
      if (gesture.isHeld) {
        gesture.neighbours = elements
          .filter((element) => element.clipId !== clipId)
          .map((element) => boundsOf(element.matrix, element.width, element.height));
      }
    }
  }

  function handleDown(event: PointerEvent): void {
    const point = canvasPointOf(event);
    const start = placeStart();
    if (!point || !start || gesture.isHeld) {
      return;
    }
    isTurning = true;
    event.preventDefault();
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    gesture.begin(start, event.pointerId, point, { x: event.clientX, y: event.clientY }, true);
  }

  /** The arrow keys on the handle, for a keyboard and for screen readers, which send them to a slider. */
  function handleKey(event: KeyboardEvent): void {
    const start = placeStart();
    const after = start && valuesAfterKey(start.values, event.key);
    if (start && after && !gesture.isHeld) {
      event.preventDefault();
      void place(gesture.leaveAt(start, after));
    }
  }

  /** Sends where the picture was left; its box is drawn there until the project's own is known. */
  async function place(placed: Placed): Promise<void> {
    await editorSession.title.place(placed.clipId, placed.before, placed.after);
    await refresh();
    gesture.settle(placed);
  }

  function fingerMove(event: PointerEvent): void {
    const point = canvasPointOf(event);
    if (point) {
      const placing = gesture.move(event.pointerId, point, { x: event.clientX, y: event.clientY });
      if (placing) {
        // Words still being typed are sent first, or the title would move with its old ones.
        void editorSession.title.commitWords();
        // The picture itself follows the finger, not only its box.
        editorSession.tryOut(() => editorSession.title.place(placing.clipId, placing.before, placing.after));
      }
    }
  }

  async function fingerUp(event: PointerEvent): Promise<void> {
    if (besideStart?.pointerId === event.pointerId) {
      const travelled = Math.hypot(event.clientX - besideStart.point.x, event.clientY - besideStart.point.y);
      besideStart = null;
      if (travelled < TAP_DISTANCE_IN_CSS_PIXELS) {
        await selectUnder(event);
      }
      return;
    }
    const result = gesture.lift(event.pointerId);
    isTurning = isTurning && gesture.isHeld;
    if (result?.type === "placed") {
      await place(result);
    } else if (result?.type === "tapped") {
      await tapped(event);
    }
  }

  /** A tap on the box: the words of a selected title, or what is drawn over a selected clip. */
  async function tapped(event: PointerEvent): Promise<void> {
    if (title) {
      // The words' sheet opens under the finger's click.
      swallowClickAfterLift(window, { x: event.clientX, y: event.clientY });
      editorSession.title.open();
      return;
    }
    await selectUnder(event);
  }

  async function selectUnder(event: PointerEvent): Promise<void> {
    const point = canvasPointOf(event);
    const view = editorSession.view;
    if (!point || !view || isSheetOpen) {
      return;
    }
    const elements = await elementsShownAt(view, editorSession.playheadTicks);
    if (editorSession.view === view) {
      // Titles are thin; the pictures under them are not.
      const exact = elements.find((element) => isOnPicture(element.matrix, element.width, element.height, point, 0));
      const found = exact ?? elementUnder(elements, point, REACH_IN_CSS_PIXELS / screen.scale);
      editorSession.select(found?.clipId ?? null);
    }
  }

  function fingerCancelled(event: PointerEvent): void {
    if (besideStart?.pointerId === event.pointerId) {
      besideStart = null;
    }
    if (gesture.holds(event.pointerId)) {
      gesture.cancel();
      isTurning = false;
      editorSession.dropTrial();
    }
  }

  async function duplicate(): Promise<void> {
    if (title) {
      const created = await editorSession.edit(duplicateRequestOf(title));
      if (created[0] !== undefined) {
        editorSession.select(created[0]);
      }
    }
  }

  function clamp(value: number, minimum: number, maximum: number): number {
    return Math.min(Math.max(value, minimum), Math.max(minimum, maximum));
  }
</script>

{#if settings && isShown}
  <svg
    bind:this={surface}
    class="surface"
    viewBox="0 0 {settings.canvasWidth} {settings.canvasHeight}"
    role="application"
    aria-label={translate("picture.onPicture")}
    onpointerdown={fingerDown}
    onpointermove={fingerMove}
    onpointerup={(event) => void fingerUp(event)}
    onpointercancel={fingerCancelled}
  >
    {#each gesture.guides as guide (`${guide.direction} ${guide.at}`)}
      {#if guide.direction === "upright"}
        <line class="guide" x1={guide.at} x2={guide.at} y1={guide.from} y2={guide.to} vector-effect="non-scaling-stroke" />
      {:else}
        <line class="guide" x1={guide.from} x2={guide.to} y1={guide.at} y2={guide.at} vector-effect="non-scaling-stroke" />
      {/if}
    {/each}
    <!-- Around words or a size being tried out, the box would not fit: it is the project's. -->
    {#if outline && !editorSession.title.isTrying}
      <polygon class="box" points={outline} vector-effect="non-scaling-stroke" />
    {/if}
  </svg>
  {#if buttonPlaces && !isSheetOpen}
    {#if !gesture.isMoving}
      <button
        class="corner"
        type="button"
        style={placeStyle(buttonPlaces.deletes)}
        aria-label={translate("editor.delete")}
        onclick={() => void editorSession.deleteSelected()}
      >
        <Icon name="close" size={14} />
      </button>
      <button
        class="corner"
        type="button"
        style={placeStyle(buttonPlaces.changes)}
        aria-label={translate("title.words")}
        onclick={() => editorSession.title.open()}
      >
        <Icon name="pencil" size={14} />
      </button>
      <button
        class="corner"
        type="button"
        style={placeStyle(buttonPlaces.duplicates)}
        aria-label={translate("clipMenu.duplicate")}
        onclick={() => void duplicate()}
      >
        <Icon name="copy" size={14} />
      </button>
    {/if}
    <button
      class="corner"
      class:away={gesture.isMoving && !isTurning}
      type="button"
      role="slider"
      style={placeStyle(buttonPlaces.turns)}
      aria-label={translate("picture.turnAndResize")}
      aria-orientation="vertical"
      aria-valuemin={SMALLEST_PINCHED_SCALE * 100}
      aria-valuemax={LARGEST_PINCHED_SCALE * 100}
      aria-valuenow={titleValues?.size ?? 100}
      aria-valuetext={titleValues ? `${titleValues.size}%, ${titleValues.turn}°` : undefined}
      onkeydown={handleKey}
      onpointerdown={handleDown}
      onpointermove={fingerMove}
      onpointerup={(event) => void fingerUp(event)}
      onpointercancel={fingerCancelled}
    >
      <Icon name="rotate" size={14} />
    </button>
  {/if}
{/if}

<style>
  .surface {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    /* Fingers move and pinch the picture: no scroll, no zoom. */
    touch-action: none;
  }

  .box {
    fill: none;
    stroke: var(--color-over-video);
    stroke-width: 1.5;
    filter: drop-shadow(0 0 1px var(--color-over-video-shadow));
  }

  .guide {
    stroke: var(--color-guide);
    stroke-width: 1.5;
  }

  .corner {
    position: absolute;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    margin: -14px 0 0 -14px;
    padding: 0;
    border: none;
    border-radius: 50%;
    background: var(--color-over-video);
    color: #111111;
    box-shadow: 0 1px 4px rgb(0 0 0 / 0.45);
    touch-action: none;
  }

  .corner.away {
    visibility: hidden;
  }

  /* A finger needs more than the button shows. */
  .corner::after {
    content: "";
    position: absolute;
    inset: -8px;
  }
</style>

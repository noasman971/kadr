<!--
  Drawn over the preview picture (docs/ux.md, "Place it on the picture"; decision
  record 0159): the element chosen has an outline, a square at each corner to
  resize it and a round handle to turn it; a press on it moves it, a click chooses
  what is under the pointer, and guides show when it lines up. Beside the pointer,
  its position, size or angle as it changes. Nothing here is ever exported.

  It lies under the blur boxes, which keep the mouse where they are, and is not
  there at all while the edit plays or another tool has the preview (`placeTool`).
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ProjectView } from "../../api/types";
  import { sourceToDisplayMatrix, type AffineMatrix, type Point } from "../../blur/sourceMapping";
  import { t, translations } from "../../i18n/i18n.svelte";
  import type { PlacingKeys } from "../../preview/mousePlacing";
  import { CORNER_SIDE, TURN_RADIUS, placeHandlesOf } from "../../preview/placeHandles";
  import { editor } from "../../state/editor.svelte";
  import { placeTool, type PressKind } from "../../state/placeTool.svelte";
  import { pointerOffsetX, pointerOffsetY } from "../../ui/pointer";

  interface Props {
    view: ProjectView;
    /** Displayed size of the picture, in CSS pixels. */
    displayWidth: number;
    displayHeight: number;
  }

  let { view, displayWidth, displayHeight }: Props = $props();

  /** What the pointer may be off a handle by, and still hold it. */
  const HANDLE_REACH_IN_PIXELS = 10;
  /** Room the numbers beside the pointer take: near an edge, they go to its other side. */
  const READOUT_WIDTH_IN_PIXELS = 96;
  const READOUT_HEIGHT_IN_PIXELS = 44;
  const READOUT_DISTANCE_IN_PIXELS = 16;
  const NUDGE_IN_PIXELS = 1;
  const LARGE_NUDGE_IN_PIXELS = 10;

  let surface: SVGSVGElement | undefined = $state();
  let heldPointerId: number | null = null;
  /** What the mouse holds: the pointer keeps its shape while it is away from the handle. */
  let heldCursor = $state<string | null>(null);
  let pointer = $state.raw<Point>({ x: 0, y: 0 });

  const displayScale = $derived(view.settings.canvasWidth > 0 ? displayWidth / view.settings.canvasWidth : 0);

  // Where the chosen clip is changes with the choice, the playhead and the project.
  $effect(() => {
    void placeTool.isOn;
    void placeTool.clip;
    void placeTool.shownTicks;
    void view.revision;
    untrack(() => {
      placeTool.checkHeld();
      void placeTool.refresh();
    });
  });

  // Leaving the editor ends what was being done.
  $effect(() => () => {
    placeTool.finishNudges();
    placeTool.cancel();
  });

  const handles = $derived.by(() => {
    const box = placeTool.box;
    if (!box || displayScale <= 0) {
      return null;
    }
    const matrix: AffineMatrix = sourceToDisplayMatrix(box.matrix, displayScale);
    return placeHandlesOf(matrix, box.width, box.height, box.rotation, { width: displayWidth, height: displayHeight });
  });
  const outline = $derived(handles?.outline.map((corner) => `${insideEdge(corner.x, displayWidth)},${insideEdge(corner.y, displayHeight)}`).join(" "));

  const readoutText = $derived.by(() => {
    const readout = placeTool.readout;
    if (!readout) {
      return null;
    }
    const { positionX, positionY, scale, rotation } = readout.values;
    switch (readout.kind) {
      case "move":
        return t("place.position", { x: wholeNumber(positionX), y: wholeNumber(positionY) });
      case "resize":
        return t("place.size", { percent: wholeNumber(scale * 100) });
      case "turn":
        return t("place.angle", { degrees: wholeNumber(rotation) });
    }
  });
  const readoutPlace = $derived({
    x:
      pointer.x + READOUT_DISTANCE_IN_PIXELS + READOUT_WIDTH_IN_PIXELS > displayWidth
        ? Math.max(0, pointer.x - READOUT_DISTANCE_IN_PIXELS - READOUT_WIDTH_IN_PIXELS)
        : Math.max(0, pointer.x + READOUT_DISTANCE_IN_PIXELS),
    y: Math.max(0, Math.min(pointer.y + READOUT_DISTANCE_IN_PIXELS, displayHeight - READOUT_HEIGHT_IN_PIXELS)),
    isOnTheLeft: pointer.x + READOUT_DISTANCE_IN_PIXELS + READOUT_WIDTH_IN_PIXELS > displayWidth,
  });

  /** A line along the preview's very edge would be half hidden: one pixel inside, it is whole. */
  function insideEdge(value: number, length: number): number {
    return Math.abs(value) < 1 ? 1 : Math.abs(value - length) < 1 ? length - 1 : value;
  }

  function wholeNumber(value: number): string {
    // `+ 0` turns −0 into 0.
    return translations.formatNumber(Math.round(value) + 0, 0);
  }

  function keysOf(event: MouseEvent | KeyboardEvent): PlacingKeys {
    return { isFree: event.ctrlKey || event.metaKey, isSteady: event.shiftKey };
  }

  /** Where the pointer is over the picture, in the canvas's pixels. */
  function canvasPointOf(event: MouseEvent): Point | null {
    if (!surface || displayScale <= 0) {
      return null;
    }
    pointer = { x: pointerOffsetX(event.clientX, surface), y: pointerOffsetY(event.clientY, surface) };
    return { x: pointer.x / displayScale, y: pointer.y / displayScale };
  }

  function handlePointerDown(event: PointerEvent): void {
    const point = event.button === 0 && heldPointerId === null ? canvasPointOf(event) : null;
    if (!point || !surface) {
      return;
    }
    const target = event.target as Element | null;
    const kind = (target?.getAttribute("data-hold") ?? "move") as PressKind;
    event.preventDefault();
    // A field of the inspector sends its value as it loses the focus, before the press.
    surface.focus({ preventScroll: true });
    surface.setPointerCapture(event.pointerId);
    heldPointerId = event.pointerId;
    heldCursor = kind === "move" ? null : kind === "turn" ? "grabbing" : getComputedStyle(target ?? surface).cursor;
    placeTool.press(kind, point, keysOf(event), displayScale);
  }

  function handlePointerMove(event: PointerEvent): void {
    const point = event.pointerId === heldPointerId ? canvasPointOf(event) : null;
    if (point) {
      placeTool.move(point, keysOf(event));
      heldCursor ??= placeTool.readout ? "move" : null;
    }
  }

  function letGoOf(event: PointerEvent): boolean {
    if (event.pointerId !== heldPointerId) {
      return false;
    }
    heldPointerId = null;
    heldCursor = null;
    return true;
  }

  function handlePointerUp(event: PointerEvent): void {
    if (letGoOf(event)) {
      void placeTool.release();
    }
  }

  /** The system took the pointer: nothing is placed (after a normal release, nothing is held any more). */
  function handlePointerLost(event: PointerEvent): void {
    if (letGoOf(event)) {
      placeTool.cancel();
    }
  }

  function handleDoubleClick(event: MouseEvent): void {
    const point = canvasPointOf(event);
    if (point) {
      void placeTool.editWordsAt(point, displayScale);
    }
  }

  /** The arrow keys on the preview move what is chosen; without a choice, they are the editor's. */
  function handleArrowKey(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) {
      return;
    }
    const step = event.shiftKey ? LARGE_NUDGE_IN_PIXELS : NUDGE_IN_PIXELS;
    const by: Record<string, Point> = {
      ArrowLeft: { x: -step, y: 0 },
      ArrowRight: { x: step, y: 0 },
      ArrowUp: { x: 0, y: -step },
      ArrowDown: { x: 0, y: step },
    };
    const wanted = by[event.key];
    if (wanted && (placeTool.isHeld || placeTool.nudge(wanted, displayScale))) {
      event.preventDefault();
      event.stopPropagation();
    }
  }

  /** Before the editor's own shortcuts: Escape puts back what the mouse holds, and any other key comes after the arrows' step. */
  function handleKeyFirst(event: KeyboardEvent): void {
    if (placeTool.isHeld && event.key === "Escape") {
      placeTool.cancel();
      event.preventDefault();
      event.stopPropagation();
    } else if (event.key === "Shift" || event.key === "Control") {
      placeTool.changeKeys(keysOf(event));
    } else if (!event.key.startsWith("Arrow")) {
      placeTool.finishNudges();
    }
  }

  function handleKeyLetGo(event: KeyboardEvent): void {
    if (event.key === "Shift" || event.key === "Control") {
      placeTool.changeKeys(keysOf(event));
    }
  }
</script>

<svelte:window onkeydowncapture={handleKeyFirst} onkeyup={handleKeyLetGo} />

{#if placeTool.isOn}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <svg
    bind:this={surface}
    class="surface"
    width={displayWidth}
    height={displayHeight}
    viewBox="0 0 {displayWidth} {displayHeight}"
    role="application"
    aria-label={t("place.move")}
    tabindex="0"
    style:cursor={heldCursor}
    onpointerdown={handlePointerDown}
    onpointermove={handlePointerMove}
    onpointerup={handlePointerUp}
    onpointercancel={handlePointerLost}
    onlostpointercapture={handlePointerLost}
    ondblclick={handleDoubleClick}
    onkeydown={handleArrowKey}
    onblur={() => placeTool.finishNudges()}
  >
    {#if handles}
      <polygon class="body" points={outline} />
    {/if}
    {#each placeTool.guides as guide (`${guide.direction} ${guide.at}`)}
      {@const at = insideEdge(guide.at * displayScale, guide.direction === "upright" ? displayWidth : displayHeight)}
      {#if guide.direction === "upright"}
        <line class="guide" x1={at} x2={at} y1={guide.from * displayScale} y2={guide.to * displayScale} />
      {:else}
        <line class="guide" x1={guide.from * displayScale} x2={guide.to * displayScale} y1={at} y2={at} />
      {/if}
    {/each}
    {#if handles}
      <polygon class="shadow" points={outline} />
      <polygon class="line" points={outline} />
      <g class="handles" class:away={placeTool.readout?.kind === "move"}>
        <line class="shadow" x1={handles.turnFrom.x} y1={handles.turnFrom.y} x2={handles.turn.x} y2={handles.turn.y} />
        <line class="line" x1={handles.turnFrom.x} y1={handles.turnFrom.y} x2={handles.turn.x} y2={handles.turn.y} />
        {#each handles.corners as corner, index (index)}
          <rect
            class="handle"
            x={corner.point.x - CORNER_SIDE / 2}
            y={corner.point.y - CORNER_SIDE / 2}
            width={CORNER_SIDE}
            height={CORNER_SIDE}
          />
          <circle
            class="reach"
            data-hold="resize"
            cx={corner.point.x}
            cy={corner.point.y}
            r={HANDLE_REACH_IN_PIXELS}
            style:cursor={heldCursor ?? corner.cursor}
          >
            <title>{t("place.resize")}</title>
          </circle>
        {/each}
        <circle class="handle" cx={handles.turn.x} cy={handles.turn.y} r={TURN_RADIUS} />
        <circle
          class="reach turning"
          data-hold="turn"
          cx={handles.turn.x}
          cy={handles.turn.y}
          r={HANDLE_REACH_IN_PIXELS}
        >
          <title>{t("place.turn")}</title>
        </circle>
      </g>
    {/if}
  </svg>
  {#if readoutText}
    <div
      class="readout tabular"
      class:on-the-left={readoutPlace.isOnTheLeft}
      style:left="{readoutPlace.x}px"
      style:top="{readoutPlace.y}px"
      style:width="{READOUT_WIDTH_IN_PIXELS}px"
      aria-hidden="true"
    >
      <span>{readoutText}</span>
    </div>
  {/if}
{/if}

<style>
  .surface {
    position: absolute;
    inset: 0;
    touch-action: none;
  }
  .surface:focus-visible {
    outline-offset: -2px;
  }
  .body {
    fill: transparent;
    cursor: move;
  }
  .surface[style*="cursor"] .body,
  .surface[style*="cursor"] .turning {
    cursor: inherit;
  }
  .shadow,
  .line,
  .guide {
    fill: none;
    pointer-events: none;
  }
  .shadow {
    stroke: var(--color-over-video-shadow);
    stroke-width: 3;
    opacity: 0.6;
  }
  .line {
    stroke: var(--color-accent-text);
    stroke-width: 1.5;
  }
  .guide {
    stroke: var(--color-snap-guide);
    stroke-width: 1;
  }
  .handle {
    fill: var(--color-over-video);
    stroke: var(--color-over-video-shadow);
    stroke-width: 1;
    pointer-events: none;
  }
  .reach {
    fill: transparent;
  }
  .turning {
    cursor: grab;
  }
  /* While it moves, the picture is what one looks at. */
  .handles.away {
    visibility: hidden;
  }
  .readout {
    position: absolute;
    display: flex;
    pointer-events: none;
    font-size: var(--font-size-sm);
    white-space: nowrap;
  }
  .readout.on-the-left {
    justify-content: flex-end;
  }
  .readout span {
    padding: 3px var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--color-bg-raised);
    color: var(--color-text);
    box-shadow: var(--shadow-popover);
  }
</style>

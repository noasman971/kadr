<!--
  A grid of moving tiles in the library: the transitions, the text templates and
  effects. Each tile is a button that draws itself (`tile`), with its name under
  it, or in its tooltip alone when the tile already says it (`hidesNames`). Tab
  reaches one tile, the arrows then go from tile to tile, Enter chooses. After a
  click, the arrows stay the editor's: they step through the frames.
-->
<script lang="ts" generics="Item extends { id: string; name: string; fullName?: string }">
  import type { Snippet } from "svelte";

  interface Props {
    /** What the tiles are, for screen readers. */
    label: string;
    items: Item[];
    /** The tile outlined: what is already there. */
    chosen?: string | null;
    columns: number;
    /** A tile's width over its height. */
    aspectRatio: number;
    hidesNames?: boolean;
    /** Nothing to change with a click: the tiles only show themselves. */
    disabled?: boolean;
    onChoose: (item: Item) => void;
    /** Draws a tile's inside, told whether it has the pointer or the focus. */
    tile: Snippet<[Item, boolean]>;
  }

  let {
    label,
    items,
    chosen = null,
    columns,
    aspectRatio,
    hidesNames = false,
    disabled = false,
    onChoose,
    tile,
  }: Props = $props();

  let grid: HTMLDivElement | undefined = $state();
  /** The tile Tab reaches: the last one that had the focus. */
  let focusedId = $state<string | null>(null);
  let pointedId = $state<string | null>(null);
  /** Whether the last tile used was clicked, not reached with the keyboard. */
  let isFocusedByPointer = false;

  const tabStopId = $derived(
    [focusedId, chosen].find((id) => id !== null && items.some((item) => item.id === id)) ?? items[0]?.id,
  );

  function handleKeydown(event: KeyboardEvent): void {
    const steps: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns };
    const step = steps[event.key];
    if (step === undefined || isFocusedByPointer || event.ctrlKey || event.metaKey || event.altKey) {
      return;
    }
    // The arrows are not the editor's here (they move the playhead).
    event.preventDefault();
    event.stopPropagation();
    const tiles = grid ? [...grid.querySelectorAll<HTMLElement>("button")] : [];
    const current = tiles.findIndex((candidate) => candidate === document.activeElement);
    tiles[current + step]?.focus();
  }

  function handleFocus(event: FocusEvent & { currentTarget: HTMLElement }, item: Item): void {
    focusedId = item.id;
    isFocusedByPointer = !event.currentTarget.matches(":focus-visible");
  }

  /** The second press of a double click leaves the focus where it is: the first may have opened a field. */
  function handleMousedown(event: MouseEvent): void {
    if (event.detail > 1) {
      event.preventDefault();
    }
  }

  /** One choice for a double click (the keyboard's clicks count zero). */
  function handleClick(event: MouseEvent, item: Item): void {
    if (event.detail <= 1) {
      onChoose(item);
    }
  }
</script>

<div
  bind:this={grid}
  class="grid"
  role="group"
  aria-label={label}
  style:--columns={columns}
  style:--ratio={aspectRatio}
>
  {#each items as item (item.id)}
    <button
      type="button"
      title={item.fullName ?? item.name}
      aria-label={item.fullName ?? item.name}
      aria-pressed={chosen === item.id}
      tabindex={item.id === tabStopId ? 0 : -1}
      {disabled}
      onclick={(event) => handleClick(event, item)}
      onmousedown={handleMousedown}
      onpointerdown={() => (isFocusedByPointer = true)}
      onkeydown={handleKeydown}
      onfocus={(event) => handleFocus(event, item)}
      onpointerenter={() => (pointedId = item.id)}
      onpointerleave={() => (pointedId = null)}
    >
      <!-- Always on a dark ground, as over a video: most letterings are light. -->
      <span class="picture" data-theme="dark">{@render tile(item, item.id === pointedId)}</span>
      {#if !hidesNames}<span class="name">{item.name}</span>{/if}
    </button>
  {/each}
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
    gap: var(--space-3) var(--space-2);
  }
  button {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
    padding: 0;
    border: 0;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--color-text-secondary);
    font-size: var(--font-size-xs);
    line-height: 1.25;
    cursor: pointer;
  }
  button:disabled {
    cursor: default;
  }
  .picture {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: var(--ratio);
    overflow: hidden;
    border-radius: var(--radius-md);
    background: var(--color-bg-active);
  }
  /* A ring inside the picture's edge, seen on light and dark pictures alike. */
  .picture::after {
    content: "";
    position: absolute;
    inset: 0;
    border: 1px solid transparent;
    border-radius: inherit;
  }
  button:hover:not(:disabled) .picture::after {
    border-color: var(--color-text);
  }
  button:hover:not(:disabled),
  button[aria-pressed="true"] {
    color: var(--color-text);
  }
  button[aria-pressed="true"] .picture {
    outline: 2px solid var(--color-accent);
    outline-offset: 1px;
  }
  .name {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    /* A little of the gap between tiles too, for the longest names. */
    margin: 0 -3px;
    overflow: hidden;
    text-align: center;
  }
</style>

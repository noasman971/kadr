<!--
  A grid of pictures to choose from, one of them chosen (a radio group): the
  transitions, a title's templates, looks and animations, the fonts. Each tile
  draws itself (`tile`), with its name under it, or inside it alone when the
  tile already says it (`hidesNames`). A name too long for its tile takes a
  second line.
-->
<script lang="ts" generics="Item extends { id: string; name: string }">
  import type { Snippet } from "svelte";

  interface Props {
    /** What the choice is, for screen readers. */
    label: string;
    items: Item[];
    /** The chosen tile's id. */
    chosen: string | null;
    onChoose: (item: Item) => void;
    /** How many tiles a row holds. */
    columns?: number;
    /** A tile's width over its height. */
    aspectRatio?: number;
    hidesNames?: boolean;
    /** Draws a tile's inside: it fills the tile. */
    tile: Snippet<[Item, boolean]>;
  }

  let { label, items, chosen, onChoose, columns = 4, aspectRatio = 1, hidesNames = false, tile }: Props = $props();
</script>

<div class="grid" role="radiogroup" aria-label={label} style:--columns={columns} style:--ratio={aspectRatio}>
  {#each items as item (item.id)}
    <button
      type="button"
      role="radio"
      aria-checked={chosen === item.id}
      aria-label={item.name}
      class:chosen={chosen === item.id}
      onclick={() => onChoose(item)}
    >
      <span class="picture">{@render tile(item, chosen === item.id)}</span>
      {#if !hidesNames}
        <span class="name">{item.name}</span>
      {/if}
    </button>
  {/each}
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
    gap: 12px 8px;
  }

  button {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-text-secondary);
    font: inherit;
    font-size: var(--font-size-label);
  }

  .picture {
    position: relative;
    display: grid;
    place-items: center;
    width: 100%;
    aspect-ratio: var(--ratio);
    overflow: hidden;
    border-radius: 10px;
    background: var(--color-bg-active);
    color: var(--color-text);
  }

  .name {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    /* A little of the gap between tiles too. */
    margin: 0 -3px -1px;
    /* The tail of a "g" is not cut. */
    padding-bottom: 1px;
    overflow: hidden;
    text-align: center;
    text-overflow: ellipsis;
  }

  .chosen {
    color: var(--color-text);
  }

  .chosen .picture {
    outline: 2px solid var(--color-chosen);
    outline-offset: 2px;
  }

  button:active .picture {
    opacity: 0.8;
  }
</style>

<!--
  What a grid shows, or which part of a style is changed: small names on one
  line the thumb scrolls, under a sheet's tabs and quieter than them. They stay
  in sight while the grid scrolls under them.
-->
<script lang="ts" generics="Value extends string">
  interface Props {
    /** What the choice is, for screen readers. */
    label: string;
    options: Array<{ value: Value; label: string }>;
    chosen: Value;
    onChoose: (value: Value) => void;
  }

  let { label, options, chosen, onChoose }: Props = $props();

  function choose(event: MouseEvent, value: Value): void {
    (event.currentTarget as HTMLElement).scrollIntoView({ behavior: "smooth", inline: "center", block: "nearest" });
    onChoose(value);
  }
</script>

<div class="categories" role="radiogroup" aria-label={label}>
  {#each options as option (option.value)}
    <button
      type="button"
      role="radio"
      aria-checked={chosen === option.value}
      class:chosen={chosen === option.value}
      onclick={(event) => choose(event, option.value)}
    >
      <span>{option.label}</span>
    </button>
  {/each}
</div>

<style>
  .categories {
    position: sticky;
    top: -4px;
    z-index: 1;
    display: flex;
    /* From one edge of the sheet to the other. */
    margin: 0 -20px;
    /* The chosen tile's ring under them stays whole. */
    padding: 0 14px 2px;
    margin-bottom: 6px;
    overflow-x: auto;
    scrollbar-width: none;
    background: var(--color-bg-raised);
  }

  button {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    min-height: var(--touch-target-small);
    padding: 0 2px;
    border: none;
    background: none;
    color: var(--color-text-secondary);
    font: inherit;
    font-size: var(--font-size-label);
    white-space: nowrap;
  }

  span {
    padding: 6px 12px;
    border-radius: var(--radius-full);
  }

  .chosen {
    color: var(--color-text);
    font-weight: var(--font-weight-medium);
  }

  .chosen span {
    background: var(--color-bg-active);
  }
</style>

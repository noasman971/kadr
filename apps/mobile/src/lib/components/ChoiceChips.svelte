<!--
  A row of choices, one of them chosen (a radio group drawn as chips large
  enough for a thumb): the title tool's looks, animations and directions. As
  tabs, one line of names the thumb scrolls, the chosen one underlined.
-->
<script lang="ts" generics="Value extends string">
  interface Props {
    /** What the choice is, for screen readers. */
    label: string;
    options: Array<{ value: Value; label: string }>;
    chosen: Value | null;
    onChoose: (value: Value) => void;
    /** Lets the chips go on several lines instead of sharing one. */
    wraps?: boolean;
    /** Draws them as the tabs of a sheet, on one scrolling line. */
    asTabs?: boolean;
  }

  let { label, options, chosen, onChoose, wraps = false, asTabs = false }: Props = $props();
</script>

<div class="choices" class:wraps class:tabs={asTabs} role="radiogroup" aria-label={label}>
  {#each options as option (option.value)}
    <button
      type="button"
      role="radio"
      aria-checked={chosen === option.value}
      class:chosen={chosen === option.value}
      onclick={() => onChoose(option.value)}
    >
      {option.label}
    </button>
  {/each}
</div>

<style>
  .choices {
    display: flex;
    gap: 6px;
  }

  .choices.wraps {
    flex-wrap: wrap;
  }

  button {
    flex: 1 1 0;
    min-height: var(--touch-target-small);
    padding: 0 10px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
    white-space: nowrap;
  }

  .wraps button {
    flex: 0 0 auto;
  }

  button.chosen {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
    font-weight: var(--font-weight-semibold);
  }

  .choices.tabs {
    gap: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .tabs button {
    flex: 0 0 auto;
    padding: 0 12px;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    background: none;
    color: var(--color-text-secondary);
  }

  .tabs button.chosen {
    border-bottom-color: var(--color-chosen);
    background: none;
    color: var(--color-text);
  }
</style>

<!--
  A row of choices, one of them chosen (a radio group drawn as chips large
  enough for a thumb): the title tool's looks, animations and directions.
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
  }

  let { label, options, chosen, onChoose, wraps = false }: Props = $props();
</script>

<div class="choices" class:wraps role="radiogroup" aria-label={label}>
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
    border: 1px solid var(--color-border);
    border-radius: 12px;
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
    white-space: nowrap;
  }

  .wraps button {
    flex: 0 0 auto;
  }

  button.chosen {
    border-color: var(--color-accent);
    background: var(--color-accent-soft);
    font-weight: var(--font-weight-semibold);
  }
</style>

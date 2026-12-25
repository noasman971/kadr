<!-- What a grid of tiles shows: every one, or one category (chips over the grid). -->
<script lang="ts">
  interface Props {
    /** What the choice is, for screen readers. */
    label: string;
    options: Array<{ value: string; label: string }>;
    chosen: string;
    onChoose: (value: string) => void;
  }

  let { label, options, chosen, onChoose }: Props = $props();
</script>

<div class="chips" role="group" aria-label={label}>
  {#each options as option (option.value)}
    <button type="button" aria-pressed={chosen === option.value} onclick={() => onChoose(option.value)}>
      {option.label}
    </button>
  {/each}
</div>

<style>
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  button {
    height: 24px;
    padding: 0 10px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-full);
    background: transparent;
    color: var(--color-text-secondary);
    font-size: var(--font-size-xs);
    cursor: pointer;
  }
  button:hover {
    background: var(--color-bg-hover);
    color: var(--color-text);
  }
  button[aria-pressed="true"] {
    border-color: transparent;
    background: var(--color-accent-soft);
    color: var(--color-accent-text);
  }
</style>

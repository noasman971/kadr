<!--
  A slider of the picture tool (phase 9n): its label and the number it shows,
  which follows the finger; the value is sent once, when the finger leaves
  the slider, as one undo step.
-->
<script lang="ts">
  interface Props {
    label: string;
    /** The number shown, in the slider's own unit. */
    value: number;
    minimum: number;
    maximum: number;
    step: number;
    /** Shown after the number ("%", "°"). */
    unit?: string;
    onCommit: (value: number) => void;
  }

  let { label, value, minimum, maximum, step, unit = "", onCommit }: Props = $props();

  /** The number shown while a finger moves the slider, before it is sent. */
  let moving = $state<number | null>(null);
  const shown = $derived(moving ?? value);

  function formatted(number: number): string {
    const decimals = step < 1 ? 1 : 0;
    return `${number.toLocaleString(undefined, { minimumFractionDigits: decimals, maximumFractionDigits: decimals })}${unit}`;
  }

  function commit(number: number): void {
    moving = null;
    if (number !== value) {
      onCommit(number);
    }
  }
</script>

<label class="slider">
  <span class="label">
    {label}
    <span class="value">{formatted(shown)}</span>
  </span>
  <input
    type="range"
    min={minimum}
    max={maximum}
    {step}
    value={shown}
    oninput={(event) => (moving = Number(event.currentTarget.value))}
    onchange={(event) => commit(Number(event.currentTarget.value))}
  />
</label>

<style>
  .slider {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .label {
    display: flex;
    justify-content: space-between;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .value {
    color: var(--color-text);
    font-variant-numeric: tabular-nums;
  }

  input[type="range"] {
    width: 100%;
    min-height: var(--touch-target-small);
    accent-color: var(--color-accent);
  }
</style>

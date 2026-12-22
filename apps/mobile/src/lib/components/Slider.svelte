<!--
  The app's slider (decision record 0147): a thin track filled in white up to
  a round thumb, with its name and its value above it. A value that goes both
  ways is filled from the one that changes nothing (`neutral`), which ticks
  under the finger. The value follows the finger and is sent once, when the
  finger leaves, as one undo step; `showsLive` ones show it on the preview
  meanwhile.
-->
<script lang="ts">
  import { onDestroy } from "svelte";

  import { hapticTick } from "../gestures/haptics";
  import { editorSession } from "../state/editorSession.svelte";

  interface Props {
    label: string;
    value: number;
    minimum: number;
    maximum: number;
    step: number;
    /** The value that changes nothing, where the fill starts; zero, or the lowest value, by default. */
    neutral?: number;
    /** The value in words; by default the number and its unit. */
    format?: (value: number) => string;
    /** Shown after the number ("%", "°"). */
    unit?: string;
    /** Hides the name and the value, which are still read aloud. */
    isBare?: boolean;
    disabled?: boolean;
    /** Shows on the preview what `onCommit` would do with the value under the finger. */
    showsLive?: boolean;
    /** Hears each value under the finger, then `null` when it leaves. */
    onMove?: (value: number | null) => void;
    onCommit: (value: number) => void;
  }

  let { label, value, minimum, maximum, step, neutral = 0, format, unit = "", isBare = false, disabled = false, showsLive = false, onMove, onCommit }: Props = $props();

  /** The value under the finger, before it is sent. */
  let moving = $state<number | null>(null);
  const shown = $derived(moving ?? value);
  const origin = $derived(Math.min(Math.max(neutral, minimum), maximum));

  function fractionOf(number: number): number {
    return maximum > minimum ? Math.min(Math.max((number - minimum) / (maximum - minimum), 0), 1) : 0;
  }

  const filled = $derived.by(() => {
    const ends = [fractionOf(origin), fractionOf(shown)].sort((one, other) => one - other);
    return { from: ends[0] ?? 0, to: ends[1] ?? 0 };
  });

  function words(number: number): string {
    if (format) {
      return format(number);
    }
    const decimals = step < 1 ? 1 : 0;
    return `${number.toLocaleString(undefined, { minimumFractionDigits: decimals, maximumFractionDigits: decimals })}${unit}`;
  }

  function move(number: number): void {
    const before = shown;
    if (origin > minimum && before !== origin && (number === origin || before > origin !== number > origin)) {
      hapticTick();
    }
    moving = number;
    onMove?.(number);
    if (showsLive) {
      editorSession.tryOut(() => onCommit(number));
    }
  }

  function commit(number: number): void {
    moving = null;
    onMove?.(null);
    if (number !== value) {
      onCommit(number);
    } else if (showsLive) {
      editorSession.dropTrial();
    }
  }

  // Taken away under the finger: the value was never sent.
  onDestroy(() => {
    if (moving !== null && showsLive) {
      editorSession.dropTrial();
    }
  });
</script>

<label class="slider">
  {#if !isBare}
    <span class="name">
      {label}
      <span class="value">{words(shown)}</span>
    </span>
  {/if}
  <input
    type="range"
    aria-label={isBare ? label : undefined}
    aria-valuetext={words(shown)}
    min={minimum}
    max={maximum}
    {step}
    {disabled}
    value={shown}
    style:--from={filled.from}
    style:--to={filled.to}
    oninput={(event) => move(Number(event.currentTarget.value))}
    onchange={(event) => commit(Number(event.currentTarget.value))}
  />
</label>

<style>
  .slider {
    display: flex;
    flex-direction: column;
    --thumb: 22px;
  }

  .name {
    display: flex;
    justify-content: space-between;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .value {
    color: var(--color-text);
    font-weight: var(--font-weight-medium);
    font-variant-numeric: tabular-nums;
  }

  /* The thumb's centre goes from half a thumb to the width less half a thumb: so does the fill. */
  input {
    --start: calc(min(var(--from) * 100, 1) * var(--thumb) / 2 + var(--from) * (100% - var(--thumb)));
    --end: calc(var(--thumb) / 2 + var(--to) * (100% - var(--thumb)));
    appearance: none;
    width: 100%;
    height: 40px;
    margin: 0;
    background: linear-gradient(
        to right,
        var(--color-border-strong) var(--start),
        var(--color-chosen) var(--start),
        var(--color-chosen) var(--end),
        var(--color-border-strong) var(--end)
      )
      center / 100% 3px no-repeat;
    touch-action: pan-y;
  }

  input::-webkit-slider-runnable-track {
    background: none;
  }

  input::-webkit-slider-thumb {
    appearance: none;
    width: var(--thumb);
    height: var(--thumb);
    border: none;
    border-radius: 50%;
    background: var(--color-chosen);
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.5);
    transition: transform var(--duration-fast) var(--easing-standard);
  }

  input:active::-webkit-slider-thumb {
    transform: scale(1.2);
  }

  input:disabled {
    opacity: 0.4;
  }

  input:focus-visible {
    outline: none;
  }

  input:focus-visible::-webkit-slider-thumb {
    outline: 2px solid var(--color-focus-ring);
    outline-offset: 3px;
  }
</style>

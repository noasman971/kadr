<!--
  A slider with a few named steps (the export's resolution, frame rate and bit
  rate): sliding or tapping, the finger lands on the nearest one, and each name
  can be tapped; every new step ticks. A finger going up or down scrolls the
  sheet instead (`gestures/sliderGesture.ts`).
-->
<script lang="ts" generics="Value">
  import { hapticTick } from "../gestures/haptics";
  import { SliderGesture } from "../gestures/sliderGesture";

  interface Props {
    label: string;
    /** What the chosen step means, in a few words, under the label. */
    hint?: string;
    steps: Array<{ value: Value; name: string }>;
    chosen: Value;
    onChoose: (value: Value) => void;
  }

  let { label, hint, steps, chosen, onChoose }: Props = $props();

  const last = $derived(Math.max(1, steps.length - 1));
  const index = $derived(Math.max(0, steps.findIndex((step) => step.value === chosen)));

  let rail: HTMLElement | undefined = $state();

  function choose(next: number): void {
    const step = steps[next];
    if (step && next !== index) {
      hapticTick();
      onChoose(step.value);
    }
  }

  const gesture = new SliderGesture({
    scaleOf: () => {
      const { left, width } = rail?.getBoundingClientRect() ?? { left: 0, width: 0 };
      return { left, width, minimum: 0, maximum: last, step: 1 };
    },
    shown: () => index,
    slide: choose,
    finish: () => undefined,
    putBack: (before) => {
      const step = steps[before];
      if (step) {
        onChoose(step.value);
      }
    },
  });
</script>

<svelte:window onscrollcapture={(event) => gesture.scrolled(event.timeStamp)} />

<div class="setting">
  <div class="words">
    <span class="label">{label}</span>
    {#if hint}<span class="hint">{hint}</span>{/if}
  </div>
  <div class="slider" style:--part={index / last}>
    <div class="rail" aria-hidden="true" bind:this={rail}>
      {#each steps as step, place (place)}
        <span class="dot" class:passed={place <= index} style:left={`${(place / last) * 100}%`}></span>
      {/each}
    </div>
    <input
      type="range"
      min="0"
      max={last}
      step="1"
      value={index}
      aria-label={label}
      aria-valuetext={steps[index]?.name}
      {...gesture.handlers}
    />
    <span class="thumb" aria-hidden="true"></span>
  </div>
  <div class="names" aria-hidden="true">
    {#each steps as step, place (place)}
      <button type="button" tabindex="-1" class:chosen={place === index} style:left={`${(place / last) * 100}%`} onclick={() => choose(place)}>
        {step.name}
      </button>
    {/each}
  </div>
</div>

<style>
  .setting {
    --inset: 14px;
  }

  .words {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
  }

  .label {
    font-weight: var(--font-weight-semibold);
  }

  .hint {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .slider {
    position: relative;
    height: var(--touch-target-small);
    margin: 0 var(--inset);
  }

  .rail {
    position: absolute;
    top: 50%;
    left: 0;
    right: 0;
    height: 4px;
    margin-top: -2px;
    border-radius: 2px;
    background: linear-gradient(to right, var(--color-chosen) calc(var(--part) * 100%), var(--color-bg-active) 0);
  }

  .dot {
    position: absolute;
    top: -2px;
    width: 8px;
    height: 8px;
    margin-left: -4px;
    border-radius: 50%;
    background: var(--color-bg-active);
  }

  .dot.passed {
    background: var(--color-chosen);
  }

  .thumb {
    position: absolute;
    top: 50%;
    left: calc(var(--part) * 100%);
    width: 22px;
    height: 22px;
    margin: -11px 0 0 -11px;
    border-radius: 50%;
    background: var(--color-chosen);
    box-shadow: 0 1px 4px rgb(0 0 0 / 45%);
    pointer-events: none;
    transition: left var(--duration-fast) var(--easing-standard);
  }

  input {
    position: absolute;
    inset: 0 calc(-1 * var(--inset));
    width: calc(100% + 2 * var(--inset));
    height: 100%;
    margin: 0;
    opacity: 0;
    touch-action: pan-y;
  }

  input:focus-visible + .thumb {
    outline: 2px solid var(--color-accent);
  }

  .names {
    position: relative;
    height: 28px;
    margin: -4px var(--inset) 0;
  }

  .names button {
    position: absolute;
    top: 0;
    min-width: 40px;
    height: 28px;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-text-secondary);
    font: inherit;
    font-size: var(--font-size-label);
    white-space: nowrap;
    transform: translateX(-50%);
  }

  .names button.chosen {
    color: var(--color-text);
    font-weight: var(--font-weight-semibold);
  }
</style>

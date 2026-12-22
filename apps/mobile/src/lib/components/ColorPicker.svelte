<!--
  A free colour: a square of how vivid and how bright, and a line of hues. The
  colour under the finger is tried out on the preview (`onTry`), and chosen
  when it lifts. Android's web view has no colour field of its own to open.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";

  import { hexOf, hueColorOf, isSameColor } from "../titles/colors";
  import { translate } from "../i18n/translate";

  interface Props {
    /** `#RRGGBB`. */
    color: string;
    onTry: (color: string) => void;
    onChoose: (color: string) => void;
  }

  let { color, onTry, onChoose }: Props = $props();

  // A grey keeps the hue it was made from, which its code does not say.
  let shown = $state(untrack(() => hueColorOf(color)));
  $effect(() => {
    if (!isSameColor(hexOf(untrack(() => shown)), color) && !isHeld) {
      shown = hueColorOf(color);
    }
  });
  let isHeld = $state(false);

  let picker: HTMLElement | undefined = $state();
  // Opened at the bottom of a sheet, it comes into sight whole.
  onMount(() => picker?.scrollIntoView({ behavior: "smooth", block: "nearest" }));

  /** Where a finger is in `event`'s element, from 0 to 1 each way. */
  function placeIn(event: PointerEvent): { x: number; y: number } {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const within = (value: number): number => Math.min(Math.max(value, 0), 1);
    return { x: within((event.clientX - box.left) / box.width), y: within((event.clientY - box.top) / box.height) };
  }

  function press(event: PointerEvent): void {
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    isHeld = true;
  }

  function moveShade(event: PointerEvent): void {
    if (isHeld) {
      const { x, y } = placeIn(event);
      shown = { ...shown, saturation: x, brightness: 1 - y };
      onTry(hexOf(shown));
    }
  }

  function moveHue(event: PointerEvent): void {
    if (isHeld) {
      // A grey shows no hue: choosing one makes it vivid.
      const isGrey = shown.saturation < 0.05 || shown.brightness < 0.05;
      shown = { hue: placeIn(event).x * 359, saturation: isGrey ? 1 : shown.saturation, brightness: isGrey ? 1 : shown.brightness };
      onTry(hexOf(shown));
    }
  }

  function lift(): void {
    if (isHeld) {
      isHeld = false;
      onChoose(hexOf(shown));
    }
  }
</script>

<div class="picker" bind:this={picker}>
  <div
    class="shade"
    role="img"
    aria-label={translate("title.shade")}
    style:--hue={shown.hue}
    onpointerdown={(event) => {
      press(event);
      moveShade(event);
    }}
    onpointermove={moveShade}
    onpointerup={lift}
    onpointercancel={lift}
  >
    <span
      class="thumb"
      style:left={`${shown.saturation * 100}%`}
      style:top={`${(1 - shown.brightness) * 100}%`}
      style:background={hexOf(shown)}
    ></span>
  </div>
  <div
    class="hue"
    role="img"
    aria-label={translate("title.hue")}
    onpointerdown={(event) => {
      press(event);
      moveHue(event);
    }}
    onpointermove={moveHue}
    onpointerup={lift}
    onpointercancel={lift}
  >
    <span class="thumb" style:left={`${(shown.hue / 359) * 100}%`} style:background={`hsl(${shown.hue} 100% 50%)`}></span>
  </div>
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 4px 0;
    scroll-margin-bottom: 12px;
  }

  .shade,
  .hue {
    position: relative;
    touch-action: none;
  }

  .shade {
    height: 112px;
    border-radius: var(--control-radius);
    background:
      linear-gradient(to top, #000000, transparent),
      linear-gradient(to right, #ffffff, hsl(var(--hue) 100% 50%));
  }

  .hue {
    height: 32px;
    display: flex;
    align-items: center;
  }

  .hue::before {
    content: "";
    width: 100%;
    height: 14px;
    border-radius: var(--radius-full);
    background: linear-gradient(to right, #ff0000, #ffff00, #00ff00, #00ffff, #0000ff, #ff00ff, #ff0000);
  }

  .thumb {
    position: absolute;
    width: 24px;
    height: 24px;
    margin: -12px 0 0 -12px;
    border: 3px solid #ffffff;
    border-radius: 50%;
    box-shadow: 0 1px 4px rgb(0 0 0 / 0.5);
    pointer-events: none;
  }

  .hue .thumb {
    top: 50%;
  }
</style>

<!--
  A colour, on one line the thumb scrolls: none where that means something,
  then any colour (its own square and line of hues opens underneath), then the
  ones used most.
-->
<script lang="ts">
  import ColorPicker from "./ColorPicker.svelte";
  import NoneMark from "./NoneMark.svelte";
  import { translate } from "../i18n/translate";
  import { isSameColor } from "../titles/colors";
  import { SWATCHES } from "../titles/titleStyle";

  interface Props {
    label: string;
    /** The colour now, `null` for none. */
    color: string | null;
    /** Offers no colour at all, first. */
    hasNone: boolean;
    onTry: (color: string) => void;
    onChoose: (color: string | null) => void;
  }

  let { label, color, hasNone, onTry, onChoose }: Props = $props();

  let isPicking = $state(false);
  const isSwatch = $derived(color !== null && SWATCHES.some((swatch) => isSameColor(swatch, color)));

  function choose(chosen: string | null): void {
    isPicking = false;
    onChoose(chosen);
  }
</script>

<div class="row" role="radiogroup" aria-label={label}>
  {#if hasNone}
    {@const isChosen = !isPicking && color === null}
    <button type="button" role="radio" aria-checked={isChosen} aria-label={translate("title.noColor")} class:chosen={isChosen} onclick={() => choose(null)}>
      <span class="circle none"><NoneMark size={28} /></span>
    </button>
  {/if}
  {#each SWATCHES as swatch (swatch)}
    {@const isChosen = !isPicking && color !== null && isSameColor(swatch, color)}
    <button type="button" role="radio" aria-checked={isChosen} aria-label={translate("title.colorNamed", { color: swatch })} class:chosen={isChosen} onclick={() => choose(swatch)}>
      <span class="circle" style:background={swatch}></span>
    </button>
  {/each}
  <button
    type="button"
    role="radio"
    aria-checked={isPicking || (color !== null && !isSwatch)}
    aria-label={translate("title.freeColor")}
    class="free"
    class:chosen={isPicking || (color !== null && !isSwatch)}
    onclick={() => (isPicking = !isPicking)}
  >
    <span class="circle" style:--center={color?.slice(0, 7) ?? "transparent"}></span>
  </button>
</div>
{#if isPicking}
  <ColorPicker color={color?.slice(0, 7) ?? "#FF6B4A"} {onTry} {onChoose} />
{/if}

<style>
  .row {
    display: flex;
    margin: 0 -20px 8px;
    padding: 0 14px;
    overflow-x: auto;
    scrollbar-width: none;
  }

  button {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 42px;
    height: var(--touch-target-small);
    padding: 0;
    border: none;
    background: none;
  }

  /* Any colour stays in sight at the end of the line. */
  .free {
    position: sticky;
    right: -14px;
    width: 52px;
    margin-right: -14px;
    background: linear-gradient(to right, transparent, var(--color-bg-raised) 10px);
  }

  .circle {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.18);
  }

  .none {
    display: grid;
    place-items: center;
    box-shadow: none;
  }

  .free .circle {
    background:
      radial-gradient(circle, var(--center) 0 7px, var(--color-bg-raised) 7.5px 9px, transparent 9.5px),
      conic-gradient(#ff4d4d, #ffd84d, #5ed37a, #38bdf8, #7c6cff, #ff5cc0, #ff4d4d);
    box-shadow: none;
  }

  .chosen .circle {
    outline: 2px solid var(--color-chosen);
    outline-offset: 2px;
  }
</style>

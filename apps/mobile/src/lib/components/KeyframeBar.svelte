<!--
  The keyframes of `target` around the playhead (phase 9r, decision record
  0144): the one before, the diamond (filled on a keyframe, a tap removes it;
  hollow elsewhere, a tap adds one), the one after. In the Sound sheet for the
  volume, and the diamond alone in the transport row for the selection, whose
  keyframes are tapped on the timeline.
-->
<script lang="ts">
  import Icon from "./Icon.svelte";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import type { KeyedTarget } from "../state/keyframeTool.svelte";

  interface Props {
    target: KeyedTarget;
    /** What it keys, read aloud: "Keyframes", or "Keyframes of the volume". */
    label: string;
    /** Leaves out the arrows. */
    isDiamondAlone?: boolean;
  }

  let { target, label, isDiamondAlone = false }: Props = $props();

  const tool = editorSession.keyframes;
  const place = $derived(tool.placeOf(target));
</script>

<div class="keyframes" role="group" aria-label={label}>
  {#if !isDiamondAlone}
    <button
      type="button"
      aria-label={translate("keyframes.previous")}
      disabled={place.previous === null}
      onclick={() => tool.goToPrevious(target)}
    >
      <Icon name="chevronLeft" size={20} />
    </button>
  {/if}
  <button
    type="button"
    aria-label={translate(place.here === null ? "keyframes.add" : "keyframes.remove")}
    disabled={!place.isOnClip}
    onclick={() => void tool.toggle(target)}
  >
    <Icon name="diamond" size={22} filled={place.here !== null} />
  </button>
  {#if !isDiamondAlone}
    <button
      type="button"
      aria-label={translate("keyframes.next")}
      disabled={place.next === null}
      onclick={() => tool.goToNext(target)}
    >
      <Icon name="chevronRight" size={20} />
    </button>
  {/if}
</div>

<style>
  .keyframes {
    display: flex;
    align-items: center;
    justify-content: flex-end;
  }

  button {
    display: grid;
    place-items: center;
    width: var(--touch-target-small);
    height: var(--touch-target-small);
    padding: 0;
    border: none;
    border-radius: 50%;
    background: none;
    color: var(--color-text);
  }

  button:disabled {
    opacity: 0.3;
  }
</style>

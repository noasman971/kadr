<!--
  A sheet rising from the bottom of the screen, within thumb reach. Tapping
  outside it, its check mark, the phone's back button or pulling its top down
  closes it: what it changes is already done. A tool's sheet leaves the preview
  in sight above it (decision record 0145); one that asks a question of its own
  (`dims`) darkens the rest of the screen, may be taller, and has a cross. One
  with much to show (`grows`) keeps one height from tab to tab, and its top
  pulled up makes it tall; pulled down, it goes back, then closes. While the
  keyboard is up, one with a field (`keyboard`) keeps only its top, above it.
-->
<script lang="ts">
  import { onDestroy, onMount, type Snippet } from "svelte";

  import Icon from "./Icon.svelte";
  import { translate } from "../i18n/translate";
  import { addBackStep } from "../state/backSteps";
  import type { KeyboardSpace } from "../state/keyboardSpace.svelte";
  import { sheetSpace } from "../state/sheetSpace.svelte";

  interface Props {
    title: string;
    onClose: () => void;
    /** Darkens the screen behind, for a sheet that does not act on the preview. */
    dims?: boolean;
    /** Stays until its own buttons say otherwise: a touch beside it must not stop an export. */
    isLocked?: boolean;
    /** Keeps its height whatever it shows, and grows when its top is pulled up. */
    grows?: boolean;
    /** Stands in the title's place, beside the check mark (a text field). */
    heading?: Snippet;
    /** Stays under the title while the rest scrolls (tabs). */
    pinned?: Snippet;
    /** The keyboard's place, for a sheet with a field. */
    keyboard?: KeyboardSpace;
    children: Snippet;
  }

  let {
    title,
    onClose,
    dims = false,
    isLocked = false,
    grows = false,
    heading,
    pinned,
    keyboard,
    children,
  }: Props = $props();

  /** How far the top is pulled down before the sheet closes, in CSS pixels. */
  const PULL_TO_CLOSE = 70;
  /** How far a finger moves before it pulls rather than taps: a sheet's field and tabs are pulled too. */
  const PULL_START = 8;
  /** How far it is pulled up before a sheet that grows is tall. */
  const PULL_TO_GROW = 30;

  let isTall = $state(false);
  const isAboveKeyboard = $derived(keyboard?.isUp ?? false);

  let height = $state(0);
  /** The finger pulling the sheet down: where it started, and how far it went. */
  let pull = $state<{ pointerId: number; startY: number; distance: number } | null>(null);
  /** A finger down on the top that has not pulled yet. */
  let touched: { pointerId: number; startY: number } | null = null;

  onMount(() => addBackStep(closeUnlessLocked, "sheet"));

  function closeUnlessLocked(): void {
    if (!isLocked) {
      onClose();
    }
  }

  function startPulling(event: PointerEvent): void {
    // A finger in the words being typed moves the cursor.
    const isElsewhere = event.target instanceof Element && event.target.closest("input, textarea:focus");
    touched = isElsewhere ? null : { pointerId: event.pointerId, startY: event.clientY };
  }

  function pullDown(event: PointerEvent): void {
    if (touched?.pointerId === event.pointerId && Math.abs(event.clientY - touched.startY) > PULL_START) {
      (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
      pull = { ...touched, distance: 0 };
      touched = null;
    }
    if (pull?.pointerId === event.pointerId) {
      const distance = event.clientY - pull.startY;
      pull = { ...pull, distance: grows && !isTall ? distance : Math.max(0, distance) };
    }
  }

  function stopPulling(event: PointerEvent): void {
    touched = null;
    if (pull?.pointerId !== event.pointerId) {
      return;
    }
    const distance = event.type === "pointerup" ? pull.distance : 0;
    pull = null;
    if (distance < -PULL_TO_GROW) {
      isTall = true;
    } else if (distance > PULL_TO_CLOSE) {
      if (isTall) {
        isTall = false;
      } else {
        closeUnlessLocked();
      }
    }
  }

  // Another sheet may be open under this one: each has its own place.
  const place = Symbol("sheet");
  $effect(() => sheetSpace.cover(place, dims ? 0 : height + (keyboard?.covers ?? 0)));
  onDestroy(() => sheetSpace.close(place));
</script>

<div class="backdrop" class:dims role="presentation" onclick={closeUnlessLocked}></div>
<div
  class="sheet"
  class:dims
  class:grows
  class:tall={isTall}
  class:pulled={pull !== null}
  class:above-keyboard={isAboveKeyboard}
  style:bottom={isAboveKeyboard ? `${keyboard?.covers ?? 0}px` : null}
  role="dialog"
  aria-modal="true"
  aria-label={title}
  bind:offsetHeight={height}
  style:transform={pull && pull.distance > 0 ? `translateY(${pull.distance}px)` : null}
  style:--pulled-up={pull && pull.distance < 0 ? `${-pull.distance}px` : null}
>
  <div class="top" role="presentation" onpointerdown={startPulling} onpointermove={pullDown} onpointerup={stopPulling} onpointercancel={stopPulling}>
    <header>
      {#if grows}
        <span class="grip" aria-hidden="true"></span>
      {/if}
      {#if heading}
        {@render heading()}
      {:else}
        <h2>{title}</h2>
      {/if}
      {#if !isLocked}
        <button class="close" type="button" aria-label={translate(dims ? "sheet.close" : "sheet.done")} onclick={onClose}>
          <Icon name={dims ? "close" : "check"} size={22} />
        </button>
      {/if}
    </header>
    {@render pinned?.()}
  </div>
  <div class="content">
    {@render children()}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 10;
  }

  .backdrop.dims {
    background: var(--backdrop);
  }

  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    max-height: 54%;
    display: flex;
    flex-direction: column;
    background: var(--color-bg-raised);
    border-radius: var(--sheet-radius) var(--sheet-radius) 0 0;
    padding-bottom: var(--safe-bottom);
    z-index: 11;
    transition: transform var(--duration-normal) var(--easing-standard);
    animation: rise var(--duration-normal) var(--easing-standard);
  }

  .sheet.pulled {
    transition: none;
  }

  @keyframes rise {
    from {
      transform: translateY(40%);
      opacity: 0;
    }
  }

  .sheet.dims {
    max-height: 80%;
  }

  .sheet.grows {
    height: calc(46% + var(--pulled-up, 0px));
    max-height: 88%;
    transition:
      height var(--duration-normal) var(--easing-standard),
      transform var(--duration-normal) var(--easing-standard);
  }

  .sheet.grows.tall {
    height: 88%;
  }

  .sheet.grows.pulled {
    transition: none;
  }

  .grows .content {
    flex: 1;
  }

  .sheet.grows.above-keyboard {
    height: auto;
    padding-bottom: 0;
  }

  .above-keyboard .content {
    display: none;
  }

  .grip {
    position: absolute;
    top: 6px;
    left: 50%;
    width: 32px;
    height: 4px;
    margin-left: -16px;
    border-radius: var(--radius-full);
    background: var(--color-bg-active);
  }

  .grows header {
    padding-top: 10px;
  }

  .top {
    /* Tabs still scroll sideways. */
    touch-action: pan-x;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: calc(var(--touch-target) + 4px);
    padding: 4px 6px 0 20px;
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-semibold);
  }

  .close {
    width: var(--touch-target);
    height: var(--touch-target);
    display: grid;
    place-items: center;
    border: none;
    border-radius: var(--radius-full);
    background: transparent;
    color: var(--color-text);
  }

  .close:active {
    background: var(--color-bg-active);
  }

  .content {
    overflow-y: auto;
    padding: 4px 20px 20px;
    overscroll-behavior: contain;
    -webkit-user-select: text;
    user-select: text;
  }
</style>

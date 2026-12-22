<!--
  A sheet rising from the bottom of the screen, within thumb reach. Tapping
  outside it or the close button closes it. A tool's sheet leaves the preview in
  sight above it (decision record 0145); one that asks a question of its own
  (`dims`) darkens the rest of the screen and may be taller.
-->
<script lang="ts">
  import { onDestroy, type Snippet } from "svelte";

  import Icon from "./Icon.svelte";
  import { translate } from "../i18n/translate";
  import { sheetSpace } from "../state/sheetSpace.svelte";

  interface Props {
    title: string;
    onClose: () => void;
    /** Darkens the screen behind, for a sheet that does not act on the preview. */
    dims?: boolean;
    children: Snippet;
  }

  let { title, onClose, dims = false, children }: Props = $props();

  let height = $state(0);

  $effect(() => {
    sheetSpace.height = dims ? 0 : height;
  });
  onDestroy(() => {
    sheetSpace.height = 0;
  });
</script>

<div class="backdrop" class:dims role="presentation" onclick={onClose}></div>
<div class="sheet" class:dims role="dialog" aria-modal="true" aria-label={title} bind:offsetHeight={height}>
  <header>
    <h2>{title}</h2>
    <button class="close" type="button" aria-label={translate("sheet.close")} onclick={onClose}>
      <Icon name="close" size={22} />
    </button>
  </header>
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
    box-shadow: var(--shadow-popover);
    padding-bottom: var(--safe-bottom);
    z-index: 11;
  }

  .sheet.dims {
    max-height: 80%;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 4px 4px 0 20px;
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
    color: var(--color-text-secondary);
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

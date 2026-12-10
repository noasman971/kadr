<!--
  A sheet rising from the bottom of the screen, within thumb reach, over a dim
  backdrop. Tapping the backdrop or the close button closes it.
-->
<script lang="ts">
  import type { Snippet } from "svelte";

  import Icon from "./Icon.svelte";

  interface Props {
    title: string;
    onClose: () => void;
    children: Snippet;
  }

  let { title, onClose, children }: Props = $props();
</script>

<div class="backdrop" role="presentation" onclick={onClose}></div>
<div class="sheet" role="dialog" aria-modal="true" aria-label={title}>
  <header>
    <h2>{title}</h2>
    <button class="close" type="button" aria-label="Close" onclick={onClose}>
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
    background: var(--backdrop);
    z-index: 10;
  }

  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    max-height: 75%;
    display: flex;
    flex-direction: column;
    background: var(--color-bg-raised);
    border-radius: var(--sheet-radius) var(--sheet-radius) 0 0;
    box-shadow: var(--shadow-popover);
    padding-bottom: var(--safe-bottom);
    z-index: 11;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 0 20px;
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-title);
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
  }

  .close:active {
    background: var(--color-bg-active);
  }

  .content {
    overflow-y: auto;
    padding: 8px 20px 20px;
    -webkit-user-select: text;
    user-select: text;
  }
</style>

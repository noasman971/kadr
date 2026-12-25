<!--
  What the editor has to say (decision record 0147), floating over the bottom
  of the preview so that nothing moves when it comes and goes: what is under
  way, what was just undone, what was just done to many clips (with an Undo,
  within reach over an open sheet), or what stays until it is closed, a failure
  or files that are missing.
-->
<script lang="ts">
  import Icon from "./Icon.svelte";
  import { translate } from "../i18n/translate";

  interface Props {
    failure: string | null;
    /** What is said when nothing failed. */
    notice: string | null;
    /** Whether the notice stays until it is closed. */
    isNoticeKept: boolean;
    onDismiss: () => void;
    onDismissNotice: () => void;
    /** Undoes what the notice tells of; `null` when there is nothing to undo. */
    onUndo?: (() => void) | null;
  }

  let { failure, notice, isNoticeKept, onDismiss, onDismissNotice, onUndo = null }: Props = $props();
</script>

{#snippet closeButton(onClose: () => void)}
  <button type="button" aria-label={translate("failure.dismiss")} onclick={onClose}>
    <Icon name="close" size={18} />
  </button>
{/snippet}

{#if failure}
  <div class="notice closable failure" role="alert">
    <span>{failure}</span>
    {@render closeButton(onDismiss)}
  </div>
{:else if notice && isNoticeKept}
  <div class="notice closable" role="status">
    <span>{notice}</span>
    {@render closeButton(onDismissNotice)}
  </div>
{:else if notice && onUndo}
  <div class="notice closable over-sheets" role="status">
    <span>{notice}</span>
    <button class="undo" type="button" onclick={onUndo}>{translate("editor.undo")}</button>
  </div>
{:else if notice}
  <div class="notice" role="status"><span>{notice}</span></div>
{/if}

<style>
  .notice {
    position: absolute;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    z-index: 2;
    max-width: calc(100% - 32px);
    width: max-content;
    padding: 9px 16px;
    border-radius: 20px;
    background: rgba(20, 20, 20, 0.88);
    color: var(--color-text);
    font-size: var(--font-size-label);
    text-align: center;
    pointer-events: none;
    animation: rise var(--duration-normal) var(--easing-standard);
  }

  /* A file's name may be one long word. */
  .notice span {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .closable {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 6px 6px 16px;
    text-align: start;
    pointer-events: auto;
  }

  /* A sheet covers the screen to close on a touch beside it: this one is for the Undo. */
  .over-sheets {
    z-index: 12;
  }

  .failure {
    background: #4a1518;
  }

  button {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: var(--touch-target-small);
    height: var(--touch-target-small);
    border: none;
    border-radius: 50%;
    background: none;
  }

  .undo {
    width: auto;
    padding: 0 12px;
    color: var(--color-text);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  @keyframes rise {
    from {
      opacity: 0;
      transform: translate(-50%, 6px);
    }
  }
</style>

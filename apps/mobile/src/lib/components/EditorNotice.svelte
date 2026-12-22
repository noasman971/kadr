<!--
  What the editor has to say (decision record 0147), floating over the bottom
  of the preview so that nothing moves when it comes and goes: what is under
  way, what was just undone, or what failed, which stays until it is closed.
-->
<script lang="ts">
  import Icon from "./Icon.svelte";
  import { translate } from "../i18n/translate";

  interface Props {
    failure: string | null;
    /** What is said when nothing failed. */
    notice: string | null;
    onDismiss: () => void;
  }

  let { failure, notice, onDismiss }: Props = $props();
</script>

{#if failure}
  <div class="notice failure" role="alert">
    <span>{failure}</span>
    <button type="button" aria-label={translate("failure.dismiss")} onclick={onDismiss}>
      <Icon name="close" size={18} />
    </button>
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

  .failure {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 6px 6px 16px;
    background: #4a1518;
    text-align: start;
    pointer-events: auto;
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

  @keyframes rise {
    from {
      opacity: 0;
      transform: translate(-50%, 6px);
    }
  }
</style>

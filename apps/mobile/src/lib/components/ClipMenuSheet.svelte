<!--
  The clip menu (phase 9n, decision record 0153): a long press on a clip of
  the touch timeline, released without moving, opens it. Duplicate, Freeze
  frame (the picture at the playhead, held for three seconds), Replace (a
  video from the photo picker) and Mirror; each is one undo step
  (`clipMenuTool.svelte.ts`).
-->
<script lang="ts">
  import BottomSheet from "./BottomSheet.svelte";
  import Icon from "./Icon.svelte";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const menu = editorSession.clipMenu;
  const clip = $derived(menu.clip);
</script>

<BottomSheet dims title={clip?.name ?? translate("clipMenu.title")} onClose={() => menu.close()}>
  {#if clip}
    <div class="menu" role="menu" aria-label={translate("clipMenu.title")}>
      <button class="item" type="button" role="menuitem" onclick={() => void menu.duplicate()}>
        <Icon name="copy" size={22} />
        {translate("clipMenu.duplicate")}
      </button>
      {#if menu.canFreeze}
        <button class="item" type="button" role="menuitem" onclick={() => void menu.freeze()}>
          <Icon name="snowflake" size={22} />
          <span class="words">
            {translate("clipMenu.freeze")}
            <span class="hint">{translate("clipMenu.freezeHint")}</span>
          </span>
        </button>
      {/if}
      {#if menu.canReplace}
        <button class="item" type="button" role="menuitem" disabled={editorSession.isBusy} onclick={() => void menu.replace()}>
          <Icon name="film" size={22} />
          <span class="words">
            {translate("clipMenu.replace")}
            <span class="hint">{translate("clipMenu.replaceHint")}</span>
          </span>
        </button>
      {/if}
      {#if menu.canMirror}
        <button class="item" type="button" role="menuitem" onclick={() => void menu.mirror()}>
          <Icon name="flipHorizontal" size={22} />
          {translate("clipMenu.mirror")}
        </button>
      {/if}
    </div>
  {/if}
</BottomSheet>

<style>
  .menu {
    display: flex;
    flex-direction: column;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 14px;
    min-height: var(--touch-target);
    padding: 6px 4px;
    border: none;
    border-bottom: 1px solid var(--color-border);
    background: transparent;
    color: var(--color-text);
    font: inherit;
    text-align: start;
  }

  .item:last-child {
    border-bottom: none;
  }

  .item:disabled {
    opacity: 0.4;
  }

  .words {
    display: flex;
    flex-direction: column;
  }

  .hint {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }
</style>

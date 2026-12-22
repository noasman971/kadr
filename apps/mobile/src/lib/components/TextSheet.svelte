<!--
  Everything about a title in one sheet (decision record 0155): its words on
  top, beside the check mark, then its templates, fonts, style, letterings,
  animations and the looks saved on the phone. The preview stays in sight
  above, where the title can still be moved; with the keyboard up, only the
  words and the tabs stand on it.

  Every choice is one undo step, sent for the title and the project the sheet
  was opened on (`titleTool.svelte.ts`).
-->
<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import TextAnimationsTab from "./TextAnimationsTab.svelte";
  import TextEffectsTab from "./TextEffectsTab.svelte";
  import TextFontsTab from "./TextFontsTab.svelte";
  import TextPresetsTab from "./TextPresetsTab.svelte";
  import TextStyleTab from "./TextStyleTab.svelte";
  import TextTemplatesTab from "./TextTemplatesTab.svelte";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { followKeyboard, keyboardSpace } from "../state/keyboardSpace.svelte";
  import { TEXT_TABS, type TextTab } from "../state/titleTool.svelte";
  import { textTiles } from "../titles/textTiles";

  const tool = editorSession.title;
  const TAB_OPTIONS = TEXT_TABS.map((tab) => ({ value: tab, label: translate(`title.tab.${tab}`) }));
  /** The most lines of words the field shows at once. */
  const MOST_LINES = 3;

  let field: HTMLTextAreaElement | undefined = $state();
  let tabs: HTMLElement | undefined = $state();

  onMount(followKeyboard);

  $effect(() => {
    if (tool.typingAsked > 0) {
      field?.focus();
    }
  });

  // The keyboard put away with the phone's own button leaves the field.
  let wasKeyboardUp = false;
  $effect(() => {
    if (wasKeyboardUp && !keyboardSpace.isUp) {
      field?.blur();
    }
    wasKeyboardUp = keyboardSpace.isUp;
  });

  // The open tab stays in sight on its line.
  $effect(() => {
    void tool.tab;
    tabs?.querySelector("[aria-checked=true]")?.scrollIntoView({ behavior: "smooth", inline: "center", block: "nearest" });
  });

  // The field is as tall as its words, up to a few lines.
  $effect(() => {
    void tool.words;
    if (field) {
      field.style.height = "auto";
      const lineHeight = Number.parseFloat(getComputedStyle(field).lineHeight);
      const padding = field.offsetHeight - field.clientHeight + 20;
      field.style.height = `${Math.min(field.scrollHeight, MOST_LINES * lineHeight + padding)}px`;
    }
  });

  // What was just chosen plays once on the preview.
  $effect(() => {
    void editorSession.playheadTicks;
    void editorSession.isPlaying;
    untrack(() => tool.followMotion());
  });

  // The tiles stand still while the preview plays, or the keyboard hides them.
  $effect(() => {
    if (editorSession.isPlaying || keyboardSpace.isUp) {
      textTiles.pause();
    } else {
      textTiles.play();
    }
  });
  onDestroy(() => textTiles.close());

  /** A tab opens where its chosen tile is. */
  function showChosenTile(tab: HTMLElement): void {
    tab.querySelector(".grid [aria-checked=true]")?.scrollIntoView({ block: "center" });
  }

  function chooseTab(tab: TextTab): void {
    field?.blur();
    tool.tab = tab;
  }

  /** A finger on the picture adds a title still being typed, as leaving the field does: the next one can move it. */
  function addBeforeMoving(event: PointerEvent): void {
    if (tool.clipId === null && event.target instanceof Element && event.target.closest(".preview")) {
      void tool.commitWords();
    }
  }
</script>

<svelte:window onpointerdowncapture={addBeforeMoving} />

<BottomSheet title={translate("editor.text")} onClose={() => tool.close()} grows keyboard={keyboardSpace}>
  {#snippet heading()}
    <textarea
      bind:this={field}
      value={tool.words}
      rows="1"
      aria-label={translate("title.words")}
      placeholder={translate("title.placeholder")}
      autocapitalize="sentences"
      oninput={(event) => tool.type(event.currentTarget.value)}
      onblur={() => void tool.commitWords()}
    ></textarea>
  {/snippet}
  {#snippet pinned()}
    <div class="tabs" bind:this={tabs}>
      <ChoiceChips label={translate("title.tabs")} options={TAB_OPTIONS} chosen={tool.tab} onChoose={chooseTab} asTabs />
    </div>
  {/snippet}
  {#key `${tool.tab} ${tool.library !== null}`}
    <div use:showChosenTile>
      {#if tool.tab === "style"}
        <TextStyleTab />
      {:else if tool.library}
        {#if tool.tab === "templates"}
          <TextTemplatesTab library={tool.library} />
        {:else if tool.tab === "fonts"}
          <TextFontsTab library={tool.library} />
        {:else if tool.tab === "effects"}
          <TextEffectsTab library={tool.library} />
        {:else if tool.tab === "animations"}
          <TextAnimationsTab library={tool.library} />
        {:else}
          <TextPresetsTab library={tool.library} />
        {/if}
      {/if}
    </div>
  {/key}
</BottomSheet>

<style>
  textarea {
    flex: 1;
    min-width: 0;
    margin: 6px 0;
    padding: 10px 14px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
    line-height: 20px;
    resize: none;
    scrollbar-width: none;
  }

  textarea:focus {
    outline: none;
  }

  /* Not typed in, it is part of what pulls the sheet. */
  textarea:not(:focus) {
    touch-action: none;
  }

  textarea::placeholder {
    color: var(--color-text-secondary);
  }

  .tabs {
    padding: 0 8px;
    border-bottom: 1px solid var(--color-bg-active);
  }

  /* They scroll sideways; up and down, they pull the sheet. */
  .tabs :global(.choices) {
    touch-action: pan-x;
  }
</style>

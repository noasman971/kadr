<!--
  The looks saved on this phone, for every project: the title's own is added
  in one tap, and one is taken away through *Edit* or a long press.
-->
<script lang="ts">
  import { tick } from "svelte";

  import type { TextLibraryView } from "$desktop/api/types";
  import { tileWords } from "$desktop/titles/tileWords";

  import Icon from "./Icon.svelte";
  import TextTile from "./TextTile.svelte";
  import TileGrid from "./TileGrid.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { textTiles } from "../titles/textTiles";

  let { library }: { library: TextLibraryView } = $props();

  const tool = editorSession.title;
  /** Each tile shows its cross. */
  let isEditing = $state(false);

  const items = $derived(
    library.titleStyles.styles
      .filter((style) => !style.isBuiltIn)
      .map((style) => ({ id: style.name, name: style.name, cycle: style.cycle ?? null })),
  );
  const areUnreadable = $derived(library.titleStyles.problem !== null);

  $effect(() => {
    if (items.length === 0) {
      isEditing = false;
    }
  });

  async function remove(name: string): Promise<void> {
    await tool.deleteSavedLook(name);
    // Its tile is gone: a look saved later under this name is drawn anew.
    await tick();
    textTiles.forget({ kind: "titleStyle", name });
  }

  function choose(name: string): void {
    if (isEditing) {
      void remove(name);
    } else {
      void tool.applySavedLook(name);
    }
  }

  function save(): void {
    isEditing = false;
    void tool.saveLook();
  }

  function longPress(event: Event): void {
    event.preventDefault();
    isEditing = true;
  }
</script>

<div class="bar">
  <button class="save" type="button" disabled={!tool.title || areUnreadable} onclick={save}>
    <Icon name="plus" size={18} />
    {translate("title.saveStyle")}
  </button>
  {#if items.length > 0}
    <button class="edit" type="button" onclick={() => (isEditing = !isEditing)}>
      {translate(isEditing ? "title.editStylesDone" : "title.editStyles")}
    </button>
  {/if}
</div>

{#if areUnreadable}
  <p>{translateDesktopText("titleStyle.savedUnreadable")}</p>
{:else if items.length === 0}
  <p>{translate("title.noStyles")}</p>
{:else}
  <div role="presentation" oncontextmenu={longPress}>
    <TileGrid
      label={translate("title.tab.presets")}
      {items}
      chosen={!isEditing && tool.chosen?.tab === "presets" ? tool.chosen.id : null}
      onChoose={(look) => choose(look.id)}
      aspectRatio={1.15}
      hidesNames
    >
      {#snippet tile(look)}
        <TextTile subject={{ kind: "titleStyle", name: look.id }} text={tileWords(look.name)} cycle={look.cycle} />
        {#if isEditing}
          <span class="cross"><Icon name="trash" size={20} /></span>
        {/if}
      {/snippet}
    </TileGrid>
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 0 12px;
  }

  button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: var(--touch-target-small);
    border: none;
    background: none;
    color: var(--color-text);
    font: inherit;
  }

  .save {
    padding: 0 16px 0 12px;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    font-weight: var(--font-weight-medium);
  }

  .save:disabled {
    opacity: 0.4;
  }

  .edit {
    padding: 0 4px;
    color: var(--color-text-secondary);
  }

  p {
    max-width: 280px;
    margin: 20px auto;
    color: var(--color-text-secondary);
    text-align: center;
    line-height: 1.4;
  }

  .cross {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgb(0 0 0 / 0.55);
    color: var(--color-text);
  }
</style>

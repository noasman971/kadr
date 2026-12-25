<!--
  The *Look* part of the picture sheet (decision record 0158): the clip's own
  frame with each of Kadr's looks, then a `.cube` file of the phone's. How strong
  the look is stays at the sheet's bottom while the tiles scroll, as the
  duration of the transitions does.
-->
<script lang="ts">
  import type { ClipView } from "$desktop/api/types";
  import { LOOK_TILES, NO_LOOK, chosenTileOf, isLookMissing, lookNameKey, lookTileProportion } from "$desktop/color/readyLooks";

  import Icon from "./Icon.svelte";
  import LookPicture from "./LookPicture.svelte";
  import NoneMark from "./NoneMark.svelte";
  import Slider from "./Slider.svelte";
  import TileGrid from "./TileGrid.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  let { clip }: { clip: ClipView } = $props();

  const tool = editorSession.picture;
  const pictures = $derived(tool.lookPictures);
  const tiles = LOOK_TILES.map((id) => ({ id, name: translateDesktopText(lookNameKey(id)) }));

  const chosen = $derived(chosenTileOf(clip.colorLut));
  /** The look from a file of the user's; Kadr's own are named by their tile. */
  const chosenFile = $derived(chosen === null ? clip.colorLut : null);

  $effect(() => tool.followLookTiles());
  $effect(() => () => tool.leaveLookTiles());
</script>

<div class="looks" aria-busy={tool.areLookPicturesComing}>
  <TileGrid
    label={translate("picture.tab.look")}
    items={tiles}
    {chosen}
    onChoose={(item) => void tool.chooseLookTile(item.id)}
    aspectRatio={lookTileProportion(editorSession.view, clip)}
  >
    {#snippet tile(item)}
      {#if pictures}
        <LookPicture picture={pictures[LOOK_TILES.indexOf(item.id)] ?? null} />
      {:else if tool.areLookPicturesComing}
        <span class="awaited" aria-hidden="true"></span>
      {:else if item.id === NO_LOOK}
        <NoneMark />
      {/if}
    {/snippet}
  </TileGrid>

  {#if chosenFile}
    <p class="file">
      <Icon name="palette" size={18} />
      {chosenFile.fileName}
    </p>
    {#if isLookMissing(chosenFile)}
      <p class="hint warning">{translateDesktopText("inspector.lutMissing", { name: `“${chosenFile.fileName}”` })}</p>
    {/if}
  {/if}
  <button class="import" type="button" disabled={editorSession.isBusy} onclick={() => void tool.chooseLook()}>
    <Icon name="palette" size={18} />
    {translate(chosenFile ? "picture.lookChange" : "picture.lookChoose")}
  </button>
  <p class="hint">{translate("picture.lookHint")}</p>

  {#if clip.colorLut}
    <div class="strength">
      <Slider
        label={translateDesktopText("inspector.lutStrength")}
        value={Math.round(clip.colorLut.strength * 100)}
        minimum={0}
        maximum={100}
        step={1}
        unit=" %"
        showsLive
        onCommit={(percent) => void tool.setLookStrength(percent / 100)}
      />
    </div>
  {/if}
</div>

<style>
  /* Over the content's own margins, so that the strength stays against the sheet's bottom. */
  .looks {
    display: flex;
    flex-direction: column;
    gap: 12px;
    box-sizing: border-box;
    min-height: calc(100% + 20px);
    margin: 0 -20px -20px;
    padding: 4px 20px 20px;
  }

  /* The first pictures of a large video take a moment. */
  .awaited {
    width: 100%;
    height: 100%;
    background: currentColor;
    opacity: 0.12;
    animation: breathe 1.2s ease-in-out infinite alternate;
  }

  @keyframes breathe {
    from {
      opacity: 0;
    }
  }

  .file {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .hint {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .warning {
    color: var(--color-warning);
  }

  .import {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: var(--touch-target-small);
    margin-top: 4px;
    padding: 0 16px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .import:disabled {
    opacity: 0.4;
  }

  .strength {
    position: sticky;
    bottom: -20px;
    margin: auto -20px -20px;
    padding: 8px 20px 6px;
    border-top: 1px solid var(--color-border);
    background: var(--color-bg-raised);
  }
</style>

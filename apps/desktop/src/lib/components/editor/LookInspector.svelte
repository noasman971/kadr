<!--
  A clip's colour look (docs/ux.md, "Adjust a clip"; decision record 0158): Kadr's
  own ones on the clip's own frame, a `.cube` file of the user's, how strong it
  is, and the same look on the track's other clips. The tiles follow the playhead
  once it rests, while the colour tab is shown. The section folds, for the
  settings under it, and stays folded for the other clips. Changes name the clip
  the section was opened on, like the rest of the inspector.
-->
<script module lang="ts">
  /** Kept while the app runs, whichever clip is selected. */
  let isOpen = $state(true);
</script>

<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { onDestroy, untrack } from "svelte";

  import { backend } from "../../api/backend";
  import type { RgbaPicture } from "../../api/binaryMessages";
  import type { ClipView, EditRequest } from "../../api/types";
  import { LookTileLoader, lookTilesWanted } from "../../color/lookTiles";
  import { LOOK_TILES, chosenTileOf, isLookMissing, lookNameKey, lookTileProportion, type LookTileId } from "../../color/readyLooks";
  import { quoted, t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";
  import CopyToClipsButton from "./CopyToClipsButton.svelte";
  import LookPicture from "./LookPicture.svelte";

  interface Props {
    clip: ClipView;
    /** The colour tab is the one shown. */
    isShown: boolean;
  }

  let { clip, isShown }: Props = $props();

  const clipId = untrack(() => clip.id);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  function currentClip(): ClipView | undefined {
    return editor.clipOfOpening(openingIdentity, clipId);
  }

  function edit(request: EditRequest): void {
    void editor.edit(request, openingIdentity);
  }

  let pictures = $state.raw<RgbaPicture[] | null>(null);
  let areComing = $state(false);
  const loader = new LookTileLoader(
    (wanted) => backend.getLookTiles(wanted.clipId, wanted.timeTicks, wanted.openingIdentity),
    (shown) => (pictures = shown),
    (coming) => (areComing = coming),
  );
  $effect(() => {
    // `clip` is another project's once Claude opened one.
    if (isShown && isOpen && editor.view?.openingIdentity === openingIdentity) {
      loader.want(lookTilesWanted(editor.view, clip, editor.playheadTicks));
    } else {
      loader.stop();
    }
  });
  onDestroy(() => loader.stop());

  const chosen = $derived(chosenTileOf(clip.colorLut));
  const strength = $derived((clip.colorLut?.strength ?? 0) * 100);
  /** The look from a file of the user's; Kadr's own are named by their tile. */
  const chosenFile = $derived(chosen === null ? clip.colorLut : null);

  function chooseTile(tile: LookTileId): void {
    void editor.chooseLookTile(clipId, tile, openingIdentity);
  }

  /** Asks for a `.cube` file; the back end reads it before the clip takes its look. */
  async function chooseFile(): Promise<void> {
    const file = await open({
      title: t("dialog.chooseLut"),
      multiple: false,
      directory: false,
      defaultPath: chosenFile && !chosenFile.isMissing ? chosenFile.filePath : undefined,
      filters: [{ name: t("dialog.lutFiles"), extensions: ["cube"] }],
    });
    // The clip may have been deleted while the dialog was open.
    if (typeof file === "string" && currentClip()) {
      await editor.chooseLutFile(clipId, file, openingIdentity);
    }
  }

  function setStrength(percent: number): void {
    if (currentClip()?.colorLut) {
      edit({ type: "setClipLut", clipId, changes: { strength: percent / 100 } });
    }
  }
</script>

<details class="section" bind:open={isOpen}>
  <summary>
    <h3>{t("looks.title")}</h3>
    {#if !isOpen && clip.colorLut}
      <span class="summary-look">{chosen ? t(lookNameKey(chosen)) : clip.colorLut.fileName}</span>
    {/if}
  </summary>
  <div class="body">
    <!-- Above the tiles, and there before a look is chosen: nothing moves under
         the pointer when one is. -->
    <div class="strength" class:off={!clip.colorLut}>
      <span class="strength-name">{t("inspector.lutStrength")}</span>
      <input
        type="range"
        min="0"
        max="100"
        step="1"
        aria-label={t("inspector.lutStrength")}
        disabled={!clip.colorLut}
        value={strength}
        onchange={(event) => setStrength(Number(event.currentTarget.value))}
      />
      <NumberField label={t("inspector.lutStrength")} hideLabel unit="%" min={0} max={100} disabled={!clip.colorLut} value={strength} onCommit={setStrength} />
    </div>
    <div
      class="tiles"
      class:coming={areComing}
      role="radiogroup"
      aria-label={t("looks.title")}
      aria-busy={areComing}
      style:--proportion={lookTileProportion(editor.view, clip)}
    >
      {#each LOOK_TILES as tile, index (tile)}
        <button type="button" role="radio" aria-checked={chosen === tile} title={t(lookNameKey(tile))} onclick={() => chooseTile(tile)}>
          <span class="picture"><LookPicture picture={pictures?.[index] ?? null} /></span>
          <span class="name">{t(lookNameKey(tile))}</span>
        </button>
      {/each}
    </div>

    <CopyToClipsButton {clipId} setting="look" {openingIdentity} />

    {#if chosenFile}
      <div class="file">
        <span class="file-name" title={chosenFile.filePath}>{chosenFile.fileName}</span>
        <IconButton size="small" label={t("inspector.lutChange")} onclick={() => void chooseFile()}>
          <Icon name="folderOpen" size={14} />
        </IconButton>
        <IconButton size="small" label={t("inspector.lutRemove")} onclick={() => edit({ type: "removeClipLut", clipId })}>
          <Icon name="trash" size={14} />
        </IconButton>
      </div>
      {#if isLookMissing(chosenFile)}
        <p class="hint missing"><Icon name="alert" size={12} />{t("inspector.lutMissing", { name: quoted(chosenFile.fileName) })}</p>
      {/if}
    {:else}
      <Button onclick={() => void chooseFile()}><Icon name="palette" size={14} />{t("inspector.lutChoose")}</Button>
      <p class="hint">{t("inspector.lutHint")}</p>
    {/if}
  </div>
</details>

<style>
  .section {
    padding: var(--space-3);
    border-bottom: 1px solid var(--color-border);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }
  summary {
    cursor: pointer;
    color: var(--color-text-secondary);
  }
  h3 {
    display: inline;
    margin: 0;
    color: var(--color-text);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }
  .summary-look {
    margin-left: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: var(--space-2);
  }
  .tiles button {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    padding: 0;
    border: 0;
    background: none;
    color: var(--color-text-secondary);
    font-size: var(--font-size-xs);
    line-height: 1.25;
    cursor: pointer;
  }
  .tiles button:hover,
  .tiles button[aria-checked="true"] {
    color: var(--color-text);
  }
  .picture {
    display: block;
    width: 100%;
    aspect-ratio: var(--proportion);
    overflow: hidden;
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
  }
  button[aria-checked="true"] .picture {
    outline: 2px solid var(--color-accent);
    outline-offset: 1px;
  }
  .name {
    text-align: center;
    overflow-wrap: anywhere;
  }
  /* The first pictures of a large video take a moment. */
  .coming .picture {
    animation: breathe 1.2s ease-in-out infinite alternate;
  }
  @keyframes breathe {
    to {
      background: var(--color-bg-hover);
    }
  }
  .strength {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) 68px;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .strength.off {
    opacity: 0.45;
  }
  .strength-name {
    color: var(--color-text-secondary);
  }
  .strength input {
    width: 100%;
    min-width: 0;
    accent-color: var(--color-accent);
  }
  .file {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .file-name {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
  .missing {
    display: flex;
    gap: var(--space-1);
    align-items: flex-start;
    color: var(--color-warning);
  }
</style>

<!--
  The library's Transitions tab (docs/ux.md, "Transitions as moving tiles";
  decision record 0154): every style plays between the two pictures of the cut
  it would go to. A click puts it there and plays it on the preview; the
  length, *None* and *At every cut* stay under the tiles.
-->
<script lang="ts">
  import type { TransitionKind } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { libraryTiles } from "../../state/libraryTiles.svelte";
  import { preferences } from "../../state/preferences.svelte";
  import { formatTimecode } from "../../time/ticks";
  import { framesAtEdge } from "../../transitions/cutFrames";
  import { CutPictures } from "../../transitions/cutPictures.svelte";
  import { TileClock } from "../../transitions/tileClock";
  import type { TileStyle } from "../../transitions/transitionDrawing";
  import { TRANSITION_CATEGORIES, directionsFor } from "../../transitions/transitions";
  import CutTransitionSettings from "./CutTransitionSettings.svelte";
  import TileCategories from "./TileCategories.svelte";
  import TileGrid from "./TileGrid.svelte";
  import TransitionTile from "./TransitionTile.svelte";

  const COLUMNS = 3;
  /** Wider than high: a row more shows. */
  const TILE_PROPORTION = 1.25;
  const GAP_IN_PIXELS = 8;
  /** Real pixels for each of the interface's, at most: more is not seen on pictures this small. */
  const LARGEST_PIXEL_RATIO = 2;
  const EVERY_CATEGORY = "all";

  const clock = new TileClock();
  const prefersLessMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  let category = $state(EVERY_CATEGORY);
  let gridWidth = $state(0);
  let grid: HTMLDivElement | undefined = $state();

  const cut = $derived(libraryTiles.cut);
  const categories = $derived([
    { value: EVERY_CATEGORY, label: t("tiles.allTransitions") },
    ...TRANSITION_CATEGORIES.map((listed) => ({
      value: listed.category as string,
      label: t(`transitions.category.${listed.category}`),
    })),
  ]);
  const tiles = $derived(
    TRANSITION_CATEGORIES.filter((listed) => category === EVERY_CATEGORY || listed.category === category)
      .flatMap((listed) => listed.kinds)
      .map((kind) => ({ id: kind, name: tileNameOf(kind), fullName: t(`transitions.kind.${kind}`) })),
  );

  /** The side the pictures are drawn at, in the screen's pixels. */
  const side = $derived.by(() => {
    const tileWidth = (gridWidth - (COLUMNS - 1) * GAP_IN_PIXELS) / COLUMNS;
    const pixelRatio = Math.min(window.devicePixelRatio * preferences.interfaceScale, LARGEST_PIXEL_RATIO);
    return Math.max(1, Math.round(tileWidth * pixelRatio));
  });
  const pictures = $derived(gridWidth > 0 ? new CutPictures(side) : null);

  $effect(() => libraryTiles.followWindow());

  // The project playing goes from cut to cut: the pictures of the one it stops at
  // are asked then, and the preview keeps the computer to itself.
  $effect(() => {
    if (pictures && !(libraryTiles.areAtRest && pictures.hasShownACut)) {
      pictures.show(cut && editor.view ? framesAtEdge(editor.view, cut.after, "start") : null);
    }
  });

  // The transition of the cut shown comes into sight, the first time and with each
  // other cut, never under a pointer on its way to a tile while the project plays.
  const cutClipId = $derived(cut?.after.id ?? null);
  let clipIdBroughtIntoSight: number | null = null;
  $effect(() => {
    if (!libraryTiles.areAtRest && cutClipId !== clipIdBroughtIntoSight) {
      clipIdBroughtIntoSight = cutClipId;
      grid?.querySelector("[aria-pressed=true]")?.scrollIntoView({ block: "nearest" });
    }
  });

  /** The names wider than a tile have a shorter one; the tooltip says them whole. */
  function tileNameOf(kind: TransitionKind): string {
    return kind === "cover" || kind === "shrink" ? t(`tiles.short.${kind}`) : t(`transitions.kind.${kind}`);
  }

  /** A tile moves the way its transition goes: the cut's own one, the usual one for the others. */
  function styleOf(kind: TransitionKind): TileStyle {
    const usual = directionsFor(kind)[0] ?? null;
    const own = cut?.transition;
    return { kind, direction: own?.kind === kind ? (own.direction ?? usual) : usual };
  }
</script>

<div class="tab" role="tabpanel" aria-label={t("transitions.title")} data-transitions-tab>
  <div class="layout">
    <p class="where" class:none={!cut}>
      {cut ? t("tiles.cutAt", { time: formatTimecode(cut.ticks, editor.frameRate) }) : t("tiles.noCut")}
    </p>
    <div class="tiles">
      <TileCategories
        label={t("tiles.categories")}
        options={categories}
        chosen={category}
        onChoose={(value) => (category = value)}
      />
      <div bind:this={grid} bind:clientWidth={gridWidth}>
        <TileGrid
          label={t("transitions.title")}
          items={tiles}
          chosen={cut?.transition?.kind ?? null}
          columns={COLUMNS}
          aspectRatio={TILE_PROPORTION}
          disabled={!cut}
          onChoose={(tile) => void libraryTiles.chooseTransition(tile.id)}
        >
          {#snippet tile(item, isPointed)}
            {#if pictures}
              <TransitionTile
                style={styleOf(item.id)}
                pair={pictures.pair}
                {side}
                {clock}
                isStill={prefersLessMotion && !isPointed}
                isAtRest={libraryTiles.areAtRest}
              />
            {/if}
          {/snippet}
        </TileGrid>
      </div>
    </div>
    {#if cut}
      {#key `${editor.view?.openingIdentity} ${cut.after.id}`}
        <CutTransitionSettings {cut} canApplyToEveryCut={libraryTiles.canApplyToEveryCut} />
      {/key}
    {/if}
  </div>
</div>

<style>
  .tab {
    flex: 1;
    min-height: 0;
    container-type: size;
  }
  .layout {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .where {
    flex: none;
    margin: 0;
    padding: var(--space-3) var(--space-3) var(--space-1);
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
    font-variant-numeric: tabular-nums;
    line-height: 1.45;
  }
  .where.none {
    color: var(--color-text-muted);
  }
  .tiles {
    flex: 1;
    min-height: 0;
    overflow: auto;
    /* A short category keeps the size of the tiles: other pictures are not made for it. */
    scrollbar-gutter: stable;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-1) 6px var(--space-3) var(--space-3);
  }
  .tiles > :global(*) {
    flex: none;
  }
</style>

<!--
  One cut's transition, or a clip's start or end (decision records 0151 and
  0154): a tab for each family of styles, a grid of tiles moving the cut's own
  two pictures, *None* first, then the duration and the way of the chosen one
  under it. A tap applies a style and plays it on the preview; each change is
  one undo step, sent for the clip and the project the sheet was opened on
  (`transitionTool.svelte.ts`). The duration stops at the last picture the
  clips have.
-->
<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";

  import type { ClipEdgeName, TransitionDirection, TransitionKind } from "$desktop/api/types";
  import type { MessageKey } from "$desktop/i18n/messages.en";
  import { framesAtEdge, type FrameOfFile } from "$desktop/transitions/cutFrames";
  import { TileClock } from "$desktop/transitions/tileClock";
  import {
    NO_PICTURE,
    WAITING_ARRIVING,
    WAITING_LEAVING,
    plainTilePicture,
    tilePictureOf,
  } from "$desktop/transitions/tilePictures";
  import type { TilePair, TilePicture, TileStyle } from "$desktop/transitions/transitionDrawing";
  import {
    TRANSITION_CATEGORIES,
    categoryOf,
    directionsFor,
    type TransitionCategory,
  } from "$desktop/transitions/transitions";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import Icon from "./Icon.svelte";
  import Slider from "./Slider.svelte";
  import TileGrid from "./TileGrid.svelte";
  import TransitionTile from "./TransitionTile.svelte";
  import { getThumbnail } from "../api/editorBackend";
  import { ThumbnailCache } from "../editing/thumbnailCache";
  import { nearestStepTo, secondsShown } from "../editing/transitionDurations";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { tileNameOf } from "../transitions/tileNames";

  const tool = editorSession.transition;
  const transition = $derived(tool.transition);
  const edge = $derived(tool.target?.edge ?? "end");

  // ----- The grid -----

  const COLUMNS = 4;
  /** A little wider than high: two rows show above the duration at the sheet's first height. */
  const TILE_PROPORTION = 1.15;
  /** The tiles' share of the sheet: its sides and the gaps between columns. */
  const TILE_MARGINS = 2 * 20 + 3 * 8;
  /** The pixels of a tile's side: sharp enough at two for each CSS pixel. */
  const side = Math.round(((window.innerWidth - TILE_MARGINS) / COLUMNS) * Math.min(window.devicePixelRatio, 2));

  type Tile = { id: TransitionKind | "none"; name: string };

  const NONE: Tile = { id: "none", name: translateDesktopText("transitions.kind.none") };
  const CATEGORIES = TRANSITION_CATEGORIES.map(({ category }) => ({
    value: category,
    label: translateDesktopText(`transitions.category.${category}` as MessageKey),
  }));

  let category = $state<TransitionCategory>(untrack(() => categoryOf(tool.transition?.kind ?? "fade")));
  const tiles = $derived<Tile[]>([
    NONE,
    ...(TRANSITION_CATEGORIES.find((listed) => listed.category === category)?.kinds ?? []).map((kind) => ({
      id: kind,
      name: tileNameOf(kind),
    })),
  ]);

  /** A tile moves the way its transition goes: the chosen one's own, the usual one for the others. */
  function styleOf(kind: TransitionKind): TileStyle {
    const usual = directionsFor(kind)[0] ?? null;
    return { kind, direction: transition?.kind === kind ? (transition.direction ?? usual) : usual };
  }

  let grid = $state<HTMLElement | null>(null);
  let tabs = $state<HTMLElement | null>(null);

  /** The chosen tile and tab come into sight when the sheet opens or its edge changes; another tab starts at its top. */
  $effect(() => {
    void category;
    void tick().then(() => {
      const scroller = grid?.parentElement;
      // Among the tiles: the settings under them have a chosen direction.
      const chosen = grid?.querySelector<HTMLElement>(".grid [aria-checked=true]");
      if (scroller) {
        scroller.scrollTop = 0;
      }
      chosen?.scrollIntoView({ block: "center" });
      tabs?.querySelector("[aria-checked=true]")?.scrollIntoView({ block: "nearest", inline: "center" });
    });
  });

  function chooseEdge(value: ClipEdgeName): void {
    tool.chooseEdge(value);
    category = categoryOf(tool.transition?.kind ?? "fade");
  }

  // ----- The pictures of the cut -----

  const clock = new TileClock();
  const isStill = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const waiting: TilePair = {
    leaving: plainTilePicture(WAITING_LEAVING, side),
    arriving: plainTilePicture(WAITING_ARRIVING, side),
  };
  const nothing = plainTilePicture(NO_PICTURE, side);

  const openingIdentity = editorSession.view?.openingIdentity ?? null;
  /** Counts the pictures arrived: reading it shows them. */
  let arrivals = $state(0);
  const pictures = new ThumbnailCache<TilePicture>({
    fetchThumbnail: async (wanted) => {
      const picture = await getThumbnail(
        openingIdentity,
        wanted.mediaId,
        wanted.sourceTimeTicks,
        wanted.maxWidth,
        wanted.maxHeight,
      );
      try {
        return tilePictureOf(picture, side);
      } finally {
        picture.close();
      }
    },
    onArrived: () => (arrivals += 1),
  });
  onDestroy(() => pictures.clear());

  /** The last pair shown: it stays while a picture of the cut just changed is made. */
  let lastPair = waiting;

  const pair = $derived.by<TilePair>(() => {
    void arrivals;
    const { view } = editorSession;
    const clip = tool.clip;
    if (!view || !clip) {
      return lastPair;
    }
    const frames = framesAtEdge(view, clip, edge);
    lastPair = {
      leaving: pictureOf(frames.leaving) ?? lastPair.leaving,
      arriving: pictureOf(frames.arriving) ?? lastPair.arriving,
    };
    return lastPair;
  });

  /** The picture of `frame`, a plain dark one where the edge has none; `undefined` while it is made. */
  function pictureOf(frame: FrameOfFile | null): TilePicture | undefined {
    if (!frame) {
      return nothing;
    }
    const longestSide = Math.ceil(side * frame.proportion);
    return pictures.thumbnailFor({ ...frame, maxWidth: longestSide, maxHeight: longestSide });
  }

  // ----- The duration and the way -----

  const steps = $derived(tool.durationSteps);
  const currentStep = $derived(transition ? nearestStepTo(steps, transition.durationTicks) : 0);
  const directions = $derived(transition ? directionsFor(transition.kind) : []);

  function durationWords(step: number): string {
    // The transition's own duration may be between two steps, or longer than the last one.
    const ticks = step === currentStep && transition ? transition.durationTicks : (steps[step] ?? 0);
    return translate("transition.seconds", {
      seconds: secondsShown(ticks).toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 2 }),
    });
  }

  /** How far each way's arrow is turned from one pointing right. */
  const ARROW_TURNS: Record<TransitionDirection, number> = {
    right: 0,
    down: 90,
    left: 180,
    up: 270,
    in: 0,
    out: 0,
    horizontal: 0,
    vertical: 90,
  };
</script>

{#snippet arrow(direction: TransitionDirection)}
  <svg
    width="20"
    height="20"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
    style:transform={`rotate(${ARROW_TURNS[direction]}deg)`}
  >
    {#if direction === "in"}
      <path d="M14 10l6-6M15 4h5v5M10 14l-6 6M4 15v5h5" />
    {:else if direction === "out"}
      <path d="M20 4l-6 6M14 5v5h5M4 20l6-6M5 14h5v5" />
    {:else if direction === "horizontal" || direction === "vertical"}
      <path d="M4 12h16M8 8l-4 4 4 4M16 8l4 4-4 4" />
    {:else}
      <path d="M5 12h14M13 6l6 6-6 6" />
    {/if}
  </svg>
{/snippet}

<BottomSheet title={translate("transition.title")} onClose={() => tool.close()} grows>
  {#snippet heading()}
    <div class="heading">
      {#if tool.offersEdges}
        <div class="edges" role="radiogroup" aria-label={translate("transition.edge")}>
          {#each ["start", "end"] as const as value (value)}
            <button type="button" role="radio" aria-checked={edge === value} onclick={() => chooseEdge(value)}>
              {translateDesktopText(`transitions.${value}`)}
            </button>
          {/each}
        </div>
      {:else}
        <h2>{translate("transition.title")}</h2>
      {/if}
      {#if tool.canApplyToEveryCut}
        <button class="everywhere" type="button" onclick={() => void tool.applyToEveryCut()}>
          {translate("transition.everyCut")}
        </button>
      {/if}
    </div>
  {/snippet}

  {#snippet pinned()}
    <div class="tabs" bind:this={tabs}>
      <ChoiceChips
        label={translate("transition.title")}
        options={CATEGORIES}
        chosen={category}
        onChoose={(value) => (category = value)}
        asTabs
      />
    </div>
  {/snippet}

  <div class="styles" class:none-fits={steps.length === 0} bind:this={grid}>
    <TileGrid
      label={translateDesktopText("transitions.kind")}
      items={tiles}
      chosen={transition?.kind ?? "none"}
      onChoose={(item) => void tool.chooseKind(item.id)}
      columns={COLUMNS}
      aspectRatio={TILE_PROPORTION}
    >
      {#snippet tile(item)}
        {#if item.id === "none"}
          <svg class="none" width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" aria-hidden="true">
            <circle cx="12" cy="12" r="9" />
            <path d="M5.7 5.7l12.6 12.6" />
          </svg>
        {:else}
          <TransitionTile style={styleOf(item.id)} {pair} {side} {clock} {isStill} />
        {/if}
      {/snippet}
    </TileGrid>

    {#if steps.length === 0}
      <p class="settings no-room">
        <Icon name="info" size={16} />
        {translate("transition.noRoom")}
      </p>
    {:else if transition}
      <div class="settings">
        <div class="duration">
          <Slider
            label={translateDesktopText("transitions.duration")}
            value={currentStep}
            minimum={0}
            maximum={steps.length - 1}
            step={1}
            format={durationWords}
            disabled={steps.length === 1}
            onCommit={(step) => void tool.setDuration(steps[step] ?? 0)}
          />
        </div>
        {#if directions.length > 0}
          <div class="directions" role="radiogroup" aria-label={translateDesktopText("transitions.direction")}>
            {#each directions as direction (direction)}
              <button
                type="button"
                role="radio"
                aria-checked={direction === (transition.direction ?? directions[0])}
                aria-label={translateDesktopText(`transitions.direction.${direction}` as MessageKey)}
                onclick={() => void tool.setDirection(direction)}
              >
                {@render arrow(direction)}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </div>
</BottomSheet>

<style>
  .heading {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-width: 0;
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-semibold);
  }

  .edges {
    display: flex;
    gap: 16px;
  }

  .edges button,
  .everywhere {
    min-height: var(--touch-target-small);
    padding: 0;
    border: none;
    background: none;
    font: inherit;
  }

  .edges button {
    color: var(--color-text-muted);
    font-weight: var(--font-weight-semibold);
  }

  .edges button[aria-checked="true"] {
    color: var(--color-text);
  }

  .everywhere {
    overflow: hidden;
    padding: 0 10px;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    font-weight: var(--font-weight-medium);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .everywhere:active {
    color: var(--color-text);
  }

  .tabs {
    padding: 0 12px;
    border-bottom: 1px solid var(--color-border);
  }

  /* The six families side by side; they scroll where the words are longer. */
  .tabs :global(button) {
    flex: 1 0 auto;
    padding: 0 7px;
  }

  @media (max-width: 385px) {
    .tabs {
      padding: 0 8px;
    }

    .tabs :global(button) {
      padding: 0 4px;
    }
  }

  /* Over the content's own margins, so that the settings stay against the sheet's bottom. */
  .styles {
    display: flex;
    flex-direction: column;
    /* What fades out above the settings is not the last names. */
    gap: 8px;
    box-sizing: border-box;
    min-height: calc(100% + 20px);
    margin: 0 -20px -20px;
    padding: 8px 20px 0;
  }

  /* None can be chosen: the sentence under them says why. */
  .none-fits :global(canvas) {
    opacity: 0.35;
  }

  .none {
    color: var(--color-text-secondary);
  }

  .settings {
    position: sticky;
    bottom: -20px;
    display: flex;
    align-items: flex-end;
    gap: 16px;
    margin: auto -20px 0;
    padding: 8px 20px 6px;
    background: var(--color-bg-raised);
  }

  /* What scrolls fades out before it goes under them. */
  .settings::before {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    bottom: 100%;
    height: 8px;
    background: linear-gradient(to top, var(--color-bg-raised), transparent);
    pointer-events: none;
  }

  .no-room {
    align-items: center;
    gap: 8px;
    padding-bottom: 16px;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .duration {
    flex: 1;
    min-width: 0;
  }

  .directions {
    display: flex;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
  }

  .directions button {
    display: grid;
    place-items: center;
    width: var(--touch-target-small);
    height: var(--touch-target-small);
    padding: 0;
    border: none;
    border-radius: var(--control-radius);
    background: none;
    color: var(--color-text-secondary);
  }

  .directions button[aria-checked="true"] {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
  }
</style>

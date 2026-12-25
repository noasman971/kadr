<!--
  How a title appears, disappears, and what it does in between. Each tile plays
  its animation; choosing one plays it on the preview. The duration (a loop's
  pace) and a slide's direction stay in reach under the grid.
-->
<script lang="ts">
  import type { TextAnimationKind, TextLibraryView, TextLoopKind, TextTileSubject, TileCycleView } from "$desktop/api/types";
  import {
    animationsAreShortened,
    LONGEST_LOOP_SECONDS,
    SHORTEST_LOOP_SECONDS,
    TEXT_SLIDE_DIRECTIONS,
  } from "$desktop/state/textAnimationEdits";
  import { TICKS_PER_SECOND } from "$desktop/time/ticks";
  import { animationLabel, loopLabel } from "$desktop/titles/textLibrary";
  import { ENTRY_TILE_CYCLE, EXIT_TILE_CYCLE, loopTileCycle } from "$desktop/titles/tileWords";

  import CategoryChips from "./CategoryChips.svelte";
  import NoneMark from "./NoneMark.svelte";
  import Slider from "./Slider.svelte";
  import TextTile from "./TextTile.svelte";
  import TileGrid from "./TileGrid.svelte";
  import { formatNumber, translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  let { library }: { library: TextLibraryView } = $props();

  type Moment = "start" | "end" | "loop";
  /** How short and how long the slider makes an entry or an exit, in seconds. */
  const SHORTEST_SECONDS = 0.2;
  const LONGEST_SECONDS = 3;
  /** The slowest pace the slider offers: slower is a drift nobody sets by hand. */
  const SLOWEST_SECONDS = Math.min(8, LONGEST_LOOP_SECONDS);
  const NONE = "none";

  const MOMENTS: Array<{ value: Moment; label: string }> = [
    { value: "start", label: translateDesktopText("textAnimation.entry") },
    { value: "end", label: translateDesktopText("textAnimation.exit") },
    { value: "loop", label: translate("title.loop") },
  ];
  /** How far the arrow pointing up turns to show each direction. */
  const ARROW_TURNS = { up: 0, right: 90, down: 180, left: 270 };
  const DIRECTIONS = TEXT_SLIDE_DIRECTIONS.map((direction) => ({
    value: direction,
    label: translateDesktopText(`transitions.direction.${direction}`),
    degrees: ARROW_TURNS[direction],
  }));

  interface AnimationTile {
    id: string;
    name: string;
    subject: TextTileSubject | null;
    cycle: TileCycleView | null;
  }

  const tool = editorSession.title;
  let moment = $state<Moment>("start");

  const animations = $derived(tool.title?.textAnimations ?? null);
  const atEdge = $derived(moment === "loop" ? null : ((moment === "start" ? animations?.entry : animations?.exit) ?? null));
  const loop = $derived(moment === "loop" ? (animations?.loop ?? null) : null);

  const items = $derived.by<AnimationTile[]>(() => {
    const none: AnimationTile = { id: NONE, name: translateDesktopText("textAnimation.kind.none"), subject: null, cycle: null };
    if (moment === "loop") {
      return [
        none,
        ...library.loops.map(({ kind, defaultPeriodTicks }): AnimationTile => ({
          id: kind,
          name: translateDesktopText(loopLabel(kind)),
          subject: { kind: "loop", animation: kind },
          cycle: loopTileCycle(defaultPeriodTicks),
        })),
      ];
    }
    const isEntry = moment === "start";
    return [
      none,
      ...library.animations.map(({ kind }): AnimationTile => ({
        id: kind,
        name: translateDesktopText(animationLabel(kind)),
        subject: isEntry ? { kind: "entry", animation: kind } : { kind: "exit", animation: kind },
        cycle: isEntry ? ENTRY_TILE_CYCLE : EXIT_TILE_CYCLE,
      })),
    ];
  });

  function choose(id: string): void {
    if (moment === "loop") {
      void tool.chooseLoop(id as TextLoopKind | "none");
    } else {
      void tool.chooseAnimation(moment, id as TextAnimationKind | "none");
    }
  }

  function inSeconds(seconds: number): string {
    return translate("title.seconds", { seconds: formatNumber(seconds, 1) });
  }
</script>

<div class="animations">
  <CategoryChips label={translate("title.moment")} options={MOMENTS} chosen={moment} onChoose={(value) => (moment = value)} />
  {#key moment}
    <TileGrid
      label={translate("title.animation")}
      {items}
      chosen={atEdge?.kind ?? loop?.kind ?? NONE}
      onChoose={(item) => choose(item.id)}
      aspectRatio={1.3}
    >
      {#snippet tile(item)}
        {#if item.subject}
          <TextTile subject={item.subject} text={translate("title.sample")} cycle={item.cycle} />
        {:else}
          <NoneMark />
        {/if}
      {/snippet}
    </TileGrid>
  {/key}
  {#if loop || atEdge}
    <div class="settings">
      {#if atEdge && moment !== "loop"}
        {@const edge = moment}
        {@const seconds = atEdge.durationTicks / TICKS_PER_SECOND}
        <div class="line">
          <div class="slider">
            <Slider
              label={translateDesktopText("transitions.duration")}
              value={seconds}
              minimum={SHORTEST_SECONDS}
              maximum={Math.max(LONGEST_SECONDS, seconds)}
              step={0.1}
              format={inSeconds}
              onCommit={(value) => void tool.setDuration(edge, value)}
            />
          </div>
          {#if atEdge.kind === "slide"}
            <div class="directions" role="radiogroup" aria-label={translateDesktopText("transitions.direction")}>
              {#each DIRECTIONS as direction (direction.value)}
                {@const isChosen = (atEdge.direction ?? "up") === direction.value}
                <button
                  type="button"
                  role="radio"
                  aria-checked={isChosen}
                  aria-label={direction.label}
                  class:chosen={isChosen}
                  onclick={() => void tool.setDirection(edge, direction.value)}
                >
                  <svg width="18" height="18" viewBox="0 0 24 24" style:transform={`rotate(${direction.degrees}deg)`} aria-hidden="true">
                    <path d="M12 19V5M6 11l6-6 6 6" />
                  </svg>
                </button>
              {/each}
            </div>
          {/if}
        </div>
        {#if tool.title && animationsAreShortened(tool.title)}
          <p>{translateDesktopText("textAnimation.shortened")}</p>
        {/if}
      {:else if loop}
        {@const seconds = loop.periodTicks / TICKS_PER_SECOND}
        <Slider
          label={translate("title.period")}
          value={seconds}
          minimum={SHORTEST_LOOP_SECONDS}
          maximum={Math.max(SLOWEST_SECONDS, seconds)}
          step={0.1}
          format={inSeconds}
          onCommit={(value) => void tool.setLoopPeriod(value)}
        />
      {/if}
    </div>
  {/if}
</div>

<style>
  .settings {
    position: sticky;
    /* Past the sheet's own padding, which sticking leaves out. */
    bottom: -20px;
    margin: 12px -20px -20px;
    padding: 12px 20px 8px;
    border-top: 1px solid var(--color-bg-active);
    background: var(--color-bg-raised);
  }

  .line {
    display: flex;
    align-items: center;
    gap: 16px;
  }

  .slider {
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
    width: 40px;
    height: var(--touch-target-small);
    padding: 0;
    border: none;
    border-radius: var(--control-radius);
    background: none;
    color: var(--color-text-secondary);
  }

  .directions .chosen {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
  }

  svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  p {
    margin: 0 0 4px;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }
</style>

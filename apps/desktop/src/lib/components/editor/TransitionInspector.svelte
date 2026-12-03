<!--
  The transitions at the two edges of a video or an image (docs/desktop-app.md,
  "Transitions"). At a cut, the end of a clip shows the next clip's entry: a cut
  has one transition, played at the start of the clip after it (decision record
  0058). Changes name only what changes; the back end reads the rest from the
  project, like the other inspector sections.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipEdgeName, ClipView, TransitionDirection, TransitionKind, TransitionView } from "../../api/types";
  import { quoted, t, translations } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import { TICKS_PER_SECOND } from "../../time/ticks";
  import { TRANSITION_KINDS, directionsFor, neighbourAtEdge, transitionAtEdge } from "../../transitions/transitions";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  // Like the rest of the inspector: changes name this clip by the id it had
  // when the section opened, and check the project still has it, never `clip`
  // (a field can commit while the inspector closes).
  const clipId = untrack(() => clip.id);

  const EDGES: ClipEdgeName[] = ["start", "end"];
  /** The shortest and longest transitions the engine accepts, in seconds. */
  const SHORTEST_SECONDS = 0.04;
  const LONGEST_SECONDS = 60;

  let scope = $state<"wholeTimeline" | "track">("wholeTimeline");

  function clipStillThere(): boolean {
    return editor.view?.tracks.some((track) => track.clips.some((candidate) => candidate.id === clipId)) ?? false;
  }

  function shownTransition(edge: ClipEdgeName): TransitionView | null {
    return editor.view ? transitionAtEdge(editor.view, clip, edge) : null;
  }

  function neighbourName(edge: ClipEdgeName): string | null {
    const neighbour = editor.view ? neighbourAtEdge(editor.view, clip, edge) : undefined;
    return neighbour ? neighbour.name : null;
  }

  function setTransition(edge: ClipEdgeName, changes: Partial<TransitionView>): void {
    if (clipStillThere()) {
      void editor.edit({ type: "setEdgeTransition", clipId, edge, changes });
    }
  }

  function chooseKind(edge: ClipEdgeName, choice: string): void {
    if (!clipStillThere()) {
      return;
    }
    if (choice === "none") {
      void editor.edit({ type: "removeEdgeTransition", clipId, edge });
    } else {
      setTransition(edge, { kind: choice as TransitionKind });
    }
  }

  function setDuration(edge: ClipEdgeName, seconds: number): void {
    setTransition(edge, { durationTicks: Math.round(seconds * TICKS_PER_SECOND) });
  }

  /** Copies this edge's transition, as the back end has it, to every cut of the scope. */
  function applyToEveryCut(edge: ClipEdgeName): void {
    const current = editor.view?.tracks.flatMap((track) => track.clips).find((candidate) => candidate.id === clipId);
    if (!current) {
      return;
    }
    void editor.edit({
      type: "applyTransitionToCuts",
      source: { type: "edge", clipId, edge },
      scope: scope === "track" ? { type: "track", trackId: current.trackId } : { type: "wholeTimeline" },
    });
  }

  function removeAll(): void {
    const current = editor.view?.tracks.flatMap((track) => track.clips).find((candidate) => candidate.id === clipId);
    if (current) {
      void editor.edit({
        type: "removeTransitions",
        scope: scope === "track" ? { type: "track", trackId: current.trackId } : { type: "wholeTimeline" },
      });
    }
  }

  const KIND_LABELS: Record<TransitionKind, MessageKey> = {
    fade: "transitions.kind.fade",
    slide: "transitions.kind.slide",
    zoom: "transitions.kind.zoom",
  };
  const DIRECTION_LABELS: Record<TransitionDirection, MessageKey> = {
    left: "transitions.direction.left",
    right: "transitions.direction.right",
    up: "transitions.direction.up",
    down: "transitions.direction.down",
    in: "transitions.direction.in",
    out: "transitions.direction.out",
  };

  function kindLabel(kind: TransitionKind): string {
    return t(KIND_LABELS[kind]);
  }

  function directionLabel(direction: TransitionDirection): string {
    return t(DIRECTION_LABELS[direction]);
  }

  function edgeHint(edge: ClipEdgeName): string {
    const name = neighbourName(edge);
    if (name !== null) {
      return t(edge === "start" ? "transitions.cutFrom" : "transitions.cutTo", { name: quoted(name) });
    }
    return t(edge === "start" ? "transitions.fromBelow" : "transitions.toBelow");
  }
</script>

<section class="section" aria-label={t("transitions.title")}>
  <div class="section-head"><h3>{t("transitions.title")}</h3></div>
  {#each EDGES as edge (edge)}
    {@const transition = shownTransition(edge)}
    <div class="edge">
      <div class="edge-head">
        <span class="edge-name">{t(edge === "start" ? "transitions.start" : "transitions.end")}</span>
        <span class="edge-hint" title={edgeHint(edge)}>{edgeHint(edge)}</span>
        {#if transition}
          <IconButton size="small" label={t("transitions.applyToCuts")} onclick={() => applyToEveryCut(edge)}>
            <Icon name="copy" size={14} />
          </IconButton>
          <IconButton size="small" label={t("transitions.remove")} onclick={() => chooseKind(edge, "none")}>
            <Icon name="trash" size={14} />
          </IconButton>
        {/if}
      </div>
      <label class="row">
        <span>{t("transitions.kind")}</span>
        <select value={transition?.kind ?? "none"} onchange={(event) => chooseKind(edge, event.currentTarget.value)}>
          <option value="none">{t("transitions.kind.none")}</option>
          {#each TRANSITION_KINDS as kind (kind)}
            <option value={kind}>{kindLabel(kind)}</option>
          {/each}
        </select>
      </label>
      {#if transition && directionsFor(transition.kind).length > 0}
        <label class="row">
          <span>{t("transitions.direction")}</span>
          <select
            value={transition.direction ?? directionsFor(transition.kind)[0]}
            onchange={(event) => setTransition(edge, { direction: event.currentTarget.value as TransitionDirection })}
          >
            {#each directionsFor(transition.kind) as direction (direction)}
              <option value={direction}>{directionLabel(direction)}</option>
            {/each}
          </select>
        </label>
      {/if}
      {#if transition}
        <NumberField
          label={t("transitions.duration")}
          unit="s"
          step={0.1}
          decimals={2}
          min={SHORTEST_SECONDS}
          max={LONGEST_SECONDS}
          value={transition.durationTicks / TICKS_PER_SECOND}
          onCommit={(seconds) => setDuration(edge, seconds)}
        />
      {/if}
      {#if edge === "start" && transition && clip.transitions.heldFrameTicks > 0}
        <p class="hint held"><Icon name="alert" size={12} />{t("transitions.heldFrame", {
          seconds: translations.formatNumber(clip.transitions.heldFrameTicks / TICKS_PER_SECOND, 2),
        })}</p>
      {/if}
    </div>
  {/each}
  <div class="everywhere">
    <label class="row">
      <span>{t("transitions.scope")}</span>
      <select bind:value={scope}>
        <option value="wholeTimeline">{t("transitions.scope.wholeTimeline")}</option>
        <option value="track">{t("transitions.scope.thisTrack")}</option>
      </select>
    </label>
    <Button onclick={removeAll}><Icon name="trash" size={14} />{t("transitions.removeAll")}</Button>
    <p class="hint">{t("transitions.hint")}</p>
  </div>
</section>

<style>
  .section {
    padding: var(--space-3);
    border-bottom: 1px solid var(--color-border);
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .section-head {
    display: flex;
    align-items: center;
    min-height: 24px;
  }
  h3 {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }
  .edge,
  .everywhere {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .everywhere {
    padding-top: var(--space-2);
    border-top: 1px dashed var(--color-border);
  }
  .edge-head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 24px;
    font-size: var(--font-size-sm);
  }
  .edge-name {
    font-weight: var(--font-weight-medium);
  }
  .edge-hint {
    flex: 1;
    min-width: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 140px;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .row > span:first-child {
    color: var(--color-text-secondary);
  }
  select {
    height: 28px;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    padding: 0 6px;
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
  .held {
    display: flex;
    gap: var(--space-1);
    align-items: flex-start;
    color: var(--color-warning);
  }
</style>

<!--
  Transitions everywhere, from the project inspector (nothing or several clips
  selected): choose a transition, then put it at every cut of the timeline, of a
  video track or around the selected clips, or remove them all. Each action is
  one undo step (decision record 0058). The choice here is the user's own, not
  a copy of the project, so the request carries it whole.
-->
<script lang="ts">
  import type { ProjectView, TransitionDirection, TransitionKind, TransitionScope } from "../../api/types";
  import { quoted, t } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import { TICKS_PER_SECOND } from "../../time/ticks";
  import { TRANSITION_KINDS, directionsFor } from "../../transitions/transitions";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    view: ProjectView;
  }

  let { view }: Props = $props();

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

  let kind = $state<TransitionKind>("fade");
  let direction = $state<TransitionDirection | null>(null);
  let durationInSeconds = $state(0.5);
  /** "wholeTimeline", "selection", or a track id. */
  let scopeChoice = $state<string>("wholeTimeline");

  const videoTracks = $derived(view.tracks.filter((track) => track.kind === "video"));
  const selectedCount = $derived(editor.selectedClipIds.length);
  const directions = $derived(directionsFor(kind));

  // A choice that no longer exists (the selection was cleared, the track removed)
  // goes back to the whole timeline.
  $effect(() => {
    const isAvailable =
      scopeChoice === "wholeTimeline" ||
      (scopeChoice === "selection" && selectedCount > 1) ||
      videoTracks.some((track) => String(track.id) === scopeChoice);
    if (!isAvailable) {
      scopeChoice = "wholeTimeline";
    }
  });

  function chooseKind(choice: TransitionKind): void {
    kind = choice;
    direction = directionsFor(choice)[0] ?? null;
  }

  function scope(): TransitionScope {
    if (scopeChoice === "selection") {
      return { type: "clips", clipIds: [...editor.selectedClipIds] };
    }
    if (scopeChoice !== "wholeTimeline") {
      return { type: "track", trackId: Number(scopeChoice) };
    }
    return { type: "wholeTimeline" };
  }

  function applyEverywhere(): void {
    void editor.edit({
      type: "applyTransitionToCuts",
      source: {
        type: "chosen",
        kind,
        direction: directions.length > 0 ? (direction ?? directions[0] ?? null) : null,
        durationTicks: Math.round(durationInSeconds * TICKS_PER_SECOND),
      },
      scope: scope(),
    });
  }

  function removeAll(): void {
    void editor.edit({ type: "removeTransitions", scope: scope() });
  }
</script>

<section class="section" aria-label={t("transitions.title")}>
  <h3>{t("transitions.title")}</h3>
  <p class="hint">{t("transitions.projectHint")}</p>
  <label class="row">
    <span>{t("transitions.kind")}</span>
    <select value={kind} onchange={(event) => chooseKind(event.currentTarget.value as TransitionKind)}>
      {#each TRANSITION_KINDS as choice (choice)}
        <option value={choice}>{t(KIND_LABELS[choice])}</option>
      {/each}
    </select>
  </label>
  {#if directions.length > 0}
    <label class="row">
      <span>{t("transitions.direction")}</span>
      <select
        value={direction ?? directions[0]}
        onchange={(event) => (direction = event.currentTarget.value as TransitionDirection)}
      >
        {#each directions as choice (choice)}
          <option value={choice}>{t(DIRECTION_LABELS[choice])}</option>
        {/each}
      </select>
    </label>
  {/if}
  <NumberField
    label={t("transitions.duration")}
    unit="s"
    step={0.1}
    decimals={2}
    min={0.04}
    max={60}
    value={durationInSeconds}
    onCommit={(seconds) => (durationInSeconds = seconds)}
  />
  <label class="row">
    <span>{t("transitions.scope")}</span>
    <select bind:value={scopeChoice}>
      <option value="wholeTimeline">{t("transitions.scope.wholeTimeline")}</option>
      {#if selectedCount > 1}
        <option value="selection">{t("transitions.scope.selectedClips", { count: selectedCount })}</option>
      {/if}
      {#each videoTracks as track (track.id)}
        <option value={String(track.id)}>{t("transitions.scope.track", { name: quoted(track.name) })}</option>
      {/each}
    </select>
  </label>
  <div class="actions">
    <Button variant="primary" onclick={applyEverywhere}><Icon name="copy" size={14} />{t("transitions.applyEverywhere")}</Button>
    <Button onclick={removeAll}><Icon name="trash" size={14} />{t("transitions.removeAll")}</Button>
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
  h3 {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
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
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>

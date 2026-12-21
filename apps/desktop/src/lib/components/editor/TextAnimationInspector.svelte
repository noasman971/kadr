<!--
  How a title appears and disappears (docs/ux.md, "Add a title"): an entry and
  an exit, each a kind (fade, slide, pop, type on, word by word), a direction for
  slides and a duration. The exit plays its kind's entry backwards. Changes name
  only what changes (`state/textAnimationEdits.ts`), one undo step each.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipEdgeName, ClipView, TextAnimationKind, TextAnimationView, TextSlideDirection } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import {
    TEXT_ANIMATION_KINDS,
    TEXT_SLIDE_DIRECTIONS,
    TextAnimationEdits,
    animationsAreShortened,
  } from "../../state/textAnimationEdits";
  import { TICKS_PER_SECOND } from "../../time/ticks";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  // Like the rest of the inspector: changes name this title by the id it had
  // when the section opened, in the project it opened on (see ClipInspector).
  const edits = new TextAnimationEdits(
    editor,
    untrack(() => editor.view?.openingIdentity ?? null),
    untrack(() => clip.id),
  );

  const EDGES: ClipEdgeName[] = ["start", "end"];
  /** The shortest and longest animations the engine accepts, in seconds. */
  const SHORTEST_SECONDS = 0.04;
  const LONGEST_SECONDS = 60;

  const KIND_LABELS: Record<TextAnimationKind, MessageKey> = {
    fade: "textAnimation.kind.fade",
    slide: "textAnimation.kind.slide",
    pop: "textAnimation.kind.pop",
    typeOn: "textAnimation.kind.typeOn",
    wordByWord: "textAnimation.kind.wordByWord",
  };
  const DIRECTION_LABELS: Record<TextSlideDirection, MessageKey> = {
    up: "transitions.direction.up",
    down: "transitions.direction.down",
    left: "transitions.direction.left",
    right: "transitions.direction.right",
  };

  function animationAt(edge: ClipEdgeName): TextAnimationView | null {
    const animations = clip.textAnimations;
    return animations ? (edge === "start" ? animations.entry : animations.exit) : null;
  }

  function chooseKind(edge: ClipEdgeName, choice: string): void {
    void edits.chooseKind(edge, choice as TextAnimationKind | "none");
  }
</script>

<section class="section" aria-label={t("textAnimation.title")}>
  <div class="section-head"><h3>{t("textAnimation.title")}</h3></div>
  {#each EDGES as edge (edge)}
    {@const animation = animationAt(edge)}
    <div class="edge" data-edge={edge}>
      <div class="edge-head">
        <span class="edge-name">{t(edge === "start" ? "textAnimation.entry" : "textAnimation.exit")}</span>
        <span class="edge-hint">{t(edge === "start" ? "textAnimation.entryHint" : "textAnimation.exitHint")}</span>
        {#if animation}
          <IconButton size="small" label={t("textAnimation.remove")} onclick={() => chooseKind(edge, "none")}>
            <Icon name="trash" size={14} />
          </IconButton>
        {/if}
      </div>
      <label class="row">
        <span>{t("textAnimation.kind")}</span>
        <select value={animation?.kind ?? "none"} onchange={(event) => chooseKind(edge, event.currentTarget.value)}>
          <option value="none">{t("textAnimation.kind.none")}</option>
          {#each TEXT_ANIMATION_KINDS as kind (kind)}
            <option value={kind}>{t(KIND_LABELS[kind])}</option>
          {/each}
        </select>
      </label>
      {#if animation?.kind === "slide"}
        <label class="row">
          <span>{t("transitions.direction")}</span>
          <select
            value={animation.direction ?? TEXT_SLIDE_DIRECTIONS[0]}
            onchange={(event) => void edits.setDirection(edge, event.currentTarget.value as TextSlideDirection)}
          >
            {#each TEXT_SLIDE_DIRECTIONS as direction (direction)}
              <option value={direction}>{t(DIRECTION_LABELS[direction])}</option>
            {/each}
          </select>
        </label>
      {/if}
      {#if animation}
        <NumberField
          label={t("transitions.duration")}
          unit="s"
          step={0.1}
          decimals={2}
          min={SHORTEST_SECONDS}
          max={LONGEST_SECONDS}
          value={animation.durationTicks / TICKS_PER_SECOND}
          onCommit={(seconds) => void edits.setDuration(edge, seconds)}
        />
      {/if}
    </div>
  {/each}
  {#if animationsAreShortened(clip)}
    <p class="hint shortened"><Icon name="info" size={12} />{t("textAnimation.shortened")}</p>
  {/if}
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
  .edge {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .edge + .edge {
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
  .shortened {
    display: flex;
    gap: var(--space-1);
    align-items: flex-start;
  }
</style>

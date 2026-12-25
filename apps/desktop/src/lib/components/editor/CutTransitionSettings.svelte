<!--
  Under the Transitions tab's tiles: the length of the cut's transition, taking
  it off, and putting it at every cut of the track. Made anew for each cut:
  like the inspector's sections, its field sends its value to the clip it was
  made on, even when it is left because another cut is shown.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import { t, translations } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { ClipTransitionEdits } from "../../state/transitionEdits";
  import { TICKS_PER_SECOND } from "../../time/ticks";
  import type { Cut } from "../../transitions/cuts";
  import { longestTicksWithoutHolding } from "../../transitions/transitions";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    cut: Cut;
    canApplyToEveryCut: boolean;
  }

  let { cut, canApplyToEveryCut }: Props = $props();

  const edits = new ClipTransitionEdits(
    editor,
    untrack(() => editor.shownOpeningIdentity()),
    untrack(() => cut.after.id),
  );

  /** The shortest and longest transitions the engine accepts, and a new one's length, in seconds. */
  const SHORTEST_SECONDS = 0.04;
  const LONGEST_SECONDS = 60;
  const USUAL_SECONDS = 0.5;

  const transition = $derived(cut.transition);
  /** The longest length proposed: it stops before a picture would be held. */
  const longestSeconds = $derived.by(() => {
    const ticks = editor.view ? longestTicksWithoutHolding(editor.view, cut.after, "start") : null;
    return ticks === null ? LONGEST_SECONDS : Math.min(LONGEST_SECONDS, ticks / TICKS_PER_SECOND);
  });
  const heldTicks = $derived(transition ? cut.after.transitions.heldFrameTicks : 0);
  const heldHint = $derived(
    t("transitions.heldFrame", { seconds: translations.formatNumber(heldTicks / TICKS_PER_SECOND, 2) }),
  );
</script>

<div class="settings">
  <NumberField
    label={t("transitions.duration")}
    unit="s"
    step={0.1}
    decimals={2}
    min={SHORTEST_SECONDS}
    max={longestSeconds}
    value={transition ? transition.durationTicks / TICKS_PER_SECOND : USUAL_SECONDS}
    disabled={!transition}
    onCommit={(seconds) => void edits.setDuration("start", seconds)}
  />
  {#if heldTicks > 0}
    <p class="held" title={heldHint}><Icon name="alert" size={12} /><span>{heldHint}</span></p>
  {/if}
  <div class="actions">
    <Button disabled={!transition} title={t("transitions.remove")} onclick={() => void edits.chooseKind("start", "none")}>
      {t("transitions.kind.none")}
    </Button>
    <Button
      disabled={!canApplyToEveryCut}
      title={t("transitions.applyToCuts")}
      onclick={() => void edits.applyToEveryCut("start", "track")}
    >
      {t("tiles.everyCut")}
    </Button>
  </div>
</div>

<style>
  .settings {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--color-border);
  }
  .held {
    display: flex;
    gap: var(--space-1);
    align-items: flex-start;
    margin: 0;
    color: var(--color-warning);
    font-size: var(--font-size-xs);
    line-height: 1.45;
  }
  /* In a low window the tiles need the room: one line, whole in its tooltip. */
  @container (max-height: 460px) {
    .held span {
      min-width: 0;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
  }
  .actions {
    display: flex;
    gap: var(--space-2);
  }
  .actions :global(.button) {
    flex: 1 1 auto;
  }
</style>

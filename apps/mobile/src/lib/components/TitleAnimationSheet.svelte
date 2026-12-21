<!--
  The selected title's entry and exit animations (phase 9l, decision record
  0150), with the computer's choices and edits (`$desktop/state/
  textAnimationEdits.ts`): fade, slide (and where from), pop, type on, word by
  word, or none, and how long each lasts. Each change is one undo step, sent
  for the title and the project the sheet was opened on; the duration is sent
  when the finger leaves the slider.
-->
<script lang="ts">
  import type { ClipEdgeName, TextAnimationKind, TextAnimationView, TextSlideDirection } from "$desktop/api/types";
  import {
    TEXT_ANIMATION_KINDS,
    TEXT_SLIDE_DIRECTIONS,
    animationsAreShortened,
  } from "$desktop/state/textAnimationEdits";
  import { TICKS_PER_SECOND } from "$desktop/time/ticks";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.title;
  const title = $derived(tool.title);
  const edits = $derived(tool.animations);

  /** How short and how long the slider makes an animation, in seconds. */
  const SHORTEST_SECONDS = 0.2;
  const LONGEST_SECONDS = 3;

  const EDGES: Array<{ edge: ClipEdgeName; label: string; hint: string }> = [
    { edge: "start", label: translateDesktopText("textAnimation.entry"), hint: translateDesktopText("textAnimation.entryHint") },
    { edge: "end", label: translateDesktopText("textAnimation.exit"), hint: translateDesktopText("textAnimation.exitHint") },
  ];
  const KIND_OPTIONS: Array<{ value: TextAnimationKind | "none"; label: string }> = [
    { value: "none", label: translateDesktopText("textAnimation.kind.none") },
    ...TEXT_ANIMATION_KINDS.map((kind) => ({ value: kind, label: translateDesktopText(`textAnimation.kind.${kind}`) })),
  ];
  const DIRECTION_OPTIONS: Array<{ value: TextSlideDirection; label: string }> = TEXT_SLIDE_DIRECTIONS.map((direction) => ({
    value: direction,
    label: translateDesktopText(`transitions.direction.${direction}`),
  }));

  /** The duration shown while a finger moves a slider, before it is sent. */
  let movingDuration = $state<{ edge: ClipEdgeName; seconds: number } | null>(null);

  function animationAt(edge: ClipEdgeName): TextAnimationView | null {
    const animations = title?.textAnimations;
    return (edge === "start" ? animations?.entry : animations?.exit) ?? null;
  }

  function secondsShown(edge: ClipEdgeName, animation: TextAnimationView): number {
    return movingDuration?.edge === edge ? movingDuration.seconds : animation.durationTicks / TICKS_PER_SECOND;
  }

  function commitDuration(edge: ClipEdgeName, seconds: number): void {
    movingDuration = null;
    void edits?.setDuration(edge, seconds);
  }
</script>

<BottomSheet title={translate("title.animation")} onClose={() => tool.close()}>
  {#if title && edits}
    <div class="animations">
      {#each EDGES as { edge, label, hint } (edge)}
        {@const animation = animationAt(edge)}
        <section class="edge" aria-label={label}>
          <h3>{label}</h3>
          <p class="hint">{hint}</p>
          <ChoiceChips
            {label}
            options={KIND_OPTIONS}
            chosen={animation?.kind ?? "none"}
            onChoose={(kind) => void edits.chooseKind(edge, kind)}
            wraps
          />
          {#if animation?.kind === "slide"}
            <div class="setting">
              <span class="label">{translateDesktopText("transitions.direction")}</span>
              <ChoiceChips
                label={translateDesktopText("transitions.direction")}
                options={DIRECTION_OPTIONS}
                chosen={animation.direction ?? "up"}
                onChoose={(direction) => void edits.setDirection(edge, direction)}
                wraps
              />
            </div>
          {/if}
          {#if animation}
            {@const seconds = secondsShown(edge, animation)}
            <label class="setting">
              <span class="label">
                {translateDesktopText("transitions.duration")}
                <span class="value">{translate("title.seconds", { seconds: seconds.toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) })}</span>
              </span>
              <input
                type="range"
                min={SHORTEST_SECONDS}
                max={Math.max(LONGEST_SECONDS, seconds)}
                step="0.1"
                value={seconds}
                oninput={(event) => (movingDuration = { edge, seconds: Number(event.currentTarget.value) })}
                onchange={(event) => commitDuration(edge, Number(event.currentTarget.value))}
              />
            </label>
          {/if}
        </section>
      {/each}
      {#if animationsAreShortened(title)}
        <p class="hint">{translateDesktopText("textAnimation.shortened")}</p>
      {/if}
    </div>
  {/if}
</BottomSheet>

<style>
  .animations {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .edge {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-bottom: 16px;
    border-bottom: 1px solid var(--color-border);
  }

  h3 {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-semibold);
  }

  .hint {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .setting {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .label {
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .value {
    color: var(--color-text);
    font-variant-numeric: tabular-nums;
  }

  input[type="range"] {
    width: 100%;
    min-height: var(--touch-target-small);
    accent-color: var(--color-accent);
  }
</style>

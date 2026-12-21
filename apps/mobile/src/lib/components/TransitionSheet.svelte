<!--
  One cut's transition, or a clip's start or end (phase 9o, decision record
  0151): which edge (at a cut, the cut's own transition: the entry of the
  clip after it), the kind (none, fade, slide, zoom), its direction and
  duration, *Apply to every cut* and *Remove*. Each change is one undo step,
  sent for the clip and the project the sheet was opened on
  (`transitionTool.svelte.ts`); the duration is sent when the finger leaves
  the slider, and the preview shows the transition halfway through.
-->
<script lang="ts">
  import type { ClipEdgeName, TransitionDirection, TransitionKind } from "$desktop/api/types";
  import type { MessageKey } from "$desktop/i18n/messages.en";
  import { TICKS_PER_SECOND } from "$desktop/time/ticks";
  import { TRANSITION_KINDS, directionsFor, neighbourAtEdge } from "$desktop/transitions/transitions";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import Icon from "./Icon.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { LONGEST_TRANSITION_SECONDS, SHORTEST_TRANSITION_SECONDS } from "../state/transitionTool.svelte";

  const tool = editorSession.transition;
  const clip = $derived(tool.clip);
  const transition = $derived(tool.transition);
  const edge = $derived(tool.target?.edge ?? "end");

  const EDGE_OPTIONS: Array<{ value: ClipEdgeName; label: string }> = [
    { value: "start", label: translateDesktopText("transitions.start") },
    { value: "end", label: translateDesktopText("transitions.end") },
  ];
  const KIND_OPTIONS: Array<{ value: TransitionKind | "none"; label: string }> = [
    { value: "none", label: translateDesktopText("transitions.kind.none") },
    ...TRANSITION_KINDS.map((kind) => ({ value: kind, label: translateDesktopText(`transitions.kind.${kind}`) })),
  ];

  const directionOptions = $derived(
    transition
      ? directionsFor(transition.kind).map((direction) => ({
          value: direction,
          label: translateDesktopText(`transitions.direction.${direction}` as MessageKey),
        }))
      : [],
  );

  /** What the edge is: a cut from or to another clip, or the clip appearing over (or disappearing into) what is below. */
  const edgeHint = $derived.by(() => {
    const view = editorSession.view;
    if (!view || !clip) {
      return "";
    }
    const neighbour = neighbourAtEdge(view, clip, edge);
    if (neighbour) {
      return translateDesktopText(edge === "start" ? "transitions.cutFrom" : "transitions.cutTo", { name: `“${neighbour.name}”` });
    }
    return translateDesktopText(edge === "start" ? "transitions.fromBelow" : "transitions.toBelow");
  });

  const heldFrameTicks = $derived(tool.clipWithEntry?.transitions.heldFrameTicks ?? 0);

  /** The duration shown while a finger moves the slider, before it is sent. */
  let movingSeconds = $state<number | null>(null);
  const secondsShown = $derived(movingSeconds ?? (transition ? transition.durationTicks / TICKS_PER_SECOND : 0));

  function formatSeconds(seconds: number): string {
    return translate("transition.seconds", {
      seconds: seconds.toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 2 }),
    });
  }

  function commitDuration(seconds: number): void {
    movingSeconds = null;
    void tool.setDuration(seconds);
  }
</script>

<BottomSheet title={translate("transition.title")} onClose={() => tool.close()}>
  {#if clip}
    <div class="transition">
      <div class="setting">
        <ChoiceChips
          label={translate("transition.edge")}
          options={EDGE_OPTIONS}
          chosen={edge}
          onChoose={(value) => tool.chooseEdge(value)}
        />
        <p class="hint">{edgeHint}</p>
      </div>

      <div class="setting">
        <span class="label">{translateDesktopText("transitions.kind")}</span>
        <ChoiceChips
          label={translateDesktopText("transitions.kind")}
          options={KIND_OPTIONS}
          chosen={transition?.kind ?? "none"}
          onChoose={(kind) => void tool.chooseKind(kind)}
        />
      </div>

      {#if transition && directionOptions.length > 0}
        <div class="setting">
          <span class="label">{translateDesktopText("transitions.direction")}</span>
          <ChoiceChips
            label={translateDesktopText("transitions.direction")}
            options={directionOptions}
            chosen={transition.direction ?? directionOptions[0]?.value ?? null}
            onChoose={(direction: TransitionDirection) => void tool.setDirection(direction)}
            wraps
          />
        </div>
      {/if}

      {#if transition}
        <label class="setting">
          <span class="label">
            {translateDesktopText("transitions.duration")}
            <span class="value">{formatSeconds(secondsShown)}</span>
          </span>
          <input
            type="range"
            min={SHORTEST_TRANSITION_SECONDS}
            max={Math.max(LONGEST_TRANSITION_SECONDS, secondsShown)}
            step="0.1"
            value={secondsShown}
            oninput={(event) => (movingSeconds = Number(event.currentTarget.value))}
            onchange={(event) => commitDuration(Number(event.currentTarget.value))}
          />
        </label>
        {#if heldFrameTicks > 0}
          <p class="hint held">
            <Icon name="alert" size={16} />
            {translateDesktopText("transitions.heldFrame", {
              seconds: (heldFrameTicks / TICKS_PER_SECOND).toLocaleString(undefined, { maximumFractionDigits: 2 }),
            })}
          </p>
        {/if}

        <div class="actions">
          <button class="secondary" type="button" onclick={() => void tool.applyToEveryCut()}>
            <Icon name="copy" size={18} />
            {translate("transition.everyCut")}
          </button>
          <button class="delete" type="button" onclick={() => void tool.chooseKind("none")}>
            <Icon name="trash" size={18} />
            {translate("transition.remove")}
          </button>
        </div>
      {/if}
      <p class="hint">{translateDesktopText("transitions.hint")}</p>
    </div>
  {/if}
</BottomSheet>

<style>
  .transition {
    display: flex;
    flex-direction: column;
    gap: 14px;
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

  .hint {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .held {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--color-warning);
  }

  input[type="range"] {
    width: 100%;
    min-height: var(--touch-target-small);
    accent-color: var(--color-accent);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .secondary,
  .delete {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: var(--touch-target-small);
    padding: 0 16px;
    border-radius: 22px;
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .secondary {
    border: 1px solid var(--color-border-strong);
    background: transparent;
    color: var(--color-text);
  }

  .delete {
    border: none;
    background: transparent;
    color: var(--color-danger);
  }
</style>

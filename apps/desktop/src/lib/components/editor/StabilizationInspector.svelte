<!--
  The inspector's Stabilise section for a video clip (docs/ux.md, "Steadying a
  shaky clip"): analyse the camera's motion in the background, then the
  smoothing (instant, no new analysis), the enlargement it needs, turning it off
  or removing it, and analysing again after the clip was made longer.

  Like `ClipInspector`, it edits one clip for its whole life: changes name the
  clip by the id it had when the section was created, and read the
  stabilisation from the project at that moment, never from props (a field can
  commit while the section is being removed).
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipView, StabilizationView } from "../../api/types";
  import { STABILIZATION_SMOOTHING_RANGE } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { estimatedAnalysisSeconds, stabilization } from "../../state/stabilization.svelte";
  import { TICKS_PER_SECOND } from "../../time/ticks";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  /** Seconds analysed on each side of the clip, when the file has them (`StabilizationRequest::for_clip`). */
  const MARGIN_IN_SECONDS = 1;

  const clipId = untrack(() => clip.id);

  /** This clip's stabilisation as the project has it now. */
  function currentStabilization(): StabilizationView | null {
    const current = editor.view?.tracks.flatMap((track) => track.clips).find((candidate) => candidate.id === clipId);
    return current?.stabilization ?? null;
  }

  const isAnalysingThisClip = $derived(stabilization.clipId === clipId);
  const isAnalysingAnotherClip = $derived(stabilization.clipId !== null && stabilization.clipId !== clipId);

  const estimatedSeconds = $derived.by(() => {
    const sourceTicks =
      clip.sourceStartTicks !== null && clip.sourceEndTicks !== null
        ? clip.sourceEndTicks - clip.sourceStartTicks
        : clip.durationTicks;
    const seconds = sourceTicks / TICKS_PER_SECOND + 2 * MARGIN_IN_SECONDS;
    const framesPerSecond = editor.frameRate.numerator / editor.frameRate.denominator;
    return estimatedAnalysisSeconds(seconds * framesPerSecond);
  });

  function setSmoothing(smoothingInSeconds: number): void {
    const current = currentStabilization();
    if (current && smoothingInSeconds !== current.smoothingInSeconds) {
      void editor.edit({
        type: "setStabilizationSettings",
        clipId,
        effectId: current.effectId,
        changes: { smoothingInSeconds },
      });
    }
  }

  function toggleEnabled(): void {
    const current = currentStabilization();
    if (current) {
      void editor.edit({
        type: "setStabilizationEnabled",
        clipId,
        effectId: current.effectId,
        isEnabled: !current.isEnabled,
      });
    }
  }

  function remove(): void {
    const current = currentStabilization();
    if (current) {
      void editor.edit({ type: "removeStabilization", clipId, effectId: current.effectId });
    }
  }
</script>

<section class="section">
  <div class="section-head">
    <h3>{t("stabilize.section")}</h3>
    {#if clip.stabilization}
      {@const steady = clip.stabilization}
      <div class="head-buttons">
        <IconButton
          size="small"
          label={steady.isEnabled ? t("stabilize.turnOff") : t("stabilize.turnOn")}
          pressed={!steady.isEnabled}
          onclick={toggleEnabled}
        >
          <Icon name={steady.isEnabled ? "eye" : "eyeOff"} size={14} />
        </IconButton>
        <IconButton size="small" label={t("stabilize.remove")} onclick={remove}>
          <Icon name="trash" size={14} />
        </IconButton>
      </div>
    {/if}
  </div>

  {#if isAnalysingThisClip}
    <div class="progress-row">
      <p class="status" aria-live="polite">
        {t("stabilize.analysing", { percent: stabilization.percentDone })}
        {#if stabilization.secondsLeft !== null}
          · {t("stabilize.secondsLeft", { seconds: Math.ceil(stabilization.secondsLeft) })}
        {/if}
      </p>
      <Button variant="ghost" onclick={() => stabilization.stop()}>{t("stabilize.stop")}</Button>
    </div>
    <progress max="100" value={stabilization.percentDone}></progress>
  {:else if clip.stabilization}
    {@const steady = clip.stabilization}
    <div class="body" class:off={!steady.isEnabled}>
      <NumberField
        label={t("stabilize.smoothing")}
        unit="s"
        step={0.1}
        decimals={1}
        min={STABILIZATION_SMOOTHING_RANGE.minimum}
        max={STABILIZATION_SMOOTHING_RANGE.maximum}
        value={steady.smoothingInSeconds}
        onCommit={setSmoothing}
      />
      <p class="status">{t("stabilize.enlarged", { percent: Math.round((steady.zoomFactor - 1) * 100) })}</p>
      {#if !steady.coversClip}
        <p class="status warning"><Icon name="alert" size={14} />{t("stabilize.notCovered")}</p>
      {/if}
      {#if steady.unmeasuredRanges.length > 0}
        <p class="status warning">
          <Icon name="alert" size={14} />{t("stabilize.unmeasured", { count: steady.unmeasuredRanges.length })}
        </p>
      {/if}
      <Button
        disabled={isAnalysingAnotherClip}
        title={isAnalysingAnotherClip ? t("stabilize.busy") : t("stabilize.analyseAgainHint")}
        onclick={() => void stabilization.start(clipId)}
      >
        {t("stabilize.analyseAgain")}
      </Button>
    </div>
  {:else}
    <p class="hint">{t("stabilize.hint", { seconds: estimatedSeconds })}</p>
    <Button
      disabled={isAnalysingAnotherClip}
      title={isAnalysingAnotherClip ? t("stabilize.busy") : undefined}
      onclick={() => void stabilization.start(clipId)}
    >
      <Icon name="frame" size={14} />
      {t("stabilize.start")}
    </Button>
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
    justify-content: space-between;
    min-height: 24px;
  }
  .head-buttons {
    display: flex;
    gap: var(--space-1);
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
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .body.off {
    opacity: 0.6;
  }
  .status {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }
  .status.warning {
    color: var(--color-warning);
  }
  .progress-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  progress {
    width: 100%;
    height: 6px;
    accent-color: var(--color-accent);
  }
</style>

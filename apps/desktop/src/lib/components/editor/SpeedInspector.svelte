<!--
  The inspector's Speed section for a video or sound clip (docs/ux.md, "Change
  a clip's speed"): one speed, or a speed curve (ready-made or point by point),
  and the direction it plays in (phase 8q, decision records 0115 and 0116), and
  at one speed whether the sound keeps its pitch (phase 8p, decision record
  0111).

  Like `ClipInspector`, it edits one clip for its whole life: changes name the
  clip by the id it had when the section was created, in the project it was
  created on, and name only what changes (one point of a curve, never the
  others), since the view here can be behind the project.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipDirection, ClipView, EditRequest, SpeedCurveShape, SpeedPreset } from "../../api/types";
  import { t, translations } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  const SPEED_CHOICES = [0.5, 1, 1.5, 2];
  const PRESETS: Array<{ value: SpeedPreset; label: MessageKey }> = [
    { value: "montage", label: "inspector.speedPresetMontage" },
    { value: "hero", label: "inspector.speedPresetHero" },
    { value: "bullet", label: "inspector.speedPresetBullet" },
    { value: "flashIn", label: "inspector.speedPresetFlashIn" },
    { value: "flashOut", label: "inspector.speedPresetFlashOut" },
  ];
  const CURVES: Array<{ value: SpeedCurveShape; label: MessageKey }> = [
    { value: "linear", label: "keyframes.curveLinear" },
    { value: "easeIn", label: "keyframes.curveEaseIn" },
    { value: "easeOut", label: "keyframes.curveEaseOut" },
    { value: "easeInOut", label: "keyframes.curveEaseInOut" },
    { value: "hold", label: "keyframes.curveHold" },
  ];

  const clipId = untrack(() => clip.id);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  type Mode = "choices" | "custom" | "curve";
  /** What the user picked here; the clip's own settings decide until then. */
  let chosenMode = $state<Mode | null>(null);
  const mode: Mode = $derived(
    clip.speedCurve ? "curve" : (chosenMode ?? (SPEED_CHOICES.includes(clip.speed) ? "choices" : "custom")),
  );

  const directions: Array<{ value: ClipDirection; label: MessageKey }> = $derived([
    { value: "forward", label: "inspector.directionForward" },
    { value: "reversed", label: "inspector.directionReversed" },
    ...(clip.kind === "video" && clip.hasSound
      ? [{ value: "reversedWithoutSound" as const, label: "inspector.directionReversedSilent" as const }]
      : []),
  ]);

  function edit(request: EditRequest): void {
    void editor.edit(request, openingIdentity);
  }

  function chooseSpeed(speed: number): void {
    chosenMode = "choices";
    edit({ type: "setClipSpeed", clipId, speed });
  }

  function setPoint(index: number, changes: Partial<{ position: number; speed: number; curve: SpeedCurveShape }>): void {
    edit({ type: "setSpeedCurvePoint", clipId, index, changes });
  }

  /** A new point in the middle of the widest gap between the curve's points. */
  function addPoint(): void {
    const positions = clip.speedCurve?.points.map((point) => point.position) ?? [0, 1];
    let position = 0.5;
    let widestGap = 0;
    for (let index = 1; index < positions.length; index += 1) {
      const previous = positions[index - 1] ?? 0;
      const gap = (positions[index] ?? 1) - previous;
      if (gap > widestGap) {
        widestGap = gap;
        position = previous + gap / 2;
      }
    }
    edit({ type: "addSpeedCurvePoint", clipId, position });
  }
</script>

<section class="section">
  <div class="section-head">
    <h3>{t("inspector.speed")}</h3>
    <IconButton
      size="small"
      label={t("inspector.reset")}
      disabled={clip.speed === 1 && clip.speedCurve === null}
      onclick={() => chooseSpeed(1)}
    >
      <Icon name="undo" size={14} />
    </IconButton>
  </div>
  <div class="segmented" role="group" aria-label={t("inspector.speed")}>
    {#each SPEED_CHOICES as speed (speed)}
      <button type="button" aria-pressed={mode === "choices" && clip.speed === speed} onclick={() => chooseSpeed(speed)}>
        {translations.formatNumber(speed, 1)}×
      </button>
    {/each}
    <button type="button" aria-pressed={mode === "custom"} onclick={() => (chosenMode = "custom")}>
      {t("inspector.speedCustom")}
    </button>
    <button type="button" aria-pressed={mode === "curve"} onclick={() => (chosenMode = "curve")}>
      {t("inspector.speedCurve")}
    </button>
  </div>
  {#if mode === "custom"}
    <NumberField
      label={t("inspector.speedValue")}
      unit="×"
      step={0.05}
      decimals={2}
      min={0.1}
      max={16}
      value={clip.speed}
      onCommit={(speed) => edit({ type: "setClipSpeed", clipId, speed })}
    />
  {:else if mode === "curve"}
    <div class="presets" role="group" aria-label={t("inspector.speedPresets")}>
      {#each PRESETS as preset (preset.value)}
        <Button onclick={() => edit({ type: "setClipSpeedCurve", clipId, preset: preset.value })}>{t(preset.label)}</Button>
      {/each}
    </div>
    {#if clip.speedCurve}
      <div class="points-heading" aria-hidden="true">
        <span></span>
        <span>{t("inspector.speedPointsPositionHeading")}</span>
        <span>{t("inspector.speedPointsSpeedHeading")}</span>
      </div>
      <ol class="points" aria-label={t("inspector.speedCurve")}>
        {#each clip.speedCurve.points as point, index (index)}
          {@const isLast = index === (clip.speedCurve?.points.length ?? 0) - 1}
          <li class="point">
            <span class="point-number tabular">{index + 1}</span>
            <NumberField
              hideLabel
              label={t("inspector.speedPointPosition")}
              unit="%"
              step={1}
              decimals={0}
              min={0}
              max={100}
              value={point.position * 100}
              onCommit={(percent) => setPoint(index, { position: percent / 100 })}
            />
            <NumberField
              hideLabel
              label={t("inspector.speedPointSpeed")}
              unit="×"
              step={0.05}
              decimals={2}
              min={0.1}
              max={16}
              value={point.speed}
              onCommit={(speed) => setPoint(index, { speed })}
            />
            <IconButton
              size="small"
              label={t("inspector.speedPointRemove")}
              disabled={(clip.speedCurve?.points.length ?? 0) <= 1}
              onclick={() => edit({ type: "removeSpeedCurvePoint", clipId, index })}
            >
              <Icon name="trash" size={14} />
            </IconButton>
            <!-- The last point has no next point for its curve to lead to. -->
            {#if !isLast}
              <select
                class="point-curve"
                aria-label={t("inspector.speedPointCurve")}
                title={t("inspector.speedPointCurve")}
                value={point.curve}
                onchange={(event) => setPoint(index, { curve: event.currentTarget.value as SpeedCurveShape })}
              >
                {#each CURVES as curve (curve.value)}
                  <option value={curve.value}>{t(curve.label)}</option>
                {/each}
              </select>
            {/if}
          </li>
        {/each}
      </ol>
      <Button onclick={addPoint}><Icon name="plus" size={14} />{t("inspector.speedPointAdd")}</Button>
    {:else}
      <Button onclick={addPoint}><Icon name="plus" size={14} />{t("inspector.speedCurveStart")}</Button>
    {/if}
  {/if}
  <!-- Along a curve the sound always keeps its pitch (decision record 0111): the
       switch follows the clip, not the tab, which stays on Curve after an undo. -->
  {#if !clip.speedCurve && clip.hasSound}
    <label class="check-row" title={t("inspector.keepPitchHint")}>
      <input
        type="checkbox"
        checked={clip.keepsPitch}
        onchange={(event) => edit({ type: "setSpeedKeepsPitch", clipId, keepsPitch: event.currentTarget.checked })}
      />
      <span>{t("inspector.keepPitch")}</span>
    </label>
  {/if}
  <p class="hint">
    {t(
      mode === "curve"
        ? "inspector.speedCurveHint"
        : clip.hasSound && !clip.keepsPitch
          ? "inspector.speedHintPitchFollows"
          : "inspector.speedHint",
    )}
  </p>

  <div class="direction-row">
    <span class="direction-label">{t("inspector.direction")}</span>
    <div class="segmented" role="group" aria-label={t("inspector.direction")}>
      {#each directions as direction (direction.value)}
        <button
          type="button"
          aria-pressed={clip.direction === direction.value}
          onclick={() => edit({ type: "setClipDirection", clipId, direction: direction.value })}
        >
          {t(direction.label)}
        </button>
      {/each}
    </div>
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
    justify-content: space-between;
    min-height: 24px;
  }
  h3 {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }
  .check-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .check-row input {
    accent-color: var(--color-accent);
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
  .segmented {
    display: flex;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .segmented button {
    flex: 1;
    min-height: 28px;
    padding: 0 6px;
    border: 0;
    border-right: 1px solid var(--color-border);
    background: var(--color-bg-inset);
    color: var(--color-text-secondary);
    font-variant-numeric: tabular-nums;
    cursor: pointer;
    display: grid;
    place-items: center;
  }
  .segmented button:last-child {
    border-right: 0;
  }
  .segmented button[aria-pressed="true"] {
    background: var(--color-accent-soft);
    color: var(--color-text);
  }
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
  /* Each point: its place and speed on one line under the headings, and the
     curve to the next point on its own line, wide enough for its name. */
  .points-heading,
  .point {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr) minmax(0, 1fr) 28px;
    align-items: center;
    gap: var(--space-1);
  }
  .points-heading {
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    margin-bottom: calc(-1 * var(--space-1));
  }
  .points {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .point-curve {
    grid-column: 2 / -1;
  }
  .point-number {
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    text-align: center;
  }
  select {
    min-width: 0;
    height: 28px;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    padding: 0 6px;
  }
  .direction-row {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .direction-label {
    font-size: var(--font-size-sm);
    color: var(--color-text-secondary);
  }
</style>

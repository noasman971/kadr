<!--
  The project's format (docs/ux.md, "The project inspector"): its shape or a
  size of its own, its frame rate and its background colour. Each change is one
  undo step and names only what changes. Like the clip sections, changes go to
  the project the section was created on: the panel creates it again when
  another project opens.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { EditRequest, FrameRateChoice, ProjectView } from "../../api/types";
  import { t, translations } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import { formatTimecode } from "../../time/ticks";
  import NumberField from "../../ui/NumberField.svelte";
  import { formatFrameRate } from "./projectFormat";
  import {
    FRAME_RATE_CHOICES,
    LARGEST_CANVAS_SIDE,
    PROJECT_SHAPES,
    SMALLEST_CANVAS_SIDE,
    canvasInShape,
    frameRateChoiceOf,
    shapeOfCanvas,
    type ProjectShape,
  } from "./projectShapes";

  interface Props {
    view: ProjectView;
  }

  let { view }: Props = $props();

  const openingIdentity = untrack(() => view.openingIdentity);

  const SHAPE_LABELS: Record<ProjectShape, MessageKey> = {
    landscape: "inspector.shape.landscape",
    vertical: "inspector.shape.vertical",
    square: "inspector.shape.square",
    portrait: "inspector.shape.portrait",
    classic: "inspector.shape.classic",
    cinema: "inspector.shape.cinema",
  };
  const CUSTOM = "custom";
  const OTHER_FRAME_RATE = "other";

  const canvas = $derived({ width: view.settings.canvasWidth, height: view.settings.canvasHeight });
  const shape = $derived(shapeOfCanvas(canvas));
  const frameRate = $derived(frameRateChoiceOf(view.settings));
  const clipCount = $derived(view.tracks.reduce((count, track) => count + track.clips.length, 0));

  function edit(request: EditRequest): void {
    void editor.edit(request, openingIdentity);
  }

  function chooseShape(choice: string): void {
    // The canvas as the project has it now, if it is still the one shown.
    const settings = editor.view?.openingIdentity === openingIdentity ? editor.view.settings : undefined;
    if (!settings || choice === CUSTOM) {
      return;
    }
    const current = { width: settings.canvasWidth, height: settings.canvasHeight };
    const size = canvasInShape(choice as ProjectShape, current);
    if (size.width !== current.width || size.height !== current.height) {
      edit({ type: "setCanvasSize", width: size.width, height: size.height });
    }
  }

  function chooseFrameRate(choice: string): void {
    if (choice !== OTHER_FRAME_RATE) {
      edit({ type: "setProjectSettings", changes: { frameRate: choice as FrameRateChoice } });
    }
  }

  function formatChoice(numerator: number, denominator: number): string {
    return t("inspector.frameRateValue", { value: translations.formatNumber(numerator / denominator, 3) });
  }
</script>

<section class="section" aria-label={t("inspector.format")}>
  <h3>{t("inspector.format")}</h3>
  {#if view.adoptsFirstVideoFormat}
    <p class="hint">{t("inspector.formatAutomatic")}</p>
  {/if}
  <label class="row">
    <span>{t("inspector.shape")}</span>
    <select value={shape ?? CUSTOM} onchange={(event) => chooseShape(event.currentTarget.value)}>
      {#each PROJECT_SHAPES as choice (choice.shape)}
        <option value={choice.shape}>{t(SHAPE_LABELS[choice.shape])}</option>
      {/each}
      <option value={CUSTOM} disabled>{t("inspector.shape.custom")}</option>
    </select>
  </label>
  <div class="size" role="group" aria-label={t("inspector.canvas")} title={t("inspector.customSizeHint")}>
    <NumberField
      label={t("inspector.width")}
      unit="px"
      step={2}
      decimals={0}
      min={SMALLEST_CANVAS_SIDE}
      max={LARGEST_CANVAS_SIDE}
      value={canvas.width}
      onCommit={(width) => edit({ type: "setCanvasSize", width })}
    />
    <NumberField
      label={t("inspector.height")}
      unit="px"
      step={2}
      decimals={0}
      min={SMALLEST_CANVAS_SIDE}
      max={LARGEST_CANVAS_SIDE}
      value={canvas.height}
      onCommit={(height) => edit({ type: "setCanvasSize", height })}
    />
  </div>
  <p class="hint">{t("inspector.shapeHint")}</p>
  <label class="row">
    <span>{t("inspector.frameRate")}</span>
    <select value={frameRate ?? OTHER_FRAME_RATE} onchange={(event) => chooseFrameRate(event.currentTarget.value)}>
      {#if !frameRate}
        <option value={OTHER_FRAME_RATE} disabled>
          {t("inspector.frameRateCurrent", { value: formatFrameRate(view.settings) })}
        </option>
      {/if}
      {#each FRAME_RATE_CHOICES as choice (choice.choice)}
        <option value={choice.choice}>{formatChoice(choice.numerator, choice.denominator)}</option>
      {/each}
    </select>
  </label>
  <label class="row">
    <span>{t("inspector.background")}</span>
    <input
      type="color"
      value={view.settings.backgroundColor.slice(0, 7)}
      onchange={(event) => edit({ type: "setProjectSettings", changes: { backgroundColor: event.currentTarget.value } })}
    />
  </label>
  <p class="hint">{t("inspector.backgroundHint")}</p>
  <dl>
    <dt>{t("inspector.length")}</dt>
    <dd class="tabular">{formatTimecode(view.durationTicks, editor.frameRate)}</dd>
    <dt>{t("inspector.media")}</dt>
    <dd class="tabular">{view.media.length}</dd>
    <dt>{t("inspector.clips")}</dt>
    <dd class="tabular">{clipCount}</dd>
  </dl>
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
    grid-template-columns: minmax(0, 1fr) 160px;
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
  input[type="color"] {
    justify-self: end;
    width: 48px;
    height: 28px;
    padding: 2px;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
  }
  .size {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  dl {
    margin: var(--space-2) 0 0;
    display: grid;
    grid-template-columns: 92px 1fr;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  dt {
    color: var(--color-text-secondary);
  }
  dd {
    margin: 0;
  }
</style>

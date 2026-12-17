<!--
  The inspector's Blur section for a video clip (docs/ux.md, "Blurring a face"):
  add a blur with the preview's tool, then, for each tracked blur, its style,
  strength, shape and margin, turn it off or delete it. At the playhead, the
  blur's box (position and size, in the video's pixels) to change by hand,
  the boxes placed by hand to jump between or remove, and where the blur
  hides nothing (decision record 0130). Every finished change is one undo step.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { BlurBoxView, BlurSettings, BlurStyleChoice, ClipView, SourceRegion, TrackedBlurView } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { backend } from "../../api/backend";
  import { isInUnsureRangeOf, nextUnsureMoment } from "../../blur/unsureMoments";
  import { blurTool } from "../../state/blurTool.svelte";
  import { playback } from "../../state/playback.svelte";
  import { editor } from "../../state/editor.svelte";
  import { formatTimecode } from "../../time/ticks";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  // The inspector is keyed by clip id, so this section edits one clip for its
  // whole life. Requests name it by the id it had when the section was created,
  // never `clip.id`: a field sends its value as the inspector closes (WebView2
  // blurs a typed number and reports an open colour picker while removing
  // them), and by then `clip` is another clip, or none (see ClipInspector).
  const clipId = untrack(() => clip.id);
  // Its project too: Claude may open another one, where the same id names
  // another clip, before a request is sent (see ClipInspector).
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  /** The strength a style starts with when the user switches to it. */
  const DEFAULT_STRENGTH: Record<BlurStyleChoice, number> = { blur: 30, pixels: 24, mask: 30 };
  const STYLES: Array<{ value: BlurStyleChoice; label: "blur.style.blur" | "blur.style.pixels" | "blur.style.mask" }> = [
    { value: "blur", label: "blur.style.blur" },
    { value: "pixels", label: "blur.style.pixels" },
    { value: "mask", label: "blur.style.mask" },
  ];

  const isToolBusy = $derived(blurTool.phase === "tracking");
  const unavailableReason = $derived(isToolBusy ? t("blur.busy") : null);

  // Only what changes: the view may be behind (an earlier change not answered
  // yet, or Claude's change), and the back end keeps every other setting.
  function change(blur: TrackedBlurView, changes: Partial<BlurSettings>): void {
    void editor.edit({ type: "setBlurSettings", clipId, effectId: blur.effectId, changes }, openingIdentity);
  }

  function changeStyle(blur: TrackedBlurView, style: BlurStyleChoice): void {
    if (style !== blur.settings.style) {
      change(blur, { style, strength: DEFAULT_STRENGTH[style] });
    }
  }

  function addBlur(): void {
    // The tool works on the clip at the playhead: bring the playhead into this clip first.
    const end = clip.startTicks + clip.durationTicks;
    if (editor.playheadTicks < clip.startTicks || editor.playheadTicks >= end) {
      editor.seek(clip.startTicks);
    }
    editor.selectedClipIds = [clipId];
    blurTool.start();
  }

  function rangeCountOf(blur: TrackedBlurView): number {
    return blur.unsureRanges.length;
  }

  /** Puts the playhead in the middle of this clip's next moment to check. */
  function goToNextMoment(): void {
    const view = editor.view;
    const moment = view ? nextUnsureMoment(view, editor.playheadTicks, clipId) : null;
    if (moment) {
      playback.seek(moment.middleTicks);
    }
  }

  // In a stretch to check too: it may lie under a neighbour's transition,
  // past the clip's cut, where the face shows as well.
  const isPlayheadInClip = $derived(
    (editor.playheadTicks >= clip.startTicks && editor.playheadTicks < clip.startTicks + clip.durationTicks) ||
      isInUnsureRangeOf(clip, editor.playheadTicks),
  );

  /**
   * `blur`'s box at the playhead, from the overlay the preview fetched for
   * this clip; `null` while playing or outside the clip.
   */
  function boxAtPlayhead(blur: TrackedBlurView): BlurBoxView | null {
    const overlay = blurTool.overlay;
    if (!overlay || overlay.clipId !== clipId) {
      return null;
    }
    return overlay.blurBoxes.find((box) => box.effectId === blur.effectId) ?? null;
  }

  type BoxField = "centerX" | "centerY" | "width" | "height";

  function boxFieldValue(region: SourceRegion, field: BoxField): number {
    switch (field) {
      case "centerX":
        return region.left + region.width / 2;
      case "centerY":
        return region.top + region.height / 2;
      case "width":
        return region.width;
      case "height":
        return region.height;
    }
  }

  /** `region` with one field changed, the centre kept when the size changes. */
  function withBoxField(region: SourceRegion, field: BoxField, value: number): SourceRegion {
    const centerX = region.left + region.width / 2;
    const centerY = region.top + region.height / 2;
    switch (field) {
      case "centerX":
        return { ...region, left: value - region.width / 2 };
      case "centerY":
        return { ...region, top: value - region.height / 2 };
      case "width":
        return { ...region, left: centerX - value / 2, width: value };
      case "height":
        return { ...region, top: centerY - value / 2, height: value };
    }
  }

  /** Places `blur`'s box at the playhead by hand, one field changed. */
  function placeBox(blur: TrackedBlurView, box: BlurBoxView, field: BoxField, value: number): void {
    if (Math.abs(boxFieldValue(box.region, field) - value) < 0.05) {
      return;
    }
    void editor.edit(
      {
        type: "placeBlurBox",
        clipId,
        effectId: blur.effectId,
        timeTicks: editor.playheadTicks,
        region: withBoxField(box.region, field, value),
      },
      openingIdentity,
    );
  }

  function removeBox(blur: TrackedBlurView): void {
    void editor.edit({ type: "removeBlurBox", clipId, effectId: blur.effectId, timeTicks: editor.playheadTicks }, openingIdentity);
  }

  /** The playhead goes to `blur`'s previous (-1) or next (1) box placed by hand. */
  function goToBox(blur: TrackedBlurView, direction: -1 | 1): void {
    const now = editor.playheadTicks;
    const times = blur.handPlacedBoxes.map((box) => box.timeTicks);
    const target =
      direction > 0
        ? times.filter((time) => time > now).reduce((best, time) => Math.min(best, time), Infinity)
        : times.filter((time) => time < now).reduce((best, time) => Math.max(best, time), -Infinity);
    if (Number.isFinite(target)) {
      playback.seek(target);
    }
  }

  function hasBoxBefore(blur: TrackedBlurView): boolean {
    return blur.handPlacedBoxes.some((box) => box.timeTicks < editor.playheadTicks);
  }

  function hasBoxAfter(blur: TrackedBlurView): boolean {
    return blur.handPlacedBoxes.some((box) => box.timeTicks > editor.playheadTicks);
  }

  function setShownFromHere(blur: TrackedBlurView, isShown: boolean): void {
    void editor.edit(
      { type: "setBlurShownFrom", clipId, effectId: blur.effectId, timeTicks: editor.playheadTicks, isShown },
      openingIdentity,
    );
  }

  function lostRangeCountOf(blur: TrackedBlurView): number {
    return blur.unsureRanges.filter((range) => range.confidence === "lost").length;
  }

  /** Starts correcting `blur` from its box under the playhead (the keyboard way to drag it). */
  async function correctHere(blur: TrackedBlurView): Promise<void> {
    playback.pause();
    const overlay = await backend.getClipOverlay(clipId, editor.playheadTicks).catch(() => null);
    const box = overlay?.blurBoxes.find((candidate) => candidate.effectId === blur.effectId);
    if (overlay && box) {
      blurTool.startCorrection(clipId, blur.effectId, box.region, box.shape);
      blurTool.overlay = overlay;
    }
  }
</script>

<section class="section">
  <div class="section-head">
    <h3>{t("blur.section")}</h3>
    <Button disabled={isToolBusy} title={unavailableReason ?? `${t("blur.add")} (B)`} onclick={addBlur}>
      <Icon name="scanFace" size={14} />
      {t("blur.add")}
    </Button>
  </div>

  {#if clip.trackedBlurs.length === 0}
    <p class="hint">{t("blur.empty")}</p>
  {/if}

  {#each clip.trackedBlurs as blur, index (blur.effectId)}
    {@const box = boxAtPlayhead(blur)}
    <div class="blur" class:off={!blur.isEnabled}>
      <div class="blur-head">
        <span class="blur-name">{t("blur.name", { number: index + 1 })}</span>
        <IconButton
          size="small"
          label={blur.isEnabled ? t("blur.turnOff") : t("blur.turnOn")}
          pressed={!blur.isEnabled}
          onclick={() => void editor.edit({ type: "setBlurEnabled", clipId, effectId: blur.effectId, isEnabled: !blur.isEnabled }, openingIdentity)}
        >
          <Icon name={blur.isEnabled ? "eye" : "eyeOff"} size={14} />
        </IconButton>
        <IconButton
          size="small"
          label={t("blur.remove")}
          onclick={() => void editor.edit({ type: "removeBlur", clipId, effectId: blur.effectId }, openingIdentity)}
        >
          <Icon name="trash" size={14} />
        </IconButton>
      </div>

      {#if rangeCountOf(blur) === 0}
        <p class="status sure"><Icon name="circleCheck" size={14} />{t("blur.allSure")}</p>
      {:else}
        <div class="status-row">
          <p class="status unsure"><Icon name="alert" size={14} />{t("blur.rangesToCheck", { count: rangeCountOf(blur) })}</p>
          <Button variant="ghost" title="{t('blur.nextMoment')} (Shift+B)" onclick={goToNextMoment}>{t("blur.nextMoment")}</Button>
        </div>
      {/if}
      <Button
        disabled={!isPlayheadInClip || !blur.isEnabled || isToolBusy}
        title={isPlayheadInClip ? t("blur.correctHereHint") : t("blur.playheadOutside")}
        onclick={() => void correctHere(blur)}
      >
        {t("blur.correctHere")}
      </Button>

      <div class="at-playhead">
        <div class="at-playhead-head">
          <span class="at-playhead-title">{t("blur.atPlayhead", { time: formatTimecode(editor.playheadTicks, editor.frameRate) })}</span>
          {#if box?.isHandPlaced}
            <span class="placed" title={t("blur.placedByHandHint")}><Icon name="diamond" size={12} filled />{t("blur.placedByHand")}</span>
          {/if}
          <span class="box-steps">
            <IconButton size="small" label={t("blur.previousBox")} disabled={!hasBoxBefore(blur)} onclick={() => goToBox(blur, -1)}>
              <Icon name="chevronLeft" size={14} />
            </IconButton>
            <span class="box-count tabular" title={t("blur.boxCountHint")}>{blur.handPlacedBoxes.length}</span>
            <IconButton size="small" label={t("blur.nextBox")} disabled={!hasBoxAfter(blur)} onclick={() => goToBox(blur, 1)}>
              <Icon name="chevronRight" size={14} />
            </IconButton>
          </span>
        </div>
        {#if box}
          {#if box.isHidingHere}
            <div class="box-fields">
              <NumberField label={t("blur.centerX")} unit="px" min={-100000} max={100000} value={Math.round(boxFieldValue(box.region, "centerX"))} onCommit={(value) => placeBox(blur, box, "centerX", value)} />
              <NumberField label={t("blur.centerY")} unit="px" min={-100000} max={100000} value={Math.round(boxFieldValue(box.region, "centerY"))} onCommit={(value) => placeBox(blur, box, "centerY", value)} />
              <NumberField label={t("blur.width")} unit="px" min={2} max={100000} value={Math.round(box.region.width)} onCommit={(value) => placeBox(blur, box, "width", value)} />
              <NumberField label={t("blur.height")} unit="px" min={2} max={100000} value={Math.round(box.region.height)} onCommit={(value) => placeBox(blur, box, "height", value)} />
            </div>
            {#if box.isHandPlaced}
              <Button variant="ghost" onclick={() => removeBox(blur)}><Icon name="trash" size={14} />{t("blur.removeBox")}</Button>
            {:else}
              <p class="hint">{t("blur.placeHint")}</p>
            {/if}
            <Button title={t("blur.removeFromHereHint")} onclick={() => setShownFromHere(blur, false)}>
              <Icon name="eyeOff" size={14} />{t("blur.removeFromHere")}
            </Button>
          {:else}
            <p class="status off-here"><Icon name="eyeOff" size={14} />{t("blur.offHere")}</p>
            <Button title={t("blur.showFromHereHint")} onclick={() => setShownFromHere(blur, true)}>
              <Icon name="eye" size={14} />{t("blur.showFromHere")}
            </Button>
          {/if}
        {:else}
          <p class="hint">{isPlayheadInClip ? t("blur.atPlayheadWhilePaused") : t("blur.playheadOutside")}</p>
        {/if}
        {#if lostRangeCountOf(blur) > 0}
          <Button variant="ghost" title={t("blur.removeWhereLostHint")} onclick={() => void editor.edit({ type: "removeBlurWhereLost", clipId, effectId: blur.effectId }, openingIdentity)}>
            {t("blur.removeWhereLost", { count: lostRangeCountOf(blur) })}
          </Button>
        {/if}
        {#if blur.offRanges.length > 0}
          <p class="hint">{t("blur.offRangeCount", { count: blur.offRanges.length })}</p>
        {/if}
      </div>

      <div class="segmented" role="group" aria-label={t("blur.style")}>
        {#each STYLES as style (style.value)}
          <button type="button" aria-pressed={blur.settings.style === style.value} onclick={() => changeStyle(blur, style.value)}>
            {t(style.label)}
          </button>
        {/each}
      </div>
      {#if blur.settings.style === "mask"}
        <label class="row">
          <span>{t("blur.maskColor")}</span>
          <input type="color" value={blur.settings.maskColor} onchange={(event) => change(blur, { maskColor: event.currentTarget.value })} />
        </label>
      {:else}
        <NumberField
          label={blur.settings.style === "pixels" ? t("blur.pixelSize") : t("blur.strength")}
          unit="px"
          min={blur.settings.style === "pixels" ? 2 : 1}
          max={blur.settings.style === "pixels" ? 512 : 500}
          value={blur.settings.strength}
          onCommit={(strength) => change(blur, { strength })}
        />
      {/if}
      <div class="segmented" role="group" aria-label={t("blur.shape")}>
        <button type="button" aria-pressed={blur.settings.shape === "ellipse"} onclick={() => change(blur, { shape: "ellipse" })}>{t("blur.shape.ellipse")}</button>
        <button type="button" aria-pressed={blur.settings.shape === "rectangle"} onclick={() => change(blur, { shape: "rectangle" })}>{t("blur.shape.rectangle")}</button>
      </div>
      <NumberField
        label={t("blur.margin")}
        unit="%"
        min={0}
        max={200}
        value={blur.settings.marginInPercent}
        onCommit={(marginInPercent) => change(blur, { marginInPercent })}
      />
    </div>
  {/each}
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
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
  .blur {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
  }
  .blur.off {
    opacity: 0.6;
  }
  .blur-head {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }
  .blur-name {
    flex: 1;
    font-weight: var(--font-weight-medium);
  }
  .status {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    margin: 0;
    font-size: var(--font-size-xs);
  }
  .status-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .status.sure {
    color: var(--color-success);
  }
  .status.unsure {
    color: var(--color-warning);
  }
  .at-playhead {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-top: var(--space-2);
    border-top: 1px solid var(--color-border);
  }
  .at-playhead-head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .at-playhead-title {
    flex: 1;
    color: var(--color-text-secondary);
  }
  .placed {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    color: var(--color-accent-text);
    font-size: var(--font-size-xs);
  }
  .box-steps {
    display: inline-flex;
    align-items: center;
  }
  .box-count {
    min-width: 1.5em;
    text-align: center;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
  }
  .box-fields {
    display: grid;
    grid-template-columns: 1fr;
    gap: var(--space-2);
  }
  .status.off-here {
    color: var(--color-text-secondary);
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
    background: var(--color-bg-panel);
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  .segmented button:last-child {
    border-right: 0;
  }
  .segmented button[aria-pressed="true"] {
    background: var(--color-accent-soft);
    color: var(--color-text);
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
  input[type="color"] {
    width: 100%;
    height: 28px;
    padding: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: transparent;
  }
</style>

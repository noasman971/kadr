<!--
  The inspector's Beats section for a clip with sound (docs/ux.md, "Beats";
  decision record 0112): finds the beats of its music in the background, then
  keeps them on the clip as markers, drawn on the timeline, where dragged
  edges snap to them. The clip keeps its beats when it is cut, trimmed, moved
  or sped up: they belong to its sound.

  Like `ClipInspector`, it acts on one clip for its whole life, in the project
  it was created on. A detection goes on when the section closes (another
  clip selected): its beats land on this clip all the same.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipView } from "../../api/types";
  import { t, translations } from "../../i18n/i18n.svelte";
  import { beats } from "../../state/beats.svelte";
  import { editor } from "../../state/editor.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  const clipId = untrack(() => clip.id);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  const isDetectingThisClip = $derived(beats.isDetecting(clipId));
  const isDetectingAnotherClip = $derived(beats.clipId !== null && beats.clipId !== clipId);
  const summary = $derived.by(() => {
    const found = clip.beats;
    if (!found) {
      return null;
    }
    const count = found.beatTicks.length;
    // Along a speed curve the tempo changes, so the back end gives none.
    if (clip.speedCurve) {
      return t("beats.summaryAlongCurve", { count });
    }
    return found.tempoBpm === null
      ? t("beats.summaryWithoutTempo", { count })
      : t("beats.summary", { count, tempo: translations.formatNumber(found.tempoBpm, 1) });
  });

  function removeBeats(): void {
    void editor.edit({ type: "removeBeats", clipId }, openingIdentity);
  }
</script>

<section class="section">
  <div class="section-head">
    <h3>{t("beats.section")}</h3>
    {#if clip.beats}
      <IconButton size="small" label={t("beats.remove")} onclick={removeBeats}>
        <Icon name="trash" size={14} />
      </IconButton>
    {/if}
  </div>
  {#if isDetectingThisClip}
    <div class="progress-row">
      <p class="status" aria-live="polite">{t("beats.detecting", { percent: beats.percentDone })}</p>
      <Button variant="ghost" onclick={() => beats.stop()}>{t("beats.stop")}</Button>
    </div>
    <progress max="100" value={beats.percentDone}></progress>
  {:else}
    {#if summary}
      <p class="summary">{summary}</p>
    {/if}
    <Button
      disabled={isDetectingAnotherClip}
      title={isDetectingAnotherClip ? t("beats.otherClipRunning") : t("beats.detectHint")}
      onclick={() => void beats.detect(clipId, openingIdentity)}
    >
      <Icon name="music" size={14} />{clip.beats ? t("beats.detectAgain") : t("beats.detect")}
    </Button>
  {/if}
  <p class="hint">{t("beats.hint")}</p>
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
  .summary {
    margin: 0;
    font-size: var(--font-size-sm);
    font-variant-numeric: tabular-nums;
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
  .status {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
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

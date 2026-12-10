<!--
  The inspector's Sound section for a clip with sound (docs/ux.md, "Sound"): its
  volume (animatable), fades at its start and end, its loudness measured and
  brought to a target, a video's sound extracted to an audio track, and its
  silences removed. Every finished change is one edit, so one undo step.

  Like `ClipInspector`, it edits one clip for its whole life: changes name the
  clip by the id it had when the section was created, in the project it was
  created on, and read its settings from that project at that moment, never
  from props (a field can commit while the section is being removed, after
  Claude opened another project).
-->
<script lang="ts">
  import { onDestroy, untrack } from "svelte";

  import type { ClipView, EditRequest } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { LOUDNESS_TARGET_RANGE, type LoudnessScope, formatLoudness, loudness, soundStateOf } from "../../state/loudness.svelte";
  import { TICKS_PER_SECOND } from "../../time/ticks";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";
  import AnimatableField from "./AnimatableField.svelte";
  import SilenceRemovalDialog from "./SilenceRemovalDialog.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  /** The longest fade the engine accepts (`kadr_core::sound_fades`). */
  const MAXIMUM_FADE_SECONDS = 60;

  const clipId = untrack(() => clip.id);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);
  const scope: LoudnessScope = { kind: "clip", clipId };

  let isSilenceDialogOpen = $state(false);
  /** The last loudness measured here, with the sound it measured. */
  let measured = $state<{ lufs: number | null; soundState: string } | null>(null);

  const isMeasuring = $derived(loudness.isMeasuring(scope));
  /** The measure, while it still describes the clip (volume, fades, range unchanged). */
  const shownLoudness = $derived(measured !== null && measured.soundState === soundStateOf(clip) ? measured : null);
  const fadeInSeconds = $derived(clip.soundFades.fadeInTicks / TICKS_PER_SECOND);
  const fadeOutSeconds = $derived(clip.soundFades.fadeOutTicks / TICKS_PER_SECOND);
  const areFadesShortened = $derived(clip.soundFades.fadeInTicks + clip.soundFades.fadeOutTicks > clip.durationTicks);
  /** A video on a video track: its sound can go to an audio track of its own. */
  const canExtractSound = $derived(clip.kind === "video");
  /** Silent everywhere: its sound was extracted already, or turned down. */
  const isSilenced = $derived(clip.volume.keyframes.length === 0 && clip.volume.value === 0);

  onDestroy(() => {
    if (loudness.isMeasuring(scope)) {
      loudness.stop();
    }
  });

  /** This clip as the project has it now, or `undefined` once it is gone. */
  function currentClip(): ClipView | undefined {
    return editor.clipOfOpening(openingIdentity, clipId);
  }

  function edit(request: EditRequest): void {
    void editor.edit(request, openingIdentity);
  }

  /** The volume of a clip that is not animated (the slider and Reset). */
  function setVolume(amount: number): void {
    edit({ type: "setClipValue", clipId, value: "volume", amount, timeTicks: editor.playheadTicks });
  }

  /** Changes one fade only: the other keeps its length as the project has it. */
  function setFade(edge: "in" | "out", seconds: number): void {
    if (currentClip()) {
      const ticks = Math.round(seconds * TICKS_PER_SECOND);
      edit({ type: "setSoundFades", clipId, changes: edge === "in" ? { fadeInTicks: ticks } : { fadeOutTicks: ticks } });
    }
  }

  async function measureLoudness(): Promise<void> {
    const before = currentClip();
    if (!before) {
      return;
    }
    const soundState = soundStateOf(before);
    const report = await loudness.measure(scope, openingIdentity);
    const result = report?.clips.find((measure) => measure.clipId === clipId);
    if (result) {
      measured = { lufs: result.loudnessLufs, soundState };
    }
  }

  async function normalizeLoudness(): Promise<void> {
    const report = await loudness.normalize(scope, loudness.targetLufs, openingIdentity);
    const result = report?.clips.find((measure) => measure.clipId === clipId);
    // The project shown is the normalised one by now.
    const after = currentClip();
    if (result && after) {
      measured = { lufs: result.loudnessAfterLufs ?? result.loudnessLufs, soundState: soundStateOf(after) };
    }
  }

  /** Moves the sound to an audio track, then selects the new sound clip. */
  async function extractSound(): Promise<void> {
    const createdClipIds = await editor.edit({ type: "extractAudio", clipId }, openingIdentity);
    if (createdClipIds.length > 0 && editor.shownOpeningIdentity() === openingIdentity) {
      editor.selectedClipIds = createdClipIds;
    }
  }
</script>

<section class="section">
  <div class="section-head">
    <h3>{t("inspector.sound")}</h3>
    <IconButton size="small" label={t("inspector.reset")} disabled={clip.volume.keyframes.length > 0} onclick={() => setVolume(1)}>
      <Icon name="undo" size={14} />
    </IconButton>
  </div>
  <AnimatableField {clip} value="volume" label={t("inspector.volume")} unit="%" min={0} max={400} fieldFactor={100} />
  {#if clip.volume.keyframes.length === 0}
    <input
      class="slider"
      type="range"
      min="0"
      max="400"
      step="1"
      aria-label={t("inspector.volume")}
      value={clip.volume.value * 100}
      onchange={(event) => setVolume(Number(event.currentTarget.value) / 100)}
    />
  {/if}

  <NumberField
    label={t("sound.fadeIn")}
    unit="s"
    step={0.1}
    decimals={1}
    min={0}
    max={MAXIMUM_FADE_SECONDS}
    value={fadeInSeconds}
    onCommit={(seconds) => setFade("in", seconds)}
  />
  <NumberField
    label={t("sound.fadeOut")}
    unit="s"
    step={0.1}
    decimals={1}
    min={0}
    max={MAXIMUM_FADE_SECONDS}
    value={fadeOutSeconds}
    onCommit={(seconds) => setFade("out", seconds)}
  />
  {#if areFadesShortened}
    <p class="hint">{t("sound.fadesShortened")}</p>
  {/if}

  <div class="loudness">
    <div class="loudness-row">
      <span class="label">{t("loudness.label")}</span>
      <span class="value" aria-live="polite">{shownLoudness ? formatLoudness(shownLoudness.lufs) : t("loudness.notMeasured")}</span>
      <Button variant="ghost" disabled={isMeasuring} onclick={() => void measureLoudness()}>{t("loudness.measure")}</Button>
    </div>
    {#if isMeasuring}
      <div class="progress-row">
        <p class="status">
          {loudness.isNormalizing ? t("loudness.normalizing", { percent: loudness.percentDone }) : t("loudness.measuring", { percent: loudness.percentDone })}
        </p>
        <Button variant="ghost" onclick={() => loudness.stop()}>{t("loudness.stop")}</Button>
      </div>
      <progress max="100" value={loudness.percentDone}></progress>
    {/if}
    <NumberField
      label={t("loudness.target")}
      unit="LUFS"
      step={1}
      decimals={1}
      min={LOUDNESS_TARGET_RANGE.minimum}
      max={LOUDNESS_TARGET_RANGE.maximum}
      value={loudness.targetLufs}
      onCommit={(target) => (loudness.targetLufs = target)}
    />
    <Button disabled={isMeasuring || isSilenced} title={t("loudness.normalizeHint")} onclick={() => void normalizeLoudness()}>
      <Icon name="volume" size={14} />{t("loudness.normalize")}
    </Button>
  </div>

  {#if canExtractSound}
    <Button disabled={isSilenced} title={isSilenced ? t("sound.extractSilenced") : t("sound.extractHint")} onclick={() => void extractSound()}>
      <Icon name="music" size={14} />{t("sound.extract")}
    </Button>
  {/if}
  <Button onclick={() => (isSilenceDialogOpen = true)}><Icon name="scissors" size={14} />{t("inspector.removeSilences")}</Button>
</section>
{#if isSilenceDialogOpen}
  <SilenceRemovalDialog {clip} onClose={() => (isSilenceDialogOpen = false)} />
{/if}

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
  .slider {
    width: 100%;
    accent-color: var(--color-accent);
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
  .loudness {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-top: var(--space-1);
  }
  .loudness-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .loudness-row .label {
    color: var(--color-text-secondary);
  }
  .loudness-row .value {
    flex: 1;
    text-align: right;
    font-variant-numeric: tabular-nums;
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

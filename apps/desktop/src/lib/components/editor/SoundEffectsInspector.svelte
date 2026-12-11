<!--
  The inspector's Sound effects section for a clip with sound (docs/ux.md,
  "Sound effects"; decision record 0110): a voice preset, then each effect the
  clip has (pitch, equaliser, echo, reverb, in the order the sound goes
  through them) with its settings, a switch that turns it off without losing
  them, and a button that removes it. Every finished change is one edit, so
  one undo step; the preview plays it as the export writes it.

  Like `ClipInspector`, it edits one clip for its whole life: changes name the
  clip by the id it had when the section was created, in the project it was
  created on, and name the effect by its kind (a clip has one of each), never
  by values read from props when a field commits.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type {
    ClipView,
    EditRequest,
    SoundEffectChanges,
    SoundEffectKind,
    SoundEffectView,
    VoicePresetChoice,
  } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  /** The effects, in the order the sound goes through them. */
  const KINDS: Array<{ kind: SoundEffectKind; label: MessageKey; hint: MessageKey }> = [
    { kind: "pitchShift", label: "soundEffects.pitchShift", hint: "soundEffects.pitchShiftHint" },
    { kind: "equalizer", label: "soundEffects.equalizer", hint: "soundEffects.equalizerHint" },
    { kind: "echo", label: "soundEffects.echo", hint: "soundEffects.echoHint" },
    { kind: "reverb", label: "soundEffects.reverb", hint: "soundEffects.reverbHint" },
  ];
  const PRESETS: Array<{ preset: VoicePresetChoice; label: MessageKey }> = [
    { preset: "deeper", label: "soundEffects.preset.deeper" },
    { preset: "higher", label: "soundEffects.preset.higher" },
    { preset: "robot", label: "soundEffects.preset.robot" },
    { preset: "telephone", label: "soundEffects.preset.telephone" },
    { preset: "radio", label: "soundEffects.preset.radio" },
  ];
  /** The limits the engine accepts (`kadr_core::sound_effect`). */
  const LOWEST_FREQUENCY_HERTZ = 20;
  const HIGHEST_FREQUENCY_HERTZ = 20_000;
  const LARGEST_GAIN_DECIBELS = 24;
  const LONGEST_ECHO_SECONDS = 2;
  const SHORTEST_ECHO_SECONDS = 0.001;
  const LARGEST_FEEDBACK_PERCENT = 90;
  const LARGEST_SHIFT_SEMITONES = 12;
  /** The preset menu's first entry, which chooses nothing. */
  const NO_CHOICE = "";
  /** The preset menu's last entry: no effect at all. */
  const REMOVE_ALL = "none";

  const clipId = untrack(() => clip.id);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  const effectsShown = $derived(
    clip.soundEffects.map((effect) => ({ effect, names: KINDS.find((entry) => entry.kind === effect.kind) })),
  );
  const kindsToAdd = $derived(KINDS.filter(({ kind }) => !clip.soundEffects.some((effect) => effect.kind === kind)));

  function edit(request: EditRequest): void {
    void editor.edit(request, openingIdentity);
  }

  /** Adds the effect of `changes.kind`, or changes only the settings named. */
  function change(changes: SoundEffectChanges): void {
    edit({ type: "setSoundEffect", clipId, changes });
  }

  function choosePreset(select: HTMLSelectElement): void {
    const choice = select.value;
    select.value = NO_CHOICE;
    if (choice === NO_CHOICE) {
      return;
    }
    edit({ type: "applyVoicePreset", clipId, preset: choice === REMOVE_ALL ? null : (choice as VoicePresetChoice) });
  }

  function addEffect(select: HTMLSelectElement): void {
    const kind = select.value as SoundEffectKind | "";
    select.value = NO_CHOICE;
    if (kind !== "") {
      change({ kind } as SoundEffectChanges);
    }
  }

  function toggle(effect: SoundEffectView): void {
    edit({ type: "setSoundEffectEnabled", clipId, effectId: effect.effectId, isEnabled: !effect.isEnabled });
  }

  function remove(effect: SoundEffectView): void {
    edit({ type: "removeSoundEffect", clipId, effectId: effect.effectId });
  }
</script>

<section class="section">
  <div class="section-head">
    <h3>{t("soundEffects.section")}</h3>
  </div>
  <label class="row" title={t("soundEffects.presetHint")}>
    <span>{t("soundEffects.preset")}</span>
    <select value={NO_CHOICE} onchange={(event) => choosePreset(event.currentTarget)}>
      <option value={NO_CHOICE}>{t("soundEffects.presetChoose")}</option>
      {#each PRESETS as entry (entry.preset)}
        <option value={entry.preset}>{t(entry.label)}</option>
      {/each}
      {#if clip.soundEffects.length > 0}
        <option value={REMOVE_ALL}>{t("soundEffects.presetNone")}</option>
      {/if}
    </select>
  </label>

  {#each effectsShown as { effect, names } (effect.effectId)}
    <div class="effect" class:off={!effect.isEnabled}>
      <div class="effect-head">
        <span class="effect-name" title={names ? t(names.hint) : undefined}>{names ? t(names.label) : effect.kind}</span>
        <IconButton
          size="small"
          label={effect.isEnabled ? t("soundEffects.turnOff") : t("soundEffects.turnOn")}
          pressed={!effect.isEnabled}
          onclick={() => toggle(effect)}
        >
          <Icon name={effect.isEnabled ? "eye" : "eyeOff"} size={14} />
        </IconButton>
        <IconButton size="small" label={t("soundEffects.remove")} onclick={() => remove(effect)}>
          <Icon name="trash" size={14} />
        </IconButton>
      </div>
      {#if effect.kind === "pitchShift"}
        <NumberField
          label={t("soundEffects.semitones")}
          step={0.5}
          decimals={1}
          min={-LARGEST_SHIFT_SEMITONES}
          max={LARGEST_SHIFT_SEMITONES}
          value={effect.semitones}
          onCommit={(semitones) => change({ kind: "pitchShift", semitones })}
        />
      {:else if effect.kind === "equalizer"}
        <NumberField
          label={t("soundEffects.lowCut")}
          unit="Hz"
          step={10}
          min={0}
          max={HIGHEST_FREQUENCY_HERTZ}
          value={effect.lowCutHertz ?? 0}
          onCommit={(lowCutHertz) => change({ kind: "equalizer", lowCutHertz })}
        />
        <NumberField
          label={t("soundEffects.lowGain")}
          unit="dB"
          step={0.5}
          decimals={1}
          min={-LARGEST_GAIN_DECIBELS}
          max={LARGEST_GAIN_DECIBELS}
          value={effect.lowGainDecibels}
          onCommit={(lowGainDecibels) => change({ kind: "equalizer", lowGainDecibels })}
        />
        <NumberField
          label={t("soundEffects.lowFrequency")}
          unit="Hz"
          step={10}
          min={LOWEST_FREQUENCY_HERTZ}
          max={HIGHEST_FREQUENCY_HERTZ}
          value={effect.lowFrequencyHertz}
          onCommit={(lowFrequencyHertz) => change({ kind: "equalizer", lowFrequencyHertz })}
        />
        <NumberField
          label={t("soundEffects.midGain")}
          unit="dB"
          step={0.5}
          decimals={1}
          min={-LARGEST_GAIN_DECIBELS}
          max={LARGEST_GAIN_DECIBELS}
          value={effect.midGainDecibels}
          onCommit={(midGainDecibels) => change({ kind: "equalizer", midGainDecibels })}
        />
        <NumberField
          label={t("soundEffects.midFrequency")}
          unit="Hz"
          step={50}
          min={LOWEST_FREQUENCY_HERTZ}
          max={HIGHEST_FREQUENCY_HERTZ}
          value={effect.midFrequencyHertz}
          onCommit={(midFrequencyHertz) => change({ kind: "equalizer", midFrequencyHertz })}
        />
        <NumberField
          label={t("soundEffects.highGain")}
          unit="dB"
          step={0.5}
          decimals={1}
          min={-LARGEST_GAIN_DECIBELS}
          max={LARGEST_GAIN_DECIBELS}
          value={effect.highGainDecibels}
          onCommit={(highGainDecibels) => change({ kind: "equalizer", highGainDecibels })}
        />
        <NumberField
          label={t("soundEffects.highFrequency")}
          unit="Hz"
          step={100}
          min={LOWEST_FREQUENCY_HERTZ}
          max={HIGHEST_FREQUENCY_HERTZ}
          value={effect.highFrequencyHertz}
          onCommit={(highFrequencyHertz) => change({ kind: "equalizer", highFrequencyHertz })}
        />
        <NumberField
          label={t("soundEffects.highCut")}
          unit="Hz"
          step={100}
          min={0}
          max={HIGHEST_FREQUENCY_HERTZ}
          value={effect.highCutHertz ?? 0}
          onCommit={(highCutHertz) => change({ kind: "equalizer", highCutHertz })}
        />
        <p class="hint">{t("soundEffects.cutHint")}</p>
      {:else if effect.kind === "echo"}
        <NumberField
          label={t("soundEffects.delay")}
          unit="s"
          step={0.05}
          decimals={3}
          min={SHORTEST_ECHO_SECONDS}
          max={LONGEST_ECHO_SECONDS}
          value={effect.delaySeconds}
          onCommit={(delaySeconds) => change({ kind: "echo", delaySeconds })}
        />
        <NumberField
          label={t("soundEffects.feedback")}
          unit="%"
          min={0}
          max={LARGEST_FEEDBACK_PERCENT}
          value={effect.feedback * 100}
          onCommit={(percent) => change({ kind: "echo", feedback: percent / 100 })}
        />
        <NumberField
          label={t("soundEffects.echoVolume")}
          unit="%"
          min={0}
          max={100}
          value={effect.volume * 100}
          onCommit={(percent) => change({ kind: "echo", volume: percent / 100 })}
        />
      {:else if effect.kind === "reverb"}
        <NumberField
          label={t("soundEffects.roomSize")}
          unit="%"
          min={0}
          max={100}
          value={effect.roomSize * 100}
          onCommit={(percent) => change({ kind: "reverb", roomSize: percent / 100 })}
        />
        <NumberField
          label={t("soundEffects.damping")}
          unit="%"
          min={0}
          max={100}
          value={effect.damping * 100}
          onCommit={(percent) => change({ kind: "reverb", damping: percent / 100 })}
        />
        <NumberField
          label={t("soundEffects.mix")}
          unit="%"
          min={0}
          max={100}
          value={effect.mix * 100}
          onCommit={(percent) => change({ kind: "reverb", mix: percent / 100 })}
        />
      {/if}
    </div>
  {/each}

  {#if kindsToAdd.length > 0}
    <label class="row">
      <span>{t("soundEffects.add")}</span>
      <select value={NO_CHOICE} onchange={(event) => addEffect(event.currentTarget)}>
        <option value={NO_CHOICE}>{t("soundEffects.addChoose")}</option>
        {#each kindsToAdd as entry (entry.kind)}
          <option value={entry.kind}>{t(entry.label)}</option>
        {/each}
      </select>
    </label>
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
  h3 {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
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
    min-width: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    padding: 0 6px;
    font: inherit;
  }
  .effect {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
  }
  .effect.off > :not(.effect-head) {
    opacity: 0.5;
  }
  .effect-head {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }
  .effect-name {
    flex: 1;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
</style>

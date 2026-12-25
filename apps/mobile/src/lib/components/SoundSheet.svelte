<!--
  A clip's sound (phase 9m, decision record 0142): its volume at the playhead
  and the volume's keyframes (phase 9r, decision record 0144),
  its fades, a voice preset, its effects (turned off or removed), *Even out the
  loudness*, its silences cut out (not an overlay's) and its beats marked (phase
  9q, decision record 0143), and for a video on the main track *Extract the
  sound*. Every change is one undo step, sent for the clip and the project the
  sheet was opened on (`clipSettings.svelte.ts`). A slider's value is sent when
  the finger lifts.
-->
<script lang="ts">
  import type { SoundEffectKind, VoicePresetChoice } from "$desktop/api/types";

  import BottomSheet from "./BottomSheet.svelte";
  import Icon from "./Icon.svelte";
  import KeyframeBar from "./KeyframeBar.svelte";
  import Slider from "./Slider.svelte";
  import {
    VOICE_PRESETS,
    canExtractSound,
    fadeSliderMaximumSeconds,
    secondsOf,
    volumePercentAt,
    volumeSliderMaximum,
  } from "../editing/soundAndSpeed";
  import { overlayOf } from "../editing/overlayLanes";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { formatNumber, translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { SOUND_VALUES } from "../state/keyframeTool.svelte";
  import { SHORTEST_SILENCE_CHOICES } from "../state/soundAnalyses.svelte";

  const tool = editorSession.settings;
  const analyses = tool.analyses;
  const TICKS_PER_SECOND = 705_600_000;

  const VOICE_LABELS: Record<VoicePresetChoice, MobileMessageKey> = {
    deeper: "sound.voice.deeper",
    higher: "sound.voice.higher",
    robot: "sound.voice.robot",
    telephone: "sound.voice.telephone",
    radio: "sound.voice.radio",
  };
  const EFFECT_LABELS: Record<SoundEffectKind, MobileMessageKey> = {
    equalizer: "sound.effect.equalizer",
    echo: "sound.effect.echo",
    reverb: "sound.effect.reverb",
    pitchShift: "sound.effect.pitchShift",
  };

  const clip = $derived(tool.clip);
  const view = $derived(editorSession.view);

  const volume = $derived(clip ? volumePercentAt(clip, editorSession.playheadTicks) : 100);
  const fadeMaximum = $derived(clip ? fadeSliderMaximumSeconds(clip) : 1);
  const fades = $derived<Array<{ edge: "in" | "out"; label: MobileMessageKey; ticks: number }>>(
    clip
      ? [
          { edge: "in", label: "sound.fadeIn", ticks: clip.soundFades.fadeInTicks },
          { edge: "out", label: "sound.fadeOut", ticks: clip.soundFades.fadeOutTicks },
        ]
      : [],
  );

  const silenceCuts = $derived(analyses.cuts);
  const beatsSummary = $derived.by((): string | null => {
    const beats = clip?.beats;
    if (!clip || !beats) {
      return null;
    }
    const count = beats.beatTicks.length;
    if (clip.speedCurve) {
      return translateDesktopText("beats.summaryAlongCurve", { count });
    }
    return beats.tempoBpm === null
      ? translateDesktopText("beats.summaryWithoutTempo", { count })
      : translateDesktopText("beats.summary", { count, tempo: Math.round(beats.tempoBpm) });
  });

  function percentOf(fraction: number): number {
    return Math.round(Math.min(1, Math.max(0, fraction)) * 100);
  }
</script>

<BottomSheet title={translate("sound.title")} onClose={() => tool.close()}>
  {#if clip}
    <div class="settings">
      <Slider
        label={translate("sound.volume")}
        value={volume}
        minimum={0}
        maximum={volumeSliderMaximum(volume)}
        step={5}
        format={(value) => translate("sound.volumeValue", { value })}
        onCommit={(value) => void tool.setVolume(value)}
      />
      <div class="keyed">
        <span class="hint">{translate("keyframes.volumeHint")}</span>
        <KeyframeBar target={{ clip, values: SOUND_VALUES }} label={translate("keyframes.ofVolume")} />
        {#if editorSession.keyframes.placeOf({ clip, values: SOUND_VALUES }).stretchStart !== null}
          {@const target = { clip, values: SOUND_VALUES }}
          <button class="curve" type="button" onclick={() => editorSession.keyframes.openCurve(target)}>
            {translate("keyframes.curve")}
          </button>
        {/if}
      </div>

      {#each fades as fade (fade.edge)}
        <Slider
          label={translate(fade.label)}
          value={Math.min(secondsOf(fade.ticks), fadeMaximum)}
          minimum={0}
          maximum={fadeMaximum}
          step={0.1}
          format={(value) => translate("sound.seconds", { value: formatNumber(value, 1) })}
          onCommit={(value) => void tool.setFade(fade.edge, value)}
        />
      {/each}

      <div class="setting">
        <span class="label">{translate("sound.voice")}</span>
        <div class="choices" role="group" aria-label={translate("sound.voice")}>
          <button type="button" class:chosen={clip.soundEffects.length === 0} onclick={() => void tool.applyVoicePreset(null)}>
            {translate("sound.voice.none")}
          </button>
          {#each VOICE_PRESETS as preset (preset)}
            <button type="button" onclick={() => void tool.applyVoicePreset(preset)}>{translate(VOICE_LABELS[preset])}</button>
          {/each}
        </div>
      </div>

      {#if clip.soundEffects.length > 0}
        <div class="setting">
          <span class="label">{translate("sound.effects")}</span>
          <ul class="effects">
            {#each clip.soundEffects as effect (effect.effectId)}
              {@const name = translate(EFFECT_LABELS[effect.kind])}
              <li>
                <span class="effect-name">{name}</span>
                <label class="switch">
                  <span>{translate("sound.effectOn")}</span>
                  <input
                    type="checkbox"
                    role="switch"
                    checked={effect.isEnabled}
                    onchange={(event) => void tool.setEffectEnabled(effect.effectId, event.currentTarget.checked)}
                  />
                </label>
                <button
                  class="icon-button"
                  type="button"
                  aria-label={translate("sound.removeEffect", { name })}
                  onclick={() => void tool.removeEffect(effect.effectId)}
                >
                  <Icon name="trash" size={20} />
                </button>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      <div class="setting">
        {#if tool.loudness.phase === "measuring"}
          <span class="label">
            {translate("sound.listening", { percent: Math.round(tool.loudness.fraction * 100) })}
          </span>
          <progress max="1" value={tool.loudness.fraction}></progress>
          <button class="secondary" type="button" onclick={() => void tool.stopLoudness()}>{translate("sound.stop")}</button>
        {:else}
          <button class="secondary" type="button" onclick={() => void tool.evenOutLoudness()}>
            {translate("sound.loudness")}
          </button>
          <span class="hint">{translate("sound.loudnessHint")}</span>
        {/if}
      </div>

      <!-- An overlay plays over the main video: cutting its silences would take the main video's subtitles with them. -->
      {#if view && !overlayOf(view, clip.id)}
        <div class="setting">
          <span class="label">{translate("sound.silences")}</span>
          <div class="choices" role="radiogroup" aria-label={translate("sound.shortestSilence")}>
            {#each SHORTEST_SILENCE_CHOICES as seconds (seconds)}
              <button
                type="button"
                role="radio"
                aria-checked={analyses.shortestSilenceSeconds === seconds}
                class:chosen={analyses.shortestSilenceSeconds === seconds}
                disabled={analyses.silences.phase === "searching"}
                onclick={() => void analyses.setShortestSilence(seconds)}
              >
                {translate("sound.silenceLongerThan", { seconds: formatNumber(seconds, 1) })}
              </button>
            {/each}
          </div>
          {#if analyses.silences.phase === "searching"}
            <span class="label">
              {translateDesktopText("silences.searching", { percent: percentOf(analyses.silences.fraction) })}
            </span>
            <progress max="1" value={analyses.silences.fraction}></progress>
          {:else if analyses.silences.phase === "found" && analyses.silences.plan.wholeClipIsSilent}
            <span class="hint" role="status">{translate("sound.wholeClipSilent")}</span>
          {:else if analyses.silences.phase === "found" && silenceCuts === null}
            <span class="hint" role="status">{translate("sound.noSilence")}</span>
          {:else if analyses.silences.phase === "found" && silenceCuts !== null}
            <button class="secondary" type="button" onclick={() => void analyses.cutSilences()}>
              {translate(silenceCuts.length === 1 ? "sound.cutSilence" : "sound.cutSilences", {
                count: silenceCuts.length,
                seconds: formatNumber(analyses.silences.plan.removedTicks / TICKS_PER_SECOND, 1),
              })}
            </button>
          {:else}
            <button class="secondary" type="button" onclick={() => void analyses.findSilences()}>
              {translate("sound.findSilences")}
            </button>
            <span class="hint">{translate("sound.silencesHint")}</span>
          {/if}
        </div>
      {/if}

      <div class="setting">
        <span class="label">{translateDesktopText("beats.section")}</span>
        {#if analyses.beats.phase === "detecting"}
          <span class="label">
            {translateDesktopText("beats.detecting", { percent: percentOf(analyses.beats.fraction) })}
          </span>
          <progress max="1" value={analyses.beats.fraction}></progress>
          <button class="secondary" type="button" onclick={() => void analyses.stopBeats()}>{translate("sound.stop")}</button>
        {:else}
          {#if beatsSummary}
            <span class="hint" role="status">{beatsSummary}</span>
          {/if}
          <button class="secondary" type="button" onclick={() => void analyses.detectBeats()}>
            {translateDesktopText(clip.beats ? "beats.detectAgain" : "beats.detect")}
          </button>
          {#if clip.beats}
            <button class="secondary" type="button" onclick={() => void analyses.forgetBeats()}>
              {translateDesktopText("beats.remove")}
            </button>
          {:else}
            <span class="hint">{translate("sound.beatsHint")}</span>
          {/if}
        {/if}
      </div>

      {#if view && canExtractSound(view, clip)}
        <div class="setting">
          <button class="secondary" type="button" onclick={() => void tool.extractSound()}>
            <Icon name="music" size={18} />
            {translate("sound.extract")}
          </button>
          <span class="hint">{translate("sound.extractHint")}</span>
        </div>
      {/if}
    </div>
  {/if}
</BottomSheet>

<style>
  .settings {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .setting {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .label {
    display: flex;
    justify-content: space-between;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .keyed {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .keyed .hint {
    flex: 1 1 auto;
  }

  .curve {
    min-height: var(--touch-target-small);
    padding: 0 12px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  .hint {
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  progress {
    width: 100%;
    min-height: var(--touch-target-small);
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .choices button {
    flex: 1 1 28%;
    min-height: var(--touch-target-small);
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  .choices button.chosen {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
    font-weight: var(--font-weight-semibold);
  }

  .effects {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .effects li {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .effect-name {
    flex: 1 1 auto;
  }

  .switch {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: var(--touch-target);
  }

  .icon-button {
    display: flex;
    align-items: center;
    justify-content: center;
    min-width: var(--touch-target);
    min-height: var(--touch-target);
    border: none;
    background: none;
    color: var(--color-danger);
  }

  .secondary {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: var(--touch-target-small);
    padding: 0 16px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }
</style>

<!--
  A clip's speed (phase 9m, decision record 0142): a few speeds as buttons and
  a slider for the others, ready-made speed curves, playing backwards, and
  whether voices keep their pitch. A clip of the main track keeps the track
  closed up: the clips after it follow its end; a sound on a sound lane leaves
  the next sounds where they are. Every change is one undo step, sent for the
  clip and the project the sheet was opened on (`clipSettings.svelte.ts`).
-->
<script lang="ts">
  import type { SpeedPreset } from "$desktop/api/types";

  import BottomSheet from "./BottomSheet.svelte";
  import Slider from "./Slider.svelte";
  import {
    SPEED_CHOICES,
    SPEED_PRESETS,
    isOnMainTrack,
    sliderPositionOfSpeed,
    speedAtSliderPosition,
  } from "../editing/soundAndSpeed";
  import { overlayOf } from "../editing/overlayLanes";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { formatNumber, translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.settings;

  const CURVE_LABELS: Record<SpeedPreset, MobileMessageKey> = {
    montage: "speed.curve.montage",
    hero: "speed.curve.hero",
    bullet: "speed.curve.bullet",
    flashIn: "speed.curve.flashIn",
    flashOut: "speed.curve.flashOut",
  };
  /** The slider's steps between the slowest and the fastest speed. */
  const SLIDER_STEPS = 200;

  const clip = $derived(tool.clip);
  const view = $derived(editorSession.view);
  const followsCurve = $derived(clip?.speedCurve != null);
  /** The slider's position while a finger moves it, for the speed shown above. */
  let movingPosition = $state<number | null>(null);

  const sliderPosition = $derived(sliderPositionOfSpeed(clip && !followsCurve ? clip.speed : 1));
  const speedShown = $derived(movingPosition === null ? (clip?.speed ?? 1) : speedAtSliderPosition(movingPosition));

  function speedText(speed: number): string {
    return translate("speed.value", { value: formatNumber(speed, 2) });
  }
</script>

<BottomSheet title={translate("speed.title")} onClose={() => tool.close()}>
  {#if clip}
    <div class="settings">
      <div class="setting">
        <span class="label">
          {translate("speed.title")}
          <span class="value">
            {followsCurve && movingPosition === null ? translate("speed.followsCurve") : speedText(speedShown)}
          </span>
        </span>
        <div class="choices" role="radiogroup" aria-label={translate("speed.title")}>
          {#each SPEED_CHOICES as speed (speed)}
            {@const isChosen = !followsCurve && Math.abs(clip.speed - speed) < 0.001}
            <button
              type="button"
              role="radio"
              aria-checked={isChosen}
              class:chosen={isChosen}
              onclick={() => void tool.setSpeed(speed)}
            >
              {speedText(speed)}
            </button>
          {/each}
        </div>
        <Slider
          label={translate("speed.other")}
          value={Math.round(sliderPosition * SLIDER_STEPS)}
          minimum={0}
          maximum={SLIDER_STEPS}
          step={1}
          isBare
          format={(steps) => speedText(speedAtSliderPosition(steps / SLIDER_STEPS))}
          onMove={(steps) => (movingPosition = steps === null ? null : steps / SLIDER_STEPS)}
          onCommit={(steps) => void tool.setSpeed(speedAtSliderPosition(steps / SLIDER_STEPS))}
        />
        <span class="hint">
          {#if view && isOnMainTrack(view, clip)}
            {translate("speed.laterClipsFollow")}
          {:else if view && overlayOf(view, clip.id)}
            {translate("overlay.videoStays")}
          {:else}
            {translate("speed.laterSoundsStay")}
          {/if}
        </span>
      </div>

      <div class="setting">
        <span class="label">{translate("speed.curves")}</span>
        <div class="choices curves" role="group" aria-label={translate("speed.curves")}>
          <button type="button" class:chosen={!followsCurve} onclick={() => void tool.setSpeedCurve(null)}>
            {translate("speed.curve.none")}
          </button>
          {#each SPEED_PRESETS as preset (preset)}
            <button type="button" onclick={() => void tool.setSpeedCurve(preset)}>{translate(CURVE_LABELS[preset])}</button>
          {/each}
        </div>
      </div>

      <label class="switch">
        <span>{translate("speed.backwards")}</span>
        <input
          type="checkbox"
          role="switch"
          checked={clip.direction !== "forward"}
          onchange={(event) => void tool.setBackwards(event.currentTarget.checked)}
        />
      </label>

      {#if clip.hasSound}
        <label class="switch">
          <span>{translate("speed.keepsPitch")}</span>
          <input
            type="checkbox"
            role="switch"
            checked={clip.keepsPitch}
            onchange={(event) => void tool.setKeepsPitch(event.currentTarget.checked)}
          />
        </label>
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

  .value {
    color: var(--color-text);
    font-variant-numeric: tabular-nums;
  }

  .hint {
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .choices button {
    flex: 1 1 15%;
    min-height: var(--touch-target-small);
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  .choices.curves {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
  }

  .choices button.chosen {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
    font-weight: var(--font-weight-semibold);
  }

  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: var(--touch-target);
  }
</style>

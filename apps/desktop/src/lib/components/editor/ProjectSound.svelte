<!--
  The project inspector's Sound section (docs/ux.md, "Sound"): mute or unmute
  every track with sound at once (one undo step), and bring every clip with
  sound to a loudness target (measured in the background, then one undo step).
-->
<script lang="ts">
  import { onDestroy, untrack } from "svelte";

  import type { ProjectView } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { muteAllStateOf } from "../../sound/muteAll";
  import { editor } from "../../state/editor.svelte";
  import { LOUDNESS_TARGET_RANGE, type LoudnessScope, loudness } from "../../state/loudness.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    view: ProjectView;
  }

  let { view }: Props = $props();

  const scope: LoudnessScope = { kind: "allClips" };
  // The inspector panel keys this section by the project's opening: its
  // requests go to that project only.
  const openingIdentity = untrack(() => view.openingIdentity);

  const muteAll = $derived(muteAllStateOf(view.tracks));
  const isMeasuring = $derived(loudness.isMeasuring(scope));

  onDestroy(() => {
    if (loudness.isMeasuring(scope)) {
      loudness.stop();
    }
  });
</script>

<section class="section">
  <h3>{t("inspector.sound")}</h3>
  <Button
    disabled={!muteAll.hasSound}
    aria-pressed={muteAll.isAllMuted}
    onclick={() => void editor.edit({ type: "setAllTracksMuted", isMuted: !muteAll.isAllMuted }, openingIdentity)}
  >
    <Icon name={muteAll.isAllMuted ? "volumeOff" : "volume"} size={14} />
    {muteAll.isAllMuted ? t("sound.unmuteAll") : t("sound.muteAll")}
  </Button>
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
  {#if isMeasuring}
    <div class="progress-row">
      <p class="status">{t("loudness.normalizing", { percent: loudness.percentDone })}</p>
      <Button variant="ghost" onclick={() => loudness.stop()}>{t("loudness.stop")}</Button>
    </div>
    <progress max="100" value={loudness.percentDone}></progress>
  {:else}
    <Button
      disabled={!muteAll.hasSound || loudness.scope !== null}
      title={t("loudness.normalizeAllHint")}
      onclick={() => void loudness.normalize(scope, loudness.targetLufs, openingIdentity)}
    >
      <Icon name="volume" size={14} />{t("loudness.normalizeAll")}
    </Button>
  {/if}
  <p class="hint">{t("loudness.targetHint")}</p>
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

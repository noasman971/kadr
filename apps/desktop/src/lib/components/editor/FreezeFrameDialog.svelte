<!--
  Freeze frame (docs/ux.md, "Cut and arrange"): holds the picture a video clip
  shows at the playhead for the length chosen here. The rest of the clip, the
  clips after it on its track and the subtitles move later (decision record
  0097), as one undo step.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipView } from "../../api/types";
  import { quoted, t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { TICKS_PER_SECOND, formatTimecode, snapToFrame } from "../../time/ticks";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Icon from "../../ui/Icon.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
    onClose: () => void;
  }

  let { clip, onClose }: Props = $props();

  /** Like CapCut's: three seconds, changed here or by trimming the freeze frame later. */
  const DEFAULT_DURATION_IN_SECONDS = 3;

  // The clip, its project and the moment held are the ones the dialog opened
  // on: Claude may open another project meanwhile (see ClipInspector).
  const clipId = untrack(() => clip.id);
  const clipName = untrack(() => clip.name);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);
  const timeTicks = untrack(() =>
    Math.min(
      clip.startTicks + clip.durationTicks,
      Math.max(clip.startTicks, snapToFrame(editor.playheadTicks, editor.frameRate)),
    ),
  );
  let durationInSeconds = $state(DEFAULT_DURATION_IN_SECONDS);

  $effect(() => editor.onProjectLeft(onClose));

  function freeze(): void {
    onClose();
    if (editor.clipOfOpening(openingIdentity, clipId)) {
      void editor.freezeFrame(clipId, timeTicks, Math.round(durationInSeconds * TICKS_PER_SECOND), openingIdentity);
    }
  }
</script>

<Dialog title={t("freezeFrame.title")} widthInPixels={440} {onClose}>
  <div class="body">
    <p class="explanation">
      {t("freezeFrame.explanation", { time: formatTimecode(timeTicks, editor.frameRate), name: quoted(clipName) })}
    </p>
    <NumberField
      label={t("freezeFrame.duration")}
      unit="s"
      step={0.5}
      decimals={2}
      min={0.1}
      max={600}
      value={durationInSeconds}
      onCommit={(seconds) => (durationInSeconds = seconds)}
    />
  </div>

  {#snippet footer()}
    <span class="spacer"></span>
    <Button onclick={onClose}>{t("common.cancel")}</Button>
    <Button variant="primary" onclick={freeze}><Icon name="snowflake" />{t("freezeFrame.confirm")}</Button>
  {/snippet}
</Dialog>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .explanation {
    margin: 0;
    color: var(--color-text-secondary);
  }
  .spacer {
    flex: 1 1 auto;
  }
</style>

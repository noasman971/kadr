<!--
  The chroma key's eyedropper over the preview (docs/ux.md, "Key out a green
  screen"): while `keyColorPicker` is on, a click on the clip's picture picks
  its key colour there. The point is turned into the clip's source pixels
  through the clip's mapping (`blur/sourceMapping.ts`), like the blur boxes, so
  the colour read is the clip's own, whatever is drawn over or under it.
-->
<script lang="ts">
  import { backend } from "../../api/backend";
  import type { ClipOverlay, ProjectView } from "../../api/types";
  import { applyMatrix, invertMatrix, sourceToDisplayMatrix } from "../../blur/sourceMapping";
  import { t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { keyColorPicker } from "../../state/keyColorPicker.svelte";
  import { playback } from "../../state/playback.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import { pointerOffsetX, pointerOffsetY } from "../../ui/pointer";

  interface Props {
    view: ProjectView;
    /** Displayed size of the picture, in CSS pixels. */
    displayWidth: number;
    displayHeight: number;
  }

  let { view, displayWidth, displayHeight }: Props = $props();

  let surface: HTMLDivElement | undefined = $state();
  let overlay = $state<ClipOverlay | null>(null);
  let missedPicture = $state(false);

  // Where the clip's picture is under the playhead. Picking pauses playback:
  // the colour must be read on the frame the user sees.
  $effect(() => {
    const clipId = keyColorPicker.clipId;
    const timeTicks = editor.playheadTicks;
    const revision = view.revision;
    overlay = null;
    missedPicture = false;
    if (clipId === null) {
      return;
    }
    if (playback.isPlaying) {
      playback.pause();
    }
    let isCurrent = true;
    void backend
      .getClipOverlay(clipId, timeTicks)
      .then((fetched) => {
        if (isCurrent && revision === view.revision) {
          overlay = fetched;
        }
      })
      .catch(() => {
        // The clip is gone (undone, deleted).
        if (isCurrent) {
          keyColorPicker.cancel();
        }
      });
    return () => {
      isCurrent = false;
    };
  });

  // Selecting another clip (the inspector then shows its settings) ends the
  // pick: the click would otherwise set the key of a clip no longer shown.
  $effect(() => {
    const clipId = keyColorPicker.clipId;
    if (clipId !== null && !editor.selectedClipIds.includes(clipId)) {
      keyColorPicker.cancel();
    }
  });

  const displayScale = $derived(view.settings.canvasWidth > 0 ? displayWidth / view.settings.canvasWidth : 0);
  const inverseMatrix = $derived(overlay ? invertMatrix(sourceToDisplayMatrix(overlay.sourceToCanvas, displayScale)) : null);

  function handlePointerDown(event: PointerEvent): void {
    if (event.button !== 0 || !surface || !overlay || !inverseMatrix) {
      return;
    }
    event.preventDefault();
    const point = applyMatrix(inverseMatrix, {
      x: pointerOffsetX(event.clientX, surface),
      y: pointerOffsetY(event.clientY, surface),
    });
    const [left, top, right, bottom] = overlay.visibleSource;
    if (point.x < left || point.x > right || point.y < top || point.y > bottom) {
      missedPicture = true;
      return;
    }
    void keyColorPicker.pick(point.x, point.y, editor.playheadTicks);
  }
</script>

{#if keyColorPicker.isActive}
  <div
    bind:this={surface}
    class="surface"
    style:width="{displayWidth}px"
    style:height="{displayHeight}px"
    role="presentation"
    onpointerdown={handlePointerDown}
  ></div>
  <div class="tool-bar" role="toolbar" aria-label={t("chromaKey.pickerName")}>
    <Icon name="pipette" size={16} />
    <span class="message">
      {#if overlay === null}
        {t("chromaKey.playheadOutside")}
      {:else if missedPicture}
        {t("chromaKey.missedPicture")}
      {:else}
        {t("chromaKey.pickHint")}
      {/if}
    </span>
    <Button variant="ghost" title="{t('blur.cancel')} (Esc)" onclick={() => keyColorPicker.cancel()}>{t("blur.cancel")}</Button>
  </div>
{/if}

<style>
  .surface {
    position: absolute;
    inset: 0;
    cursor: crosshair;
    touch-action: none;
  }
  .tool-bar {
    position: absolute;
    top: var(--space-2);
    left: 50%;
    transform: translateX(-50%);
    max-width: calc(100% - 2 * var(--space-2));
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-2) var(--space-1) var(--space-3);
    border-radius: var(--radius-lg);
    background: var(--color-bg-raised);
    box-shadow: var(--shadow-popover);
    color: var(--color-text);
    font-size: var(--font-size-sm);
    white-space: nowrap;
  }
  .message {
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>

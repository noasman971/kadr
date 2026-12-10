<!--
  Replace media (docs/ux.md, "Cut and arrange"): the clip keeps its place and
  settings and shows another file of the library from its beginning (decision
  record 0096). Lists the files that fit the clip: pictures for a picture clip,
  sound for a sound clip. One click is one undo step.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipView, MediaView } from "../../api/types";
  import { quoted, t } from "../../i18n/i18n.svelte";
  import { replacementMediaFor } from "../../timeline/replaceMedia";
  import { editor } from "../../state/editor.svelte";
  import { formatShortDuration } from "../../time/ticks";
  import Dialog from "../../ui/Dialog.svelte";
  import Icon from "../../ui/Icon.svelte";
  import type { IconName } from "../../ui/icons";

  interface Props {
    clip: ClipView;
    onClose: () => void;
  }

  let { clip, onClose }: Props = $props();

  const MEDIA_ICONS: Record<MediaView["kind"], IconName> = { video: "film", audio: "music", image: "image" };

  // The clip and its project are the ones the dialog opened on (see
  // ClipInspector); closing clears the parent's state its prop reads.
  const opened = untrack(() => clip);
  const clipId = opened.id;
  const clipName = opened.name;
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  const choices = $derived(editor.view ? replacementMediaFor(opened, editor.view.media) : []);

  $effect(() => editor.onProjectLeft(onClose));

  function replaceWith(media: MediaView): void {
    onClose();
    if (editor.clipOfOpening(openingIdentity, clipId)) {
      void editor.edit({ type: "replaceClipMedia", clipId, mediaId: media.id }, openingIdentity);
    }
  }
</script>

<Dialog title={t("replaceMedia.title", { name: quoted(clipName) })} widthInPixels={520} {onClose}>
  <div class="body">
    <p class="explanation">{t("replaceMedia.explanation")}</p>
    {#if choices.length === 0}
      <p class="explanation">{t("replaceMedia.none")}</p>
    {:else}
      <ul class="choices">
        {#each choices as media (media.id)}
          <li>
            <button type="button" onclick={() => replaceWith(media)}>
              <Icon name={MEDIA_ICONS[media.kind]} size={16} />
              <span class="name" title={media.filePath}>{media.name}</span>
              {#if media.durationTicks !== null}
                <span class="duration">{formatShortDuration(media.durationTicks)}</span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    <p class="hint">{t("replaceMedia.dragHint")}</p>
  </div>
</Dialog>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .explanation,
  .hint {
    margin: 0;
    color: var(--color-text-secondary);
  }
  .hint {
    font-size: var(--font-size-sm);
  }
  .choices {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 320px;
    overflow-y: auto;
  }
  button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 34px;
    padding: 0 var(--space-3);
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--color-text);
    text-align: left;
    cursor: pointer;
  }
  button:hover,
  button:focus-visible {
    background: var(--color-bg-hover);
    border-color: var(--color-border-strong);
    outline: none;
  }
  .name {
    flex: 1 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .duration {
    flex: none;
    color: var(--color-text-secondary);
    font-variant-numeric: tabular-nums;
  }
</style>

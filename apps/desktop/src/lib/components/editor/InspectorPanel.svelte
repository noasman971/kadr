<!--
  The inspector (docs/ux.md, "Adjust a clip"). With nothing selected it shows the
  project; clip settings arrive with the inspector step of phase 6.
-->
<script lang="ts">
  import type { ProjectView } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import ClipInspector from "./ClipInspector.svelte";
  import ProjectFormatInspector from "./ProjectFormatInspector.svelte";
  import ProjectSound from "./ProjectSound.svelte";
  import ProjectTransitions from "./ProjectTransitions.svelte";
  import SubtitleInspector from "./SubtitleInspector.svelte";

  interface Props {
    view: ProjectView;
  }

  let { view }: Props = $props();

  const hasVideoClips = $derived(
    view.tracks.some((track) => track.kind === "video" && track.clips.some((clip) => clip.transitions.canHaveTransitions)),
  );
  const selectedClip = $derived(
    editor.selectedClipIds.length === 1
      ? view.tracks.flatMap((track) => track.clips).find((clip) => clip.id === editor.selectedClipIds[0])
      : undefined,
  );
</script>

<aside class="inspector" aria-label={t("inspector.title")}>
  <div class="header">
    <span class="title">{selectedClip ? t("inspector.clip") : t("inspector.project")}</span>
  </div>
  <div class="body">
    {#if selectedClip}
      {#key selectedClip.id}
        {#if selectedClip.kind === "subtitle"}
          <SubtitleInspector clip={selectedClip} />
        {:else}
          <ClipInspector clip={selectedClip} />
        {/if}
      {/key}
    {:else}
    {#if editor.selectedClipIds.length > 1}
      <section class="section"><p class="hint">{t("inspector.severalClips", { count: editor.selectedClipIds.length })}</p></section>
    {/if}
    {#key view.openingIdentity}
      <ProjectFormatInspector {view} />
    {/key}
    {#if hasVideoClips}
      <ProjectTransitions {view} />
    {/if}
    {#key view.openingIdentity}
      <ProjectSound {view} />
    {/key}
    {/if}
  </div>
</aside>

<style>
  .inspector {
    grid-area: inspector;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    background: var(--color-bg-panel);
  }
  .header {
    display: flex;
    align-items: center;
    height: var(--panel-header-height);
    padding: 0 var(--space-3);
    border-bottom: 1px solid var(--color-border);
    flex: none;
  }
  .title {
    font-weight: var(--font-weight-semibold);
  }
  .body {
    flex: 1;
    overflow: auto;
  }
  .section {
    padding: var(--space-3);
    border-bottom: 1px solid var(--color-border);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
</style>

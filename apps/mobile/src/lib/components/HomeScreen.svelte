<!--
  The home screen (decision records 0047 and 0147): a new project, one tap from
  the phone's photo picker, then the saved projects as large covers, the last
  saved first, each opened with a tap and renamed or deleted from its *More*
  button (decision record 0144). The videos already in the app's folder
  (decision record 0048) and the measurements are behind the header's *More*.
-->
<script lang="ts">
  import { onMount } from "svelte";

  import BottomSheet from "./BottomSheet.svelte";
  import Icon from "./Icon.svelte";
  import ProjectCover from "./ProjectCover.svelte";
  import ProjectSheet from "./ProjectSheet.svelte";
  import type { ProjectSummary } from "../api/editorBackend";
  import { savedWhen } from "../editing/savedWhen";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { keyboardSpace } from "../state/keyboardSpace.svelte";

  interface Props {
    /** Opens the measurement screen (the phase 9 trial's harness). */
    onMeasure: () => void;
  }

  let { onMeasure }: Props = $props();

  let isMoreOpen = $state(false);
  /** The project whose name and deletion the sheet shows. */
  let changedProject = $state<ProjectSummary | null>(null);

  const now = Date.now();

  onMount(() => {
    void editorSession.loadHome();
  });

  function startNewProject(): void {
    if (editorSession.facts.canPickVideos) {
      void editorSession.pickAndCreateProject();
    } else {
      isMoreOpen = true;
    }
  }

  async function startFrom(fileName: string): Promise<void> {
    isMoreOpen = false;
    await editorSession.createProject(fileName);
  }

  function openProjectSheet(project: ProjectSummary): void {
    editorSession.failure = null;
    changedProject = project;
  }

  function closeProjectSheet(): void {
    editorSession.failure = null;
    changedProject = null;
  }

  function megabytes(bytes: number): string {
    return (bytes / 1_000_000).toFixed(1);
  }
</script>

<main class="home" style:transform={keyboardSpace.slidBy > 0 ? `translateY(${keyboardSpace.slidBy}px)` : null}>
  <header>
    <h1>Kadr</h1>
    <button class="round" type="button" aria-label={translate("home.more")} onclick={() => (isMoreOpen = true)}>
      <Icon name="ellipsis" size={22} />
    </button>
  </header>

  <div class="scrolled">
    <button class="new-project" type="button" disabled={editorSession.isBusy} onclick={startNewProject}>
      <span class="plus"><Icon name="plus" size={26} /></span>
      <span class="words">
        <span class="action">{translate("home.newProject")}</span>
        <span class="hint">{editorSession.isBusy ? translate("home.working") : translate("home.newProjectHint")}</span>
      </span>
    </button>

    {#if editorSession.failure && changedProject === null}
      <p class="failure" role="alert">{editorSession.failure}</p>
    {/if}
    <!-- Which files leaving a project lost: said until something else is done. -->
    {#if editorSession.notice}
      <p class="notice" role="status">{editorSession.notice}</p>
    {/if}

    {#if editorSession.projects.length > 0}
      <h2>{translate("home.title")}</h2>
      <ul class="projects">
        {#each editorSession.projects as project (project.fileName)}
          <li>
            <button
              type="button"
              class="project"
              disabled={editorSession.isBusy}
              onclick={() => editorSession.openProject(project.fileName)}
            >
              <span class="tile"><ProjectCover {project} /></span>
              <span class="name">{project.name}</span>
              <span class="saved">{savedWhen(project.savedAtMilliseconds, now)}</span>
            </button>
            <button
              type="button"
              class="round more"
              aria-label={translate("project.more", { name: project.name })}
              disabled={editorSession.isBusy}
              onclick={() => openProjectSheet(project)}
            >
              <Icon name="ellipsis" size={20} />
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="empty">{translate("home.noProjects")}</p>
    {/if}
  </div>

  {#if isMoreOpen}
    <BottomSheet dims title={translate("home.appFolderVideos")} onClose={() => (isMoreOpen = false)}>
      <ul class="videos">
        {#each editorSession.mediaVideos as video (video.fileName)}
          <li>
            <button type="button" class="line" disabled={editorSession.isBusy} onclick={() => startFrom(video.fileName)}>
              <Icon name="film" size={20} />
              <span class="name">{video.fileName}</span>
              <span class="size">{megabytes(video.sizeInBytes)} MB</span>
            </button>
          </li>
        {:else}
          <li class="empty">{translate("home.noAppFolderVideos", { folder: editorSession.facts.mediaFolder })}</li>
        {/each}
      </ul>
      <button class="line measure" type="button" onclick={onMeasure}>
        <Icon name="gauge" size={20} />
        <span class="name">{translate("home.measure")}</span>
      </button>
    </BottomSheet>
  {/if}

  {#if changedProject}
    <ProjectSheet project={changedProject} onClose={closeProjectSheet} />
  {/if}
</main>

<style>
  .home {
    height: 100%;
    display: flex;
    flex-direction: column;
    padding-top: var(--safe-top);
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 10px 8px 6px 20px;
  }

  h1 {
    margin: 0;
    font-size: 28px;
    font-weight: 700;
    letter-spacing: -0.03em;
  }

  h2 {
    margin: 28px 0 12px;
    font-size: var(--font-size-title);
    font-weight: var(--font-weight-semibold);
  }

  .scrolled {
    flex: 1 1 auto;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 6px 20px calc(24px + var(--safe-bottom));
  }

  .round {
    display: grid;
    place-items: center;
    width: var(--touch-target-small);
    height: var(--touch-target-small);
    padding: 0;
    border: none;
    border-radius: 50%;
    background: none;
    color: var(--color-text-secondary);
  }

  .round:active,
  .line:active {
    background: var(--color-bg-active);
  }

  .new-project {
    display: flex;
    align-items: center;
    gap: 16px;
    width: 100%;
    padding: 18px;
    border: none;
    border-radius: 18px;
    background: var(--color-accent);
    color: var(--color-on-accent);
    text-align: start;
    transition: transform var(--duration-fast) var(--easing-standard);
  }

  .new-project:active,
  .project:active .tile {
    transform: scale(0.98);
  }

  .new-project:disabled {
    opacity: 0.6;
  }

  .plus {
    display: grid;
    place-items: center;
    width: 52px;
    height: 52px;
    border-radius: 14px;
    background: var(--color-on-accent);
    color: var(--color-accent);
  }

  .words {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .action {
    font-size: 19px;
    font-weight: var(--font-weight-semibold);
    letter-spacing: -0.01em;
  }

  .hint {
    font-size: var(--font-size-label);
    opacity: 0.65;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .projects {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 20px 14px;
  }

  .projects li {
    position: relative;
    min-width: 0;
  }

  .project {
    display: flex;
    flex-direction: column;
    width: 100%;
    padding: 0;
    border: none;
    background: none;
    text-align: start;
  }

  .tile {
    aspect-ratio: 4 / 5;
    margin-bottom: 9px;
    border-radius: 14px;
    overflow: hidden;
    transition: transform var(--duration-fast) var(--easing-standard);
  }

  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .project .name {
    max-width: calc(100% - 40px);
    font-size: 14px;
    font-weight: var(--font-weight-medium);
  }

  .saved {
    font-size: 12px;
    color: var(--color-text-muted);
  }

  .more {
    position: absolute;
    right: -8px;
    bottom: -5px;
  }

  .failure,
  .notice {
    margin: 16px 0 0;
  }

  .failure {
    color: var(--color-danger);
  }

  .notice {
    color: var(--color-text-secondary);
  }

  .empty {
    margin: 0;
    padding: 24px 0;
    color: var(--color-text-secondary);
  }

  .line {
    display: flex;
    align-items: center;
    gap: 14px;
    width: 100%;
    min-height: var(--touch-target);
    padding: 0;
    border: none;
    background: none;
    color: var(--color-text);
    text-align: start;
  }

  .line .name {
    flex: 1 1 auto;
  }

  .size {
    color: var(--color-text-muted);
    font-size: var(--font-size-label);
  }

  .measure {
    margin-top: 8px;
    border-top: 1px solid var(--color-border);
  }
</style>

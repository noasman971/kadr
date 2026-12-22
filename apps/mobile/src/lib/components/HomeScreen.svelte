<!--
  The home screen (decision record 0047): the saved projects, the last saved
  first, each renamed or deleted from its *More* button (decision record 0144),
  and a new project from a video: the phone's photo picker on Android, or a
  video already in the app's folder (decision record 0048).
-->
<script lang="ts">
  import { onMount } from "svelte";

  import BottomSheet from "./BottomSheet.svelte";
  import Icon from "./Icon.svelte";
  import ProjectCover from "./ProjectCover.svelte";
  import ProjectSheet from "./ProjectSheet.svelte";
  import type { ProjectSummary } from "../api/editorBackend";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  interface Props {
    /** Opens the measurement screen (the phase 9 trial's harness). */
    onMeasure: () => void;
  }

  let { onMeasure }: Props = $props();

  let isChoosingVideo = $state(false);
  /** The project whose name and deletion the sheet shows. */
  let changedProject = $state<ProjectSummary | null>(null);

  const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

  onMount(() => {
    void editorSession.loadHome();
  });

  async function pickFromPhone(): Promise<void> {
    isChoosingVideo = false;
    await editorSession.pickVideoAndCreateProject();
  }

  async function startFrom(fileName: string): Promise<void> {
    isChoosingVideo = false;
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

  function savedAt(milliseconds: number): string {
    return milliseconds > 0 ? translate("home.savedAt", { date: dateFormat.format(new Date(milliseconds)) }) : "";
  }

  function megabytes(bytes: number): string {
    return (bytes / 1_000_000).toFixed(1);
  }
</script>

<main class="home">
  <header class="top-bar">
    <h1>{translate("home.title")}</h1>
    <button class="measure" type="button" onclick={onMeasure}>
      <Icon name="cpu" size={20} />
      <span>{translate("home.measure")}</span>
    </button>
  </header>

  {#if editorSession.failure && changedProject === null}
    <p class="failure" role="alert">{editorSession.failure}</p>
  {/if}

  <ul class="projects">
    {#each editorSession.projects as project (project.fileName)}
      <li class="row">
        <button
          type="button"
          class="project"
          disabled={editorSession.isBusy}
          onclick={() => editorSession.openProject(project.fileName)}
        >
          <ProjectCover {project} />
          <span class="name">{project.name}</span>
          <span class="saved">{savedAt(project.savedAtMilliseconds)}</span>
        </button>
        <button
          type="button"
          class="more"
          aria-label={translate("project.more", { name: project.name })}
          disabled={editorSession.isBusy}
          onclick={() => openProjectSheet(project)}
        >
          <Icon name="ellipsisVertical" size={22} />
        </button>
      </li>
    {:else}
      <li class="empty">{translate("home.noProjects")}</li>
    {/each}
  </ul>

  <footer class="actions">
    {#if editorSession.isBusy}
      <p class="working" role="status">{translate("home.working")}</p>
    {/if}
    <button class="new-project" type="button" disabled={editorSession.isBusy} onclick={() => (isChoosingVideo = true)}>
      <Icon name="plus" size={24} />
      <span>{translate("home.newProject")}</span>
    </button>
  </footer>

  {#if isChoosingVideo}
    <BottomSheet dims title={translate("home.chooseVideo")} onClose={() => (isChoosingVideo = false)}>
      {#if editorSession.facts.canPickVideos}
        <button class="pick" type="button" onclick={pickFromPhone}>
          <Icon name="image" size={22} />
          <span>{translate("home.pickFromPhone")}</span>
        </button>
      {/if}
      <h3>{translate("home.appFolderVideos")}</h3>
      <ul class="videos">
        {#each editorSession.mediaVideos as video (video.fileName)}
          <li>
            <button type="button" class="video" onclick={() => startFrom(video.fileName)}>
              <span class="name">{video.fileName}</span>
              <span class="size">{megabytes(video.sizeInBytes)} MB</span>
            </button>
          </li>
        {:else}
          <li class="empty">{translate("home.noAppFolderVideos", { folder: editorSession.facts.mediaFolder })}</li>
        {/each}
      </ul>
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

  .top-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 8px 20px;
  }

  h1 {
    margin: 0;
    font-size: 26px;
    letter-spacing: -0.02em;
  }

  .project .name {
    align-self: end;
    font-weight: var(--font-weight-medium);
  }

  h3 {
    margin: 16px 0 4px;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
    font-weight: 600;
  }

  .measure {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: var(--touch-target);
    padding: 0 12px;
    border: none;
    background: none;
    color: var(--color-text-secondary);
  }

  .failure {
    margin: 0 20px 8px;
    color: var(--color-danger);
  }

  .projects,
  .videos {
    list-style: none;
    margin: 0;
    padding: 0 12px;
  }

  .projects {
    flex: 1 1 auto;
    overflow-y: auto;
  }

  .videos {
    margin: 0 -12px;
  }

  .row {
    display: flex;
    align-items: center;
  }

  .row .project {
    flex: 1 1 auto;
    min-width: 0;
  }

  .more {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: var(--touch-target);
    height: var(--touch-target);
    border: none;
    border-radius: 50%;
    background: none;
    color: var(--color-text-secondary);
  }

  .more:active {
    background: var(--color-bg-active);
  }

  .project,
  .video,
  .pick {
    width: 100%;
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: center;
    column-gap: 12px;
    min-height: var(--touch-target-large);
    padding: 8px 12px;
    border: none;
    border-radius: var(--control-radius);
    background: none;
    text-align: left;
  }

  .project:active,
  .video:active,
  .pick:active {
    background: var(--color-bg-active);
  }

  .project .saved {
    grid-column: 2;
    align-self: start;
    color: var(--color-text-muted);
    font-size: var(--font-size-label);
  }

  .video {
    grid-template-columns: 1fr auto;
  }

  .video .size {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .pick {
    margin-top: 8px;
    background: var(--color-bg-active);
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .empty {
    padding: 16px 12px;
    color: var(--color-text-secondary);
  }

  .actions {
    padding: 12px 20px calc(12px + var(--safe-bottom));
  }

  .working {
    margin: 0 0 8px;
    color: var(--color-text-secondary);
    text-align: center;
  }

  .new-project {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: var(--touch-target-large);
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-accent);
    color: var(--color-on-accent);
    font-size: var(--font-size-title);
    font-weight: 600;
  }

  .new-project:disabled {
    opacity: 0.5;
  }
</style>

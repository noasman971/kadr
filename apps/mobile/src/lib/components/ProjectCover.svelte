<!--
  A project's cover on the home screen (decision records 0145 and 0147): the
  start of its first clip, filling the tile it is put in, or an icon until it
  comes and when there is none (an empty project, a video no longer there).
-->
<script lang="ts">
  import { onDestroy, untrack } from "svelte";

  import Icon from "./Icon.svelte";
  import { getProjectCover, type ProjectSummary } from "../api/editorBackend";

  interface Props {
    project: ProjectSummary;
  }

  let { project }: Props = $props();

  let canvas: HTMLCanvasElement | undefined = $state();
  let hasPicture = $state(false);
  let isGone = false;

  // Once for each saving of the project: its first clip may have changed.
  const shown = $derived(`${project.fileName} ${project.savedAtMilliseconds}`);
  $effect(() => {
    const wanted = shown;
    void show(
      untrack(() => project.fileName),
      () => !isGone && wanted === shown,
    );
  });
  onDestroy(() => {
    isGone = true;
  });

  async function show(fileName: string, isStillWanted: () => boolean): Promise<void> {
    try {
      const box = canvas?.getBoundingClientRect();
      if (!canvas || !box) {
        return;
      }
      const width = Math.round(box.width * window.devicePixelRatio);
      const height = Math.round(box.height * window.devicePixelRatio);
      // Asked larger than the tile, whose shape is not the picture's.
      const picture = await getProjectCover(fileName, Math.round(Math.max(width, height) * 1.4));
      const context = canvas.getContext("2d");
      if (context && isStillWanted()) {
        canvas.width = width;
        canvas.height = height;
        const scale = Math.max(width / picture.width, height / picture.height);
        const drawnWidth = picture.width * scale;
        const drawnHeight = picture.height * scale;
        context.drawImage(picture, (width - drawnWidth) / 2, (height - drawnHeight) / 2, drawnWidth, drawnHeight);
        hasPicture = true;
      }
      picture.close();
    } catch {
      // No cover: the icon stays.
    }
  }
</script>

<span class="cover">
  {#if !hasPicture}
    <Icon name="film" size={26} />
  {/if}
  <canvas bind:this={canvas} class:shown={hasPicture} aria-hidden="true"></canvas>
</span>

<style>
  .cover {
    position: relative;
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    background: var(--color-bg-raised);
    color: var(--color-text-muted);
  }

  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    transition: opacity var(--duration-normal) var(--easing-standard);
  }

  canvas.shown {
    opacity: 1;
  }
</style>

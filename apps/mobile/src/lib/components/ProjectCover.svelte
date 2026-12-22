<!--
  A project's cover on the home screen (decision record 0145): the start of its
  first clip, filling a square tile, or an icon until it comes and when there is
  none (an empty project, a video no longer there).
-->
<script lang="ts">
  import { onDestroy, untrack } from "svelte";

  import Icon from "./Icon.svelte";
  import { getProjectCover, type ProjectSummary } from "../api/editorBackend";

  interface Props {
    project: ProjectSummary;
  }

  let { project }: Props = $props();

  /** The tile's side in CSS pixels; the picture is asked larger, to fill it. */
  const SIDE = 56;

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
      const side = Math.round(SIDE * window.devicePixelRatio);
      const picture = await getProjectCover(fileName, side * 2);
      const context = canvas?.getContext("2d");
      if (canvas && context && isStillWanted()) {
        canvas.width = side;
        canvas.height = side;
        const scale = Math.max(side / picture.width, side / picture.height);
        const width = picture.width * scale;
        const height = picture.height * scale;
        context.drawImage(picture, (side - width) / 2, (side - height) / 2, width, height);
        hasPicture = true;
      }
      picture.close();
    } catch {
      // No cover: the icon stays.
    }
  }
</script>

<span class="cover" style:--side={`${SIDE}px`}>
  {#if !hasPicture}
    <Icon name="film" size={22} />
  {/if}
  <canvas bind:this={canvas} class:hidden={!hasPicture} aria-hidden="true"></canvas>
</span>

<style>
  .cover {
    grid-row: 1 / span 2;
    display: grid;
    place-items: center;
    width: var(--side);
    height: var(--side);
    border-radius: var(--control-radius);
    background: var(--color-bg-raised);
    color: var(--color-text-muted);
    overflow: hidden;
  }

  canvas {
    width: 100%;
    height: 100%;
  }

  canvas.hidden {
    display: none;
  }
</style>

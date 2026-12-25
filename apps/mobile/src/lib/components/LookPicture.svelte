<!-- The clip's frame with a look, filling its tile; nothing until it is there. -->
<script lang="ts">
  import type { RgbaPicture } from "$desktop/api/binaryMessages";

  let { picture }: { picture: RgbaPicture | null } = $props();

  let canvas: HTMLCanvasElement | undefined = $state();

  $effect(() => {
    if (canvas && picture) {
      canvas.width = picture.width;
      canvas.height = picture.height;
      canvas.getContext("2d")?.putImageData(new ImageData(picture.pixels, picture.width, picture.height), 0, 0);
    }
  });
</script>

{#if picture}
  <canvas bind:this={canvas} aria-hidden="true"></canvas>
{/if}

<style>
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
</style>

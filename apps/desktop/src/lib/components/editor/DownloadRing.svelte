<!--
  How far a sound's download is, around the square that stops it: the inside of
  the button of a row (`SoundRow`) and of a sound being added (`SoundsBeingAdded`).
-->
<script lang="ts">
  interface Props {
    /** 0 to 1, or `null` when the site does not say how large the file is. */
    progress: number | null;
  }

  let { progress }: Props = $props();
</script>

<svg class:turning={progress === null} viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
  <circle class="track" cx="10" cy="10" r="8" />
  <circle class="done" cx="10" cy="10" r="8" pathLength="100" stroke-dasharray="{(progress ?? 0.25) * 100} 100" />
  <rect x="7.5" y="7.5" width="5" height="5" rx="1" />
</svg>

<style>
  circle {
    fill: none;
    stroke-width: 2;
  }
  rect {
    fill: currentColor;
  }
  .track {
    stroke: var(--color-border-strong);
  }
  .done {
    stroke: var(--color-accent-text);
    transform: rotate(-90deg);
    transform-origin: center;
    transition: stroke-dasharray var(--duration-normal) linear;
  }
  .turning {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>

<!-- A ring that fills as a file comes, around the square that stops it. A quarter of it turns while nobody knows how far it is. -->
<script lang="ts">
  interface Props {
    /** 0 to 1; `null` when it is not known. */
    fraction: number | null;
  }

  let { fraction }: Props = $props();

  const TURNING_SHARE = 0.25;
  const filled = $derived((fraction ?? TURNING_SHARE) * 100);
</script>

<svg class:turning={fraction === null} viewBox="0 0 24 24" width="28" height="28" aria-hidden="true">
  <circle cx="12" cy="12" r="10" />
  <circle class="done" cx="12" cy="12" r="10" pathLength="100" stroke-dasharray={`${filled} 100`} />
  <rect x="9" y="9" width="6" height="6" rx="1" />
</svg>

<style>
  circle {
    fill: none;
    stroke: var(--color-border-strong);
    stroke-width: 2;
  }

  circle.done {
    stroke: var(--color-chosen);
    transform: rotate(-90deg);
    transform-origin: center;
    transition: stroke-dasharray var(--duration-normal) linear;
  }

  rect {
    fill: currentColor;
  }

  .turning {
    animation: spin 0.9s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>

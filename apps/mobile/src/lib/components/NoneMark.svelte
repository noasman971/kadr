<!-- "None" in a grid or among colours: a circle crossed out. -->
<script lang="ts">
  let { size = 24 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" aria-hidden="true">
  <circle cx="12" cy="12" r="9" />
  <path d="M5.7 5.7 18.3 18.3" />
</svg>

<style>
  svg {
    display: block;
    color: var(--color-text-secondary);
  }
</style>

<!--
  An icon from the desktop app's set ($desktop/ui/icons.ts: one family
  everywhere). Decorative: the button or text around it carries the meaning.
  The desktop's own Icon.svelte is not imported, since svelte-check would then
  load the desktop app's Svelte configuration and packages.
-->
<script lang="ts">
  import { ICON_SHAPES, type IconName } from "$desktop/ui/icons";

  interface Props {
    name: IconName;
    size?: number;
    filled?: boolean;
  }

  let { name, size = 24, filled = false }: Props = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill={filled ? "currentColor" : "none"}
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"
>
  <!-- The shapes are constants of the app, never user content. -->
  {@html ICON_SHAPES[name]}
</svg>

<style>
  svg {
    flex: none;
    display: block;
  }
</style>

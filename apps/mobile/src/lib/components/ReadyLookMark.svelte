<!-- A ready look drawn on two letters. -->
<script lang="ts">
  import type { ReadyLook } from "../titles/titleStyle";

  let { look }: { look: ReadyLook } = $props();

  /** The letters' size, which the look's lengths are fractions of. */
  const SIZE = 22;

  const textShadow = $derived(
    [
      look.glow && `0 0 ${look.glow.radius * SIZE}px ${look.glow.color}, 0 0 ${(look.glow.radius * SIZE) / 2}px ${look.glow.color}`,
      look.shadow &&
        `${look.shadow.offsetX * SIZE}px ${look.shadow.offsetY * SIZE}px ${look.shadow.softness * SIZE}px ${look.shadow.color}`,
    ]
      .filter(Boolean)
      .join(", ") || "none",
  );
</script>

<span
  style:color={look.color}
  style:text-shadow={textShadow}
  style:-webkit-text-stroke={look.outline ? `${look.outline.width * SIZE * 2}px ${look.outline.color}` : null}
  style:background={look.background?.color}
  style:border-radius={look.background ? `${look.background.cornerRadius * SIZE}px` : null}
>
  Aa
</span>

<style>
  span {
    padding: 3px 6px;
    font-size: 22px;
    font-weight: var(--font-weight-semibold);
    line-height: 1.1;
    paint-order: stroke fill;
  }
</style>

<!--
  A thin line under the top bar while something is on its way into the editor
  (decision record 0146): it fills up as the chosen files are copied, and
  slides while there is nothing to count.
-->
<script lang="ts">
  interface Props {
    /** What is awaited, for screen readers. */
    label: string;
    /** How much is done, from 0 to 1; `null` when it cannot be told. */
    fraction: number | null;
  }

  let { label, fraction }: Props = $props();
</script>

<div
  class="line"
  role="progressbar"
  aria-label={label}
  aria-valuemin="0"
  aria-valuemax="100"
  aria-valuenow={fraction === null ? undefined : Math.round(fraction * 100)}
>
  <span class:sliding={fraction === null} style:transform={fraction === null ? null : `scaleX(${fraction})`}></span>
</div>

<style>
  .line {
    height: 2px;
    /* Over what follows: nothing moves when it comes and goes. */
    margin-bottom: -2px;
    position: relative;
    z-index: 1;
    overflow: hidden;
    background: var(--color-bg-active);
  }

  span {
    display: block;
    height: 100%;
    background: var(--color-chosen);
    transform-origin: left;
    transition: transform 200ms ease-out;
  }

  .sliding {
    width: 40%;
    animation: slide 1.1s ease-in-out infinite;
  }

  @keyframes slide {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(250%);
    }
  }
</style>

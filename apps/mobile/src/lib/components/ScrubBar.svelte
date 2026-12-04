<!--
  The scrub bar: the whole clip across the screen, dragged with a finger
  (pointer events, so a mouse works too). The touch area is taller than the
  bar it draws.
-->
<script lang="ts">
  import { formatTimecode } from "$desktop/time/ticks";

  import { ticksAtScrubPosition } from "../gestures/timelineGestures";
  import { session } from "../state/trialSession.svelte";

  let track: HTMLElement | undefined = $state();
  let isDragging = $state(false);

  const video = $derived(session.video);
  const progress = $derived(video && video.durationTicks > 0 ? session.playheadTicks / video.durationTicks : 0);

  function seekToPointer(event: PointerEvent): void {
    if (!track || !video) {
      return;
    }
    const bounds = track.getBoundingClientRect();
    session.seek(ticksAtScrubPosition(event.clientX - bounds.left, bounds.width, video.durationTicks));
  }

  function startDragging(event: PointerEvent): void {
    if (!video || session.isMeasuring) {
      return;
    }
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    isDragging = true;
    seekToPointer(event);
  }

  function drag(event: PointerEvent): void {
    if (isDragging) {
      seekToPointer(event);
    }
  }

  function stopDragging(): void {
    isDragging = false;
  }

  function stepWithKeys(event: KeyboardEvent): void {
    const steps: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, PageDown: -30, PageUp: 30 };
    const step = steps[event.key];
    if (step !== undefined) {
      event.preventDefault();
      session.step(step);
    }
  }
</script>

<div class="scrub">
  <div class="times" aria-hidden="true">
    <span>{video ? formatTimecode(session.playheadTicks, video.frameRate) : "--:--:--"}</span>
    <span>{video ? formatTimecode(video.durationTicks, video.frameRate) : "--:--:--"}</span>
  </div>
  <div
    class="touch-area"
    class:dragging={isDragging}
    role="slider"
    tabindex="0"
    aria-label="Playhead"
    aria-valuemin={0}
    aria-valuemax={video?.durationTicks ?? 0}
    aria-valuenow={session.playheadTicks}
    aria-valuetext={video ? formatTimecode(session.playheadTicks, video.frameRate) : "No video"}
    aria-disabled={!video}
    onpointerdown={startDragging}
    onpointermove={drag}
    onpointerup={stopDragging}
    onpointercancel={stopDragging}
    onkeydown={stepWithKeys}
  >
    <div class="track" bind:this={track}>
      <div class="filled" style:width="{progress * 100}%"></div>
      <div class="thumb" style:left="{progress * 100}%"></div>
    </div>
  </div>
</div>

<style>
  .scrub {
    padding: 0 20px;
  }

  .times {
    display: flex;
    justify-content: space-between;
    font-size: var(--font-size-label);
    font-variant-numeric: tabular-nums;
    color: var(--color-text-secondary);
    padding-top: 8px;
  }

  .touch-area {
    height: var(--touch-target);
    display: flex;
    align-items: center;
    touch-action: none;
    cursor: pointer;
  }

  .track {
    position: relative;
    width: 100%;
    height: 6px;
    border-radius: var(--radius-full);
    background: var(--color-bg-active);
  }

  .filled {
    position: absolute;
    inset: 0 auto 0 0;
    border-radius: inherit;
    background: var(--color-accent);
  }

  .thumb {
    position: absolute;
    top: 50%;
    width: 22px;
    height: 22px;
    margin: -11px 0 0 -11px;
    border-radius: 50%;
    background: var(--color-on-accent);
    box-shadow: 0 0 0 3px var(--color-accent);
    transition: transform var(--duration-fast) var(--easing-standard);
  }

  .dragging .thumb {
    transform: scale(1.25);
  }
</style>

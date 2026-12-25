<!--
  A sound found, in *Music and sounds* (decision record 0156): a tap on the row
  plays it or stops it, the plus adds it where the playhead is. While it is
  downloaded, the plus is a ring that stops it; a download that stopped by itself
  goes on from there.
-->
<script lang="ts">
  import type { FoundSound } from "$desktop/api/types";
  import type { Listening } from "$desktop/sounds/soundListener";
  import { shortAuthorName, SOUND_USE_LABELS, soundLengthText } from "$desktop/sounds/soundSearch";

  import Icon from "./Icon.svelte";
  import { translateDesktopText } from "../i18n/translate";
  import type { SoundAddition } from "../state/soundFinder.svelte";

  interface Props {
    sound: FoundSound;
    /** Set while this sound is the one listened to. */
    listening: Listening | null;
    /** Set while this sound is being added. */
    addition: SoundAddition | null;
    onListen: () => void;
    onAdd: () => void;
    onGiveUp: () => void;
  }

  let { sound, listening, addition, onListen, onAdd, onGiveUp }: Props = $props();

  const length = $derived(soundLengthText(sound.durationSeconds));
  const use = $derived(translateDesktopText(SOUND_USE_LABELS[sound.use]));
  const isLimited = $derived(sound.use !== "free" && sound.use !== "credit");
  /** What matters first: the author, often long, is the one cut. */
  const details = $derived(
    [length, isLimited ? "" : use, shortAuthorName(sound.author)].filter((detail) => detail !== "").join(" · "),
  );
  const isFetching = $derived(addition !== null && !addition.hasStopped);
  /** How far the ring is; a quarter of it turns when the file's size is not known. */
  const ring = $derived((addition?.progress ?? 0.25) * 100);
</script>

<li>
  <div class="line">
    <button
      type="button"
      class="listen"
      aria-label={`${listening ? translateDesktopText("sounds.stopListening") : translateDesktopText("sounds.listen", { title: sound.title })}, ${sound.author}, ${length}, ${use}`}
      onclick={onListen}
    >
      <span class="mark" class:heard={listening !== null}>
        {#if listening?.state === "loading"}
          <span class="spinner"></span>
        {:else}
          <Icon name={listening ? "square" : "play"} size={14} filled />
        {/if}
      </span>
      <span class="words">
        <span class="title">{sound.title}</span>
        <span class="details">{details}</span>
        {#if isLimited}<span class="details whole">{use}</span>{/if}
      </span>
    </button>
    {#if !addition?.hasStopped}
      <button
        type="button"
        class="add"
        aria-label={translateDesktopText(isFetching ? "sounds.stopDownload" : "sounds.add")}
        onclick={onAdd}
      >
        {#if isFetching}
          <svg class:turning={addition?.progress === null} viewBox="0 0 24 24" width="28" height="28" aria-hidden="true">
            <circle cx="12" cy="12" r="10" />
            <circle class="done" cx="12" cy="12" r="10" pathLength="100" stroke-dasharray={`${ring} 100`} />
            <rect x="9" y="9" width="6" height="6" rx="1" />
          </svg>
        {:else}
          <Icon name="plus" size={24} />
        {/if}
      </button>
    {/if}
  </div>
  {#if addition?.hasStopped}
    <div class="stopped" role="status">
      <p>{translateDesktopText("error.soundDownloadStopped")}</p>
      <button type="button" class="main" onclick={onAdd}>{translateDesktopText("sounds.continue")}</button>
      <button type="button" onclick={onGiveUp}>{translateDesktopText("sounds.giveUp")}</button>
    </div>
  {/if}
  {#if listening?.state === "playing"}
    <span class="progress" aria-hidden="true"><span style:transform={`scaleX(${listening.progress})`}></span></span>
  {/if}
</li>

<style>
  li {
    position: relative;
  }

  .line {
    display: flex;
    align-items: center;
  }

  button {
    border: none;
    background: none;
    font: inherit;
  }

  .listen {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 60px;
    padding: 8px 0;
    border-radius: var(--control-radius);
    text-align: start;
  }

  .listen:active,
  .add:active {
    background: var(--color-bg-hover);
  }

  .mark {
    flex: none;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-full);
    background: var(--color-bg-active);
  }

  .mark.heard {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
  }

  .words {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .title,
  .details {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .details {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    font-variant-numeric: tabular-nums;
  }

  /* What a licence forbids is never cut. */
  .whole {
    white-space: normal;
  }

  .add {
    flex: none;
    display: grid;
    place-items: center;
    width: var(--touch-target);
    height: 60px;
    margin-right: -10px;
    border-radius: var(--control-radius);
  }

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

  .turning,
  .spinner {
    animation: spin 0.9s linear infinite;
  }

  .spinner {
    width: 16px;
    height: 16px;
    border: 2px solid color-mix(in srgb, var(--color-on-chosen) 25%, transparent);
    border-top-color: var(--color-on-chosen);
    border-radius: var(--radius-full);
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .stopped {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    padding: 0 0 10px 48px;
  }

  .stopped p {
    flex: 1 1 100%;
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .stopped button {
    min-height: var(--touch-target-small);
    padding: 0 16px;
    border-radius: var(--radius-full);
    background: var(--color-bg-active);
    font-size: var(--font-size-label);
  }

  .stopped .main {
    background: var(--color-accent);
    color: var(--color-on-accent);
    font-weight: var(--font-weight-semibold);
  }

  .progress {
    position: absolute;
    right: 0;
    bottom: 0;
    left: 48px;
    height: 2px;
    border-radius: 1px;
    overflow: hidden;
    background: var(--color-bg-active);
    pointer-events: none;
  }

  .progress span {
    display: block;
    height: 100%;
    background: var(--color-chosen);
    transform-origin: left;
    transition: transform 0.25s linear;
  }
</style>

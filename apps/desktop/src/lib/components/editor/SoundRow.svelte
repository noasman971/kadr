<!--
  A sound found, in the library's Sounds tab: listen to it, read what its
  licence asks, add it at the playhead. The row itself takes the keyboard:
  Space listens, Enter adds, the arrows go to the next row (`SoundsTab`).
-->
<script lang="ts">
  import type { FoundSound } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { SOUND_USE_LABELS, soundLengthText } from "../../sounds/soundSearch";
  import type { SoundAddition } from "../../state/soundSearch.svelte";
  import type { Listening } from "../../sounds/soundListener";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";

  interface Props {
    sound: FoundSound;
    /** Set while this sound is the one listened to. */
    listening: Listening | null;
    /** Set while this sound is being added. */
    addition: SoundAddition | null;
    /** Whether Tab reaches this row: one row of the list only. */
    isTabStop: boolean;
    onListen: () => void;
    onAdd: () => void;
    onFocus: () => void;
  }

  let { sound, listening, addition, isTabStop, onListen, onAdd, onFocus }: Props = $props();

  const length = $derived(soundLengthText(sound.durationSeconds));
  const isLimited = $derived(sound.use !== "free" && sound.use !== "credit");
  const isFetching = $derived(addition !== null && !addition.hasStopped);
  const tabIndex = $derived(isTabStop ? 0 : -1);

  function handleKeydown(event: KeyboardEvent): void {
    if (event.key !== " " && event.key !== "Enter") {
      return;
    }
    // Neither the editor's shortcuts, nor a click on the button that has the focus.
    event.stopPropagation();
    if (event.target === event.currentTarget) {
      event.preventDefault();
      if (!event.repeat) {
        (event.key === " " ? onListen : onAdd)();
      }
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="sound"
  role="listitem"
  data-sound-row
  tabindex={tabIndex}
  aria-label="{sound.title}, {sound.author}, {length}, {t(SOUND_USE_LABELS[sound.use])}"
  onkeydown={handleKeydown}
  onfocusin={onFocus}
>
  <button
    type="button"
    class="listen"
    class:active={listening !== null}
    tabindex={tabIndex}
    aria-label={listening ? t("sounds.stopListening") : t("sounds.listen", { title: sound.title })}
    title={listening ? t("sounds.stopListening") : t("sounds.listen", { title: sound.title })}
    onclick={onListen}
  >
    {#if listening?.state === "loading"}
      <span class="spinner" aria-hidden="true"></span>
    {:else}
      <Icon name={listening ? "square" : "play"} size={listening ? 10 : 12} filled />
    {/if}
  </button>

  <div class="words" title={`${sound.title} – ${sound.author} (${sound.licenceName})`}>
    <span class="title">{sound.title}</span>
    {#if addition?.hasStopped}
      <span class="details stopped">{t("error.soundDownloadStopped")}</span>
      <button type="button" class="continue" tabindex={tabIndex} onclick={onAdd}>{t("sounds.continue")}</button>
    {:else}
      <span class="details">
        <span class="author">{sound.author}</span>
        {#if length}<span class="tabular">· {length}</span>{/if}
        {#if !isLimited}<span>· {t(SOUND_USE_LABELS[sound.use])}</span>{/if}
      </span>
      {#if isLimited}<span class="details">{t(SOUND_USE_LABELS[sound.use])}</span>{/if}
    {/if}
  </div>

  <IconButton
    label={isFetching ? t("sounds.stopDownload") : t("sounds.add")}
    size="small"
    tabindex={tabIndex}
    onclick={onAdd}
  >
    {#if isFetching}
      <svg class="ring" class:turning={addition?.progress === null} viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
        <circle class="ring-track" cx="10" cy="10" r="8" />
        <circle class="ring-done" cx="10" cy="10" r="8" pathLength="100" stroke-dasharray="{(addition?.progress ?? 0.25) * 100} 100" />
        <rect x="7.5" y="7.5" width="5" height="5" rx="1" />
      </svg>
    {:else}
      <Icon name="plus" size={16} />
    {/if}
  </IconButton>

  {#if listening?.state === "playing"}
    <span class="heard" aria-hidden="true"><span style:width="{listening.progress * 100}%"></span></span>
  {/if}
</div>

<style>
  .sound {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 6px var(--space-1);
    border-radius: var(--radius-md);
  }
  .sound:hover {
    background: var(--color-bg-hover);
  }
  .sound:focus-visible {
    outline-offset: -2px;
  }
  .listen {
    display: grid;
    place-items: center;
    flex: none;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-full);
    background: var(--color-bg-raised);
    color: var(--color-text);
    cursor: pointer;
  }
  .listen:hover {
    background: var(--color-bg-active);
  }
  .listen.active {
    border-color: transparent;
    background: var(--color-accent-soft);
    color: var(--color-accent-text);
  }
  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .title {
    overflow: hidden;
    font-size: var(--font-size-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .details {
    display: flex;
    gap: 4px;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    white-space: nowrap;
  }
  .author {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .stopped {
    color: var(--color-text-secondary);
    white-space: normal;
  }
  .continue {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--color-accent-text);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
  }
  .continue:hover {
    text-decoration: underline;
  }
  .ring circle {
    fill: none;
    stroke-width: 2;
  }
  .ring rect {
    fill: currentColor;
  }
  .ring-track {
    stroke: var(--color-border-strong);
  }
  .ring-done {
    stroke: var(--color-accent-text);
    transform: rotate(-90deg);
    transform-origin: center;
    transition: stroke-dasharray var(--duration-normal) linear;
  }
  .ring.turning {
    animation: spin 1s linear infinite;
  }
  .heard {
    position: absolute;
    right: var(--space-1);
    bottom: 1px;
    left: var(--space-1);
    height: 2px;
    border-radius: var(--radius-full);
    background: var(--color-border-strong);
    overflow: hidden;
  }
  .heard span {
    display: block;
    height: 100%;
    background: var(--color-accent);
  }
  .spinner {
    width: 14px;
    height: 14px;
    border: 2px solid var(--color-bg-active);
    border-top-color: var(--color-accent-text);
    border-radius: var(--radius-full);
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>

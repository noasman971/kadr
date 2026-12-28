<!--
  The library's Sounds tab (docs/ux.md, "Music and sounds"; decision record 0156): type a
  genre, a mood or a noise, listen, and add a sound at the playhead; or paste the
  link of a YouTube video to have its sound (decision record 0161). Search and
  downloads are the back end's; this is the list and its sentences.
-->
<script lang="ts">
  import { onDestroy } from "svelte";

  import type { SoundKind } from "../../api/types";
  import type { MessageKey } from "../../i18n/messages.en";
  import { t } from "../../i18n/i18n.svelte";
  import { NOTHING_FOUND_MESSAGES, SOUND_SUGGESTIONS, soundNoticesFor } from "../../sounds/soundSearch";
  import { editor } from "../../state/editor.svelte";
  import { playback } from "../../state/playback.svelte";
  import { preferences } from "../../state/preferences.svelte";
  import { soundCredits } from "../../state/soundCredits.svelte";
  import { soundSearch } from "../../state/soundSearch.svelte";
  import { videoSounds } from "../../state/videoSounds.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import CopyCreditsButton from "./CopyCreditsButton.svelte";
  import SoundRow from "./SoundRow.svelte";
  import SoundsBeingAdded from "./SoundsBeingAdded.svelte";
  import VideoSoundCard from "./VideoSoundCard.svelte";
  import VideoSoundRow from "./VideoSoundRow.svelte";

  interface Props {
    /** Opens the file chooser: a sound of one's own. */
    onImport: () => void;
  }

  let { onImport }: Props = $props();

  const KINDS: Array<{ kind: SoundKind; label: MessageKey }> = [
    { kind: "music", label: "sounds.music" },
    { kind: "effects", label: "sounds.effects" },
  ];

  let tab: HTMLDivElement | undefined = $state();
  let list: HTMLDivElement | undefined = $state();
  /** The row Tab reaches: the last one that had the focus. */
  let focusedSoundId = $state<string | null>(null);

  const results = $derived(soundSearch.results);
  const notices = $derived(soundNoticesFor(results));
  const tabStopId = $derived(
    results.sounds.some((sound) => sound.id === focusedSoundId) ? focusedSoundId : (results.sounds[0]?.id ?? null),
  );

  const isPreviewMuted = $derived(preferences.isPreviewMuted || preferences.previewVolume === 0);
  /** The sounds being added that no row shows any more. */
  const additionsWithoutRow = $derived.by(() => {
    const shown = new Set(results.sounds.map((sound) => sound.id));
    return Object.values(soundSearch.additions).filter((addition) => !shown.has(addition.sound.id));
  });

  /** The videos whose card another link, or a search, has taken the place of. */
  const videosWithoutCard = $derived.by(() => {
    const shownId = videoSounds.typed?.video?.soundId;
    return Object.values(videoSounds.additions).filter((addition) => addition.soundId !== shownId);
  });

  $effect(() => soundSearch.followPreviewVolume());

  // The project's sound and the one listened to are never heard together.
  $effect(() => {
    if (playback.isPlaying || playback.isStarting) {
      soundSearch.stopListening();
    }
  });

  // A sound added, removed or cut changes what is owed.
  $effect(() => {
    if (editor.view) {
      void soundCredits.refresh();
    }
  });

  onDestroy(() => soundSearch.stopListening());

  function moveFocus(step: -1 | 1): void {
    const rows = list ? [...list.querySelectorAll<HTMLElement>("[data-sound-row]")] : [];
    const current = rows.findIndex((row) => row.contains(document.activeElement));
    rows[current === -1 ? 0 : Math.min(rows.length - 1, Math.max(0, current + step))]?.focus();
  }

  function handleFieldKeydown(event: KeyboardEvent): void {
    if (event.key === "Enter" && videoSounds.typed) {
      // One Enter to reach the button, which may ask for a download, and one to press it.
      event.preventDefault();
      tab?.querySelector<HTMLElement>("[data-add-video]")?.focus();
    } else if (event.key === "Enter") {
      soundSearch.search();
    } else if (event.key === "ArrowDown" && results.sounds.length > 0) {
      event.preventDefault();
      moveFocus(1);
    }
  }

  function handleListKeydown(event: KeyboardEvent): void {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      event.stopPropagation();
      moveFocus(event.key === "ArrowDown" ? 1 : -1);
    }
  }
</script>

<div bind:this={tab} class="tab" role="tabpanel" aria-label={t("sounds.tab")} data-sounds-tab>
  <div class="layout">
    <div class="asking">
      <label class="search">
        <Icon name="search" size={14} />
        <input
          type="search"
          placeholder={t("sounds.searchOrLink")}
          aria-label={t("sounds.searchOrLink")}
          value={soundSearch.query}
          oninput={(event) => soundSearch.type(event.currentTarget.value)}
          onkeydown={handleFieldKeydown}
        />
      </label>
      {#if !videoSounds.typed}
        <div class="kinds" role="group" aria-label={t("sounds.kinds")}>
          {#each KINDS as choice (choice.kind)}
            <button
              type="button"
              aria-pressed={soundSearch.kind === choice.kind}
              onclick={() => soundSearch.chooseKind(choice.kind)}>{t(choice.label)}</button
            >
          {/each}
        </div>
      {/if}
    </div>

    <!-- The suggestions scroll away with the list: a low panel keeps room for it. -->
    <div class="found">
      {#if videoSounds.typed}
        <VideoSoundCard typed={videoSounds.typed} />
      {:else}
        <div class="chips" role="group" aria-label={t("sounds.suggestions")}>
          {#each SOUND_SUGGESTIONS[soundSearch.kind] as suggestion (suggestion)}
            <button
              type="button"
              aria-pressed={results.query.toLowerCase() === t(suggestion).toLowerCase()}
              onclick={() => soundSearch.search(t(suggestion))}>{t(suggestion)}</button
            >
          {/each}
        </div>
        {#if notices.showsPrivacy}
          <p class="notice">{t("sounds.privacy")}</p>
        {/if}
        {#if notices.showsNothingFound}
          <p class="notice">{t(NOTHING_FOUND_MESSAGES[results.kind], { query: results.query })}</p>
        {/if}
        {#if notices.knownSongs === "top"}
          <p class="notice">{t("sounds.knownSongs")}</p>
        {/if}

        {#if results.sounds.length > 0}
          <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
          <div bind:this={list} class="rows" role="list" aria-label={t("sounds.results")} onkeydown={handleListKeydown}>
            {#each results.sounds as sound (sound.id)}
              <SoundRow
                {sound}
                listening={soundSearch.listening?.soundId === sound.id ? soundSearch.listening : null}
                addition={soundSearch.additions[sound.id] ?? null}
                {isPreviewMuted}
                isTabStop={sound.id === tabStopId}
                onListen={() => soundSearch.toggleListening(sound)}
                onAdd={() => soundSearch.toggleAdding(sound)}
                onFocus={() => (focusedSoundId = sound.id)}
              />
            {/each}
          </div>
        {/if}

        <!-- Under the rows: said late, it must not push them under the pointer. -->
        {#if results.trouble}
          <p class="notice">
            {t(results.trouble === "offline" ? "sounds.offline" : "sounds.sourceSilent")}
          </p>
        {/if}
        {#if results.isSearching}
          <p class="searching" role="status"><span class="spinner" aria-hidden="true"></span>{t("sounds.searching")}</p>
        {:else if results.hasMore}
          <Button onclick={() => soundSearch.showMore()}>{t("sounds.more")}</Button>
        {/if}
        {#if notices.knownSongs === "bottom"}
          <p class="notice">{t("sounds.knownSongs")}</p>
        {/if}
        {#if results.query !== "" && !results.isSearching}
          <label class="limited">
            <input
              type="checkbox"
              checked={soundSearch.showsRestricted}
              onchange={(event) => soundSearch.showRestricted(event.currentTarget.checked)}
            />
            {t("sounds.showRestricted")}
          </label>
          {#if soundSearch.showsRestricted}
            <p class="notice">{t("sounds.restrictedHint")}</p>
          {/if}
        {/if}
      {/if}
    </div>

    {#if additionsWithoutRow.length > 0}<SoundsBeingAdded additions={additionsWithoutRow} />{/if}
    {#if videosWithoutCard.length > 0}
      <div class="videos">
        {#each videosWithoutCard as addition (addition.soundId)}
          <VideoSoundRow
            {addition}
            onRetry={() => soundSearch.retryVideo(addition)}
            onGiveUp={() => videoSounds.giveUp(addition.soundId)}
          />
        {/each}
      </div>
    {/if}
    <div class="actions">
      <Button onclick={onImport}><Icon name="filePlus" size={14} />{t("sounds.importFile")}</Button>
      {#if soundCredits.text !== null}<CopyCreditsButton text={soundCredits.text} />{/if}
    </div>
  </div>
</div>

<style>
  .tab {
    flex: 1;
    min-height: 0;
    container-type: size;
  }
  .layout {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .asking {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-3) var(--space-1);
  }
  .search {
    position: relative;
    display: block;
    color: var(--color-text-muted);
  }
  .search :global(svg) {
    position: absolute;
    left: 8px;
    top: 8px;
  }
  .search input {
    width: 100%;
    height: var(--control-height);
    padding: 0 var(--space-2) 0 28px;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    color: var(--color-text);
    text-overflow: ellipsis;
  }
  .kinds {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 2px;
    padding: 2px;
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
  }
  .kinds button {
    height: 26px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  .kinds button[aria-pressed="true"] {
    background: var(--color-accent-soft);
    color: var(--color-text);
  }
  /* The list scrolls: nothing in it is squeezed to fit. */
  .found > :global(*) {
    flex: none;
  }
  .found > :global(.button) {
    margin: 0 var(--space-1);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 0 var(--space-1);
  }
  .chips button {
    height: 24px;
    padding: 0 10px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-full);
    background: transparent;
    color: var(--color-text-secondary);
    font-size: var(--font-size-xs);
    cursor: pointer;
  }
  .chips button:hover {
    background: var(--color-bg-hover);
    color: var(--color-text);
  }
  .chips button[aria-pressed="true"] {
    border-color: transparent;
    background: var(--color-accent-soft);
    color: var(--color-accent-text);
  }
  .found {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-1) var(--space-2) var(--space-3);
  }
  .rows {
    display: flex;
    flex-direction: column;
  }
  .notice {
    margin: 0;
    padding: 0 var(--space-1);
    font-size: var(--font-size-xs);
    line-height: 1.5;
    color: var(--color-text-muted);
  }
  .searching {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-2) 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
  }
  .limited {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0 var(--space-1);
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  .limited input {
    margin: 0;
    accent-color: var(--color-accent);
  }
  .videos {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    max-height: 132px;
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--color-border);
    overflow: auto;
  }
  .actions {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--color-border);
  }
  .actions :global(.button) {
    flex: 1 1 auto;
  }
  /* A low panel (a large interface size) scrolls whole, or the list between
     the field and the buttons would show one row. */
  @container (max-height: 380px) {
    .layout {
      overflow: auto;
    }
    .found {
      flex: none;
      overflow: visible;
    }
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

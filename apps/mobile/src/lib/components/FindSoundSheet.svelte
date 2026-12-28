<!--
  *Music and sounds* (decision record 0156): a sound of the phone's own first,
  then music and sound effects looked for on the internet by a genre, a mood or a
  noise, listened to and added where the playhead is. The preview stays in sight
  above; while the words are typed, the list stands on the keyboard. The link of a
  YouTube video in the field takes the search's place: one button adds its sound as
  an MP3 file (decision record 0162).

  The sentences are the desktop's (docs/ux.md, "Music and sounds"): both apps
  say the same of the same search.
-->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";

  import type { SoundKind } from "$desktop/api/types";
  import { NOTHING_FOUND_MESSAGES, SOUND_SUGGESTIONS, soundNoticesFor } from "$desktop/sounds/soundSearch";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import FoundSoundRow from "./FoundSoundRow.svelte";
  import Icon from "./Icon.svelte";
  import VideoSoundCard from "./VideoSoundCard.svelte";
  import VideoSoundRow from "./VideoSoundRow.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { followKeyboard, keyboardSpace } from "../state/keyboardSpace.svelte";

  const finder = editorSession.soundFinder;
  const KINDS: Array<{ value: SoundKind; label: string }> = [
    { value: "music", label: translateDesktopText("sounds.music") },
    { value: "effects", label: translateDesktopText("sounds.effects") },
  ];

  let field: HTMLInputElement | undefined = $state();

  const results = $derived(finder.results);
  /** The link in the field, which takes the search's place. */
  const link = $derived(finder.videos.typed);
  const notices = $derived(soundNoticesFor(results));

  onMount(followKeyboard);
  onDestroy(() => finder.stopListening());

  // The keyboard put away with the phone's own button leaves the field.
  let wasKeyboardUp = false;
  $effect(() => {
    if (wasKeyboardUp && !keyboardSpace.isUp) {
      field?.blur();
    }
    wasKeyboardUp = keyboardSpace.isUp;
  });

  /** A link comes whole, pasted or given by the keyboard: nothing is left to type, and the keyboard hides its card. */
  function followField(event: Event & { currentTarget: HTMLInputElement }): void {
    const text = event.currentTarget.value;
    // A keyboard's own clipboard does not say that it pastes.
    const isPasted =
      (event as Partial<InputEvent>).inputType === "insertFromPaste" || text.length > finder.query.length + 1;
    finder.type(text);
    if (isPasted && link !== null) {
      field?.blur();
    }
  }

  function searchTyped(event: SubmitEvent): void {
    event.preventDefault();
    field?.blur();
    finder.search();
  }

  function emptyField(): void {
    finder.type("");
    field?.focus();
  }
</script>

<!-- Every touch, a scroll of the list too: a sound that lands must not close the sheet under it. -->
<svelte:window onpointerdowncapture={() => finder.noteTouch()} />

{#snippet kinds()}
  <div class="kinds">
    <ChoiceChips
      label={translateDesktopText("sounds.kinds")}
      options={KINDS}
      chosen={finder.kind}
      onChoose={(kind) => finder.chooseKind(kind)}
      asTabs
    />
  </div>
{/snippet}

<BottomSheet
  title={translate("sounds.title")}
  onClose={() => finder.close()}
  grows
  keyboard={keyboardSpace}
  answersTyping
  wantsRoom={results.query !== ""}
  pinned={link ? undefined : kinds}
>
  {#snippet heading()}
    <form role="search" onsubmit={searchTyped}>
      <Icon name="search" size={18} />
      <input
        bind:this={field}
        type="text"
        inputmode="search"
        enterkeyhint="search"
        autocomplete="off"
        value={finder.query}
        aria-label={translateDesktopText("sounds.searchOrLink")}
        placeholder={translateDesktopText("sounds.searchOrLink")}
        oninput={followField}
      />
      {#if finder.query !== ""}
        <button type="button" aria-label={translate("sounds.emptyField")} onclick={emptyField}>
          <Icon name="close" size={18} />
        </button>
      {/if}
    </form>
  {/snippet}

  {#if link}
    <VideoSoundCard {finder} typed={link} />
  {/if}
  {#if finder.videos.withoutCard.length > 0}
    <ul aria-label={translateDesktopText("sounds.adding")}>
      {#each finder.videos.withoutCard as addition (addition.soundId)}
        <li>
          <VideoSoundRow
            {addition}
            onRetry={() => finder.addVideo(addition.soundId, addition.link)}
            onGiveUp={() => finder.giveUpVideo(addition.soundId)}
          />
        </li>
      {/each}
    </ul>
  {/if}

  <button type="button" class="phone" disabled={editorSession.isBusy} onclick={() => finder.chooseFromPhone()}>
    <span class="folder"><Icon name="folder" size={18} /></span>
    <span>{translate("sounds.fromPhone")}</span>
    <Icon name="chevronRight" size={18} />
  </button>

  {#if !link}
    <div class="suggestions" role="group" aria-label={translateDesktopText("sounds.suggestions")}>
      {#each SOUND_SUGGESTIONS[finder.kind] as suggestion (suggestion)}
        {@const words = translateDesktopText(suggestion)}
        <button type="button" aria-pressed={results.query.toLowerCase() === words.toLowerCase()} onclick={() => finder.search(words)}>
          <span>{words}</span>
        </button>
      {/each}
    </div>
  {/if}

  {#if finder.additionsWithoutRow.length > 0}
    <ul aria-label={translateDesktopText("sounds.adding")}>
      {#each finder.additionsWithoutRow as addition (addition.sound.id)}
        <FoundSoundRow
          sound={addition.sound}
          listening={finder.listening?.soundId === addition.sound.id ? finder.listening : null}
          {addition}
          onListen={() => finder.toggleListening(addition.sound)}
          onAdd={() => finder.toggleAdding(addition.sound)}
          onGiveUp={() => finder.giveUpAdding(addition.sound.id)}
        />
      {/each}
    </ul>
  {/if}

  {#if notices.showsPrivacy && !link}
    <p>{translateDesktopText("sounds.privacy")}</p>
  {/if}
  {#if notices.showsNothingFound}
    <p>{translateDesktopText(NOTHING_FOUND_MESSAGES[results.kind], { query: results.query })}</p>
  {/if}
  {#if notices.knownSongs === "top"}
    <p>{translateDesktopText("sounds.knownSongs")}</p>
  {/if}

  {#if results.sounds.length > 0}
    <ul aria-label={translateDesktopText("sounds.results")}>
      {#each results.sounds as sound (sound.id)}
        <FoundSoundRow
          {sound}
          listening={finder.listening?.soundId === sound.id ? finder.listening : null}
          addition={finder.additions[sound.id] ?? null}
          onListen={() => finder.toggleListening(sound)}
          onAdd={() => finder.toggleAdding(sound)}
          onGiveUp={() => finder.giveUpAdding(sound.id)}
        />
      {/each}
    </ul>
  {/if}

  <!-- Under the rows: said late, it must not push them under the finger. -->
  {#if results.trouble}
    <p>{translateDesktopText(results.trouble === "offline" ? "sounds.offline" : "sounds.sourceSilent")}</p>
  {/if}
  {#if results.isSearching}
    <p class="searching" role="status"><span class="spinner" aria-hidden="true"></span>{translateDesktopText("sounds.searching")}</p>
  {:else if results.hasMore}
    <button type="button" class="more" onclick={() => finder.showMore()}>{translateDesktopText("sounds.more")}</button>
  {/if}
  {#if notices.knownSongs === "bottom"}
    <p>{translateDesktopText("sounds.knownSongs")}</p>
  {/if}
  {#if results.query !== "" && !results.isSearching}
    <label class="switch">
      <span>{translateDesktopText("sounds.showRestricted")}</span>
      <input
        type="checkbox"
        checked={finder.showsRestricted}
        onchange={(event) => finder.showRestricted(event.currentTarget.checked)}
      />
    </label>
    {#if finder.showsRestricted}
      <p>{translateDesktopText("sounds.restrictedHint")}</p>
    {/if}
  {/if}
</BottomSheet>

<style>
  form {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    height: var(--touch-target-small);
    margin: 4px 0;
    padding-left: 12px;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text-secondary);
  }

  form input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-text);
    font: inherit;
    text-overflow: ellipsis;
  }

  form input:focus {
    outline: none;
  }

  /* Not typed in, it is part of what pulls the sheet, as the tabs are up and down. */
  form input:not(:focus) {
    touch-action: none;
  }

  .kinds :global(.choices) {
    touch-action: pan-x;
  }

  form input::placeholder {
    color: var(--color-text-secondary);
  }

  button {
    border: none;
    background: none;
    font: inherit;
  }

  form button {
    display: grid;
    place-items: center;
    width: var(--touch-target-small);
    height: 100%;
    color: var(--color-text-secondary);
  }

  .kinds {
    padding: 0 8px;
    border-bottom: 1px solid var(--color-bg-active);
  }

  .phone {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 56px;
    padding: 0;
    text-align: start;
  }

  .phone > span:nth-child(2) {
    flex: 1;
  }

  .phone > :global(svg) {
    color: var(--color-text-secondary);
  }

  .phone:disabled {
    opacity: 0.3;
  }

  .phone:active {
    background: var(--color-bg-hover);
  }

  .folder {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-full);
    background: var(--color-bg-active);
  }

  /* From one edge of the sheet to the other, on one line the thumb scrolls. */
  .suggestions {
    display: flex;
    gap: 8px;
    margin: 0 -20px;
    padding: 0 20px;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .suggestions button {
    flex: none;
    display: grid;
    place-items: center;
    min-height: var(--touch-target);
    padding: 0;
  }

  .suggestions span {
    padding: 8px 14px;
    border-radius: var(--radius-full);
    background: var(--color-bg-active);
    font-size: var(--font-size-label);
    white-space: nowrap;
  }

  .suggestions [aria-pressed="true"] span {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
    font-weight: var(--font-weight-semibold);
  }

  ul {
    margin: 4px 0;
    padding: 0;
    list-style: none;
  }

  p {
    margin: 10px 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    line-height: 1.45;
  }

  .searching {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .spinner {
    width: 16px;
    height: 16px;
    border: 2px solid var(--color-bg-active);
    border-top-color: var(--color-chosen);
    border-radius: var(--radius-full);
    animation: spin 0.9s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .more {
    width: 100%;
    min-height: var(--touch-target-small);
    margin: 6px 0;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
  }

  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    min-height: var(--touch-target);
  }
</style>

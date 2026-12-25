<!--
  The library's Text tab (docs/ux.md, "Texts as moving tiles"; decision record
  0155): three plain titles, the subtitles, then every template and effect as
  tiles that move. A click adds a text at the playhead, or gives its look to
  the selected title, whose words the tiles then show.
-->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { onDestroy, tick } from "svelte";

  import type { TextTileSubject, TileCycleView, TitleStyle } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import { libraryTiles, type TextChoice } from "../../state/libraryTiles.svelte";
  import { titleStyles } from "../../state/titleStyles.svelte";
  import { SUBTITLE_FILE_EXTENSIONS } from "../../subtitles/subtitleSettings";
  import { templateCategoryLabel, templateLabel } from "../../titles/textLibrary";
  import { textTiles } from "../../titles/textTiles";
  import { firstTileWords, tileWords } from "../../titles/tileWords";
  import { builtInStyleLabel } from "../../titles/titleStyleSettings";
  import Icon from "../../ui/Icon.svelte";
  import type { IconName } from "../../ui/icons";
  import AutomaticSubtitlesDialog from "./AutomaticSubtitlesDialog.svelte";
  import TextTile from "./TextTile.svelte";
  import TileCategories from "./TileCategories.svelte";
  import TileGrid from "./TileGrid.svelte";

  const TITLE_STYLES: Array<{ style: TitleStyle; label: MessageKey; sample: MessageKey }> = [
    { style: "title", label: "title.style.title", sample: "title.titleText" },
    { style: "subtitle", label: "title.style.subtitle", sample: "title.subtitleText" },
    { style: "bigWord", label: "title.style.bigWord", sample: "title.bigWordText" },
  ];
  const KINDS: Array<{ kind: TextChoice["kind"]; label: MessageKey }> = [
    { kind: "template", label: "tiles.templates" },
    { kind: "effect", label: "tiles.effects" },
  ];
  /** Short words, so that the three stand in one row: the tooltips say the rest. */
  const SUBTITLE_ACTIONS: Array<{ label: MessageKey; explanation: MessageKey; icon: IconName; run: () => void }> = [
    {
      label: "tiles.importSubtitles",
      explanation: "subtitles.import",
      icon: "filePlus",
      run: () => void importSubtitles(),
    },
    {
      label: "tiles.addSubtitle",
      explanation: "subtitles.addCue",
      icon: "plus",
      run: () => void editor.addSubtitleCue(null),
    },
    {
      label: "tiles.automaticSubtitles",
      explanation: "subtitles.transcribe",
      icon: "captions",
      run: () => (isTranscriptionDialogOpen = true),
    },
  ];
  const COLUMNS = 2;
  const TILE_PROPORTION = 1.6;
  const EVERY_CATEGORY = "all";

  const prefersLessMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  let isTranscriptionDialogOpen = $state(false);
  let kind = $state<TextChoice["kind"]>("template");
  let category = $state(EVERY_CATEGORY);

  interface TextTileItem {
    id: string;
    name: string;
    subject: TextTileSubject;
    cycle: TileCycleView | null;
  }

  const library = $derived(titleStyles.library);
  const templates = $derived<TextTileItem[]>(
    (library?.templates ?? [])
      .filter((template) => category === EVERY_CATEGORY || template.category === category)
      .map(({ id, cycle }) => ({ id, name: t(templateLabel(id)), subject: { kind: "template", id }, cycle })),
  );
  const effects = $derived<TextTileItem[]>(
    (library?.titleStyles.styles ?? [])
      .filter((style) => style.isBuiltIn)
      .map((style) => {
        const label = builtInStyleLabel(style);
        const subject: TextTileSubject = { kind: "titleStyle", name: style.name };
        return { id: style.name, name: label ? t(label) : style.name, subject, cycle: style.cycle ?? null };
      }),
  );
  const categories = $derived([
    { value: EVERY_CATEGORY, label: t("tiles.allTemplates") },
    ...(library?.templateCategories ?? []).map((id) => ({ value: id, label: t(templateCategoryLabel(id)) })),
  ]);
  /** The selected title's first words, which every tile then shows; empty without one. */
  const ownWords = $derived(firstTileWords(libraryTiles.title?.text?.text ?? ""));

  $effect(() => {
    void titleStyles.load();
  });

  $effect(() => libraryTiles.followWindow());

  $effect(() => {
    if (libraryTiles.areAtRest) {
      textTiles.pause();
    } else {
      textTiles.play();
    }
  });

  // Once the tiles that said the title's older words left the screen, they are not kept.
  $effect(() => {
    const words = ownWords;
    void tick().then(() => textTiles.sayWords(words));
  });

  // What was drawn is kept for the next time, within the player's memory.
  onDestroy(() => textTiles.pause());

  /** Asks for `.srt` files; each becomes a subtitle track. */
  async function importSubtitles(): Promise<void> {
    const selection = await open({
      title: t("dialog.importSubtitles"),
      multiple: true,
      directory: false,
      filters: [{ name: t("dialog.subtitleFiles"), extensions: SUBTITLE_FILE_EXTENSIONS }],
    });
    const filePaths = Array.isArray(selection) ? selection : typeof selection === "string" ? [selection] : [];
    for (const filePath of filePaths) {
      await editor.importSubtitleFile(filePath);
    }
  }
</script>

<div class="tab" role="tabpanel" aria-label={t("library.text")} data-text-tab>
  <div class="title-styles" role="group" aria-label={t("title.add")}>
    {#each TITLE_STYLES as style (style.style)}
      <button
        type="button"
        class="title-style {style.style}"
        title={t("title.styles")}
        onclick={() => void editor.addTitle(style.style)}
      >
        <span class="title-sample">{t(style.sample)}</span>
        <span class="title-name">{t(style.label)}</span>
      </button>
    {/each}
  </div>

  <h3><Icon name="captions" size={14} />{t("subtitles.title")}</h3>
  <div class="subtitle-actions">
    {#each SUBTITLE_ACTIONS as action (action.label)}
      <button type="button" title={t(action.explanation)} onclick={action.run}>
        <Icon name={action.icon} size={14} />{t(action.label)}
      </button>
    {/each}
  </div>

  <div class="kinds" role="group" aria-label={t("tiles.kinds")}>
    {#each KINDS as choice (choice.kind)}
      <button type="button" aria-pressed={kind === choice.kind} onclick={() => (kind = choice.kind)}>
        {t(choice.label)}
      </button>
    {/each}
  </div>
  {#if kind === "template"}
    <TileCategories
      label={t("tiles.categories")}
      options={categories}
      chosen={category}
      onChoose={(value) => (category = value)}
    />
  {/if}
  <p class="hint">{t(libraryTiles.title ? "tiles.changesTitle" : "tiles.addsText")}</p>
  <TileGrid
    label={t(kind === "template" ? "tiles.templates" : "tiles.effects")}
    items={kind === "template" ? templates : effects}
    columns={COLUMNS}
    aspectRatio={TILE_PROPORTION}
    hidesNames
    onChoose={(item) => void libraryTiles.chooseText({ kind, id: item.id })}
  >
    {#snippet tile(item, isPointed)}
      <TextTile
        subject={item.subject}
        text={ownWords || tileWords(item.name)}
        cycle={item.cycle}
        isStill={prefersLessMotion && !isPointed}
      />
    {/snippet}
  </TileGrid>
</div>

{#if isTranscriptionDialogOpen}
  <AutomaticSubtitlesDialog onClose={() => (isTranscriptionDialogOpen = false)} />
{/if}

<style>
  .tab {
    flex: 1;
    min-height: 0;
    overflow: auto;
    /* A short list keeps the size of the tiles: the longer one's are not drawn anew. */
    scrollbar-gutter: stable;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3) 6px var(--space-3) var(--space-3);
  }
  /* The tab scrolls: nothing in it is squeezed to fit. */
  .tab > :global(*) {
    flex: none;
  }
  .title-styles {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-2);
  }
  .title-style {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
    padding: 0;
    border: 0;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  .title-style:hover {
    color: var(--color-text);
  }
  .title-sample {
    height: 38px;
    display: grid;
    place-items: center;
    overflow: hidden;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: #000000;
    color: #ffffff;
    font-weight: var(--font-weight-semibold);
  }
  .title-style:hover .title-sample {
    border-color: var(--color-text);
  }
  .title-style.title .title-sample {
    font-size: var(--font-size-md);
  }
  .title-style.subtitle .title-sample {
    place-items: end center;
    padding-bottom: 5px;
    font-size: 8px;
  }
  .title-style.bigWord .title-sample {
    font-size: 20px;
  }
  .title-name {
    font-size: var(--font-size-xs);
    line-height: 1.25;
    text-align: center;
  }
  h3 {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }
  .subtitle-actions {
    display: flex;
    gap: var(--space-2);
  }
  /* As wide as their words ask: the longest French one fits in the narrowest panel. */
  .subtitle-actions button {
    flex: 1 1 auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    height: 42px;
    padding: 0 var(--space-1);
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-raised);
    color: var(--color-text);
    font-size: var(--font-size-xs);
    line-height: 1.2;
    cursor: pointer;
  }
  .subtitle-actions button:hover {
    background: var(--color-bg-hover);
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
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    line-height: 1.45;
    color: var(--color-text-muted);
  }
</style>

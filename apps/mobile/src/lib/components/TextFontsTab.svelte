<!-- A title's font: Kadr's own, each name drawn in its font. -->
<script lang="ts">
  import type { TextLibraryView } from "$desktop/api/types";
  import { fontCategoryLabel } from "$desktop/titles/textLibrary";

  import CategoryChips from "./CategoryChips.svelte";
  import TextTile from "./TextTile.svelte";
  import TileGrid from "./TileGrid.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  let { library }: { library: TextLibraryView } = $props();

  const tool = editorSession.title;
  let category = $state("all");

  const categories = $derived([
    { value: "all", label: translate("title.allFonts") },
    ...library.fontCategories.map((id) => ({ value: id, label: translateDesktopText(fontCategoryLabel(id)) })),
  ]);
  const items = $derived(
    library.fonts
      .filter((font) => category === "all" || font.categories.includes(category))
      .map((font) => ({ id: font.family, name: font.family })),
  );
</script>

<CategoryChips label={translate("title.categories")} options={categories} chosen={category} onChoose={(value) => (category = value)} />
<TileGrid
  label={translate("title.tab.fonts")}
  {items}
  chosen={tool.title?.text?.fontFamily ?? null}
  onChoose={(font) => void tool.change({ fontFamily: font.id })}
  columns={3}
  aspectRatio={2.3}
  hidesNames
>
  {#snippet tile(font)}
    <TextTile subject={{ kind: "font", family: font.id }} text={font.name} />
  {/snippet}
</TileGrid>

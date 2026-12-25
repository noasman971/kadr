<!--
  A title's templates: words that already move, in one tap. Each tile plays its
  own name (its words, size and place come with it; the title's words stay).
-->
<script lang="ts">
  import type { TextLibraryView } from "$desktop/api/types";
  import { templateCategoryLabel, templateLabel } from "$desktop/titles/textLibrary";
  import { tileWords } from "$desktop/titles/tileWords";

  import CategoryChips from "./CategoryChips.svelte";
  import TextTile from "./TextTile.svelte";
  import TileGrid from "./TileGrid.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  let { library }: { library: TextLibraryView } = $props();

  const tool = editorSession.title;
  let category = $state("all");

  const categories = $derived([
    { value: "all", label: translate("title.all") },
    ...library.templateCategories.map((id) => ({ value: id, label: translateDesktopText(templateCategoryLabel(id)) })),
  ]);
  const items = $derived(
    library.templates
      .filter((template) => category === "all" || template.category === category)
      .map((template) => ({ ...template, name: translateDesktopText(templateLabel(template.id)) })),
  );
</script>

<CategoryChips label={translate("title.categories")} options={categories} chosen={category} onChoose={(value) => (category = value)} />
<TileGrid
  label={translate("title.tab.templates")}
  {items}
  chosen={tool.chosen?.tab === "templates" ? tool.chosen.id : null}
  onChoose={(template) => void tool.chooseTemplate(template.id)}
  aspectRatio={1.15}
  hidesNames
>
  {#snippet tile(template)}
    <TextTile subject={{ kind: "template", id: template.id }} text={tileWords(template.name)} cycle={template.cycle} />
  {/snippet}
</TileGrid>

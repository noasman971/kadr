<!-- A title's lettering: Kadr's, each drawn on its own name; the first one takes it off. -->
<script lang="ts">
  import type { TextLibraryView } from "$desktop/api/types";
  import { tileWords } from "$desktop/titles/tileWords";
  import { builtInStyleLabel } from "$desktop/titles/titleStyleSettings";

  import NoneMark from "./NoneMark.svelte";
  import TextTile from "./TextTile.svelte";
  import TileGrid from "./TileGrid.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  let { library }: { library: TextLibraryView } = $props();

  const tool = editorSession.title;
  const NONE = "none";

  const text = $derived(tool.title?.text ?? null);
  const isPlain = $derived(!text || !(text.outline || text.shadow || text.glow || text.background));
  const chosen = $derived(tool.chosen?.tab === "effects" ? tool.chosen.id : isPlain ? NONE : null);

  const items = $derived([
    { id: NONE, name: translate("title.noEffect"), cycle: null },
    ...library.titleStyles.styles
      .filter((style) => style.isBuiltIn)
      .map((style) => {
        const label = builtInStyleLabel(style);
        return { id: style.name, name: label ? translateDesktopText(label) : style.name, cycle: style.cycle ?? null };
      }),
  ]);
</script>

<div class="effects">
  <TileGrid
    label={translate("title.tab.effects")}
    {items}
    {chosen}
    onChoose={(effect) => void tool.chooseEffect(effect.id === NONE ? null : effect.id)}
    aspectRatio={1.15}
    hidesNames
  >
    {#snippet tile(effect)}
      {#if effect.id === NONE}
        <NoneMark />
      {:else}
        <TextTile subject={{ kind: "titleStyle", name: effect.id }} text={tileWords(effect.name)} cycle={effect.cycle} />
      {/if}
    {/snippet}
  </TileGrid>
</div>

<style>
  .effects {
    padding-top: 12px;
  }
</style>

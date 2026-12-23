<!--
  A choice of font for titles and subtitles: Kadr's own fonts first, by
  category (they look the same on every computer and phone), then those of this
  computer. A font this computer lacks (a project from elsewhere) stays first in
  the list, so that the choice shown is always the clip's.
-->
<script lang="ts">
  import { t } from "../../i18n/i18n.svelte";
  import { titleStyles } from "../../state/titleStyles.svelte";
  import { fontsByCategory } from "../../titles/textLibrary";

  interface Props {
    value: string;
    onChoose: (family: string) => void;
  }

  let { value, onChoose }: Props = $props();

  const ownFonts = $derived(titleStyles.library ? fontsByCategory(titleStyles.library) : []);
  const installedFonts = $derived(titleStyles.installedFonts ?? []);
  const isListed = $derived(
    installedFonts.includes(value) || ownFonts.some((group) => group.items.some((font) => font.family === value)),
  );

  $effect(() => {
    void titleStyles.load();
  });
</script>

<select {value} onchange={(event) => onChoose(event.currentTarget.value)}>
  {#if !isListed}
    <option {value}>{value}</option>
  {/if}
  {#each ownFonts as group (group.id)}
    <optgroup label={t(group.label)}>
      {#each group.items as font (font.family)}
        <option value={font.family}>{font.family}</option>
      {/each}
    </optgroup>
  {/each}
  {#if installedFonts.length > 0}
    <optgroup label={t("font.group.installed")}>
      {#each installedFonts as family (family)}
        <option value={family}>{family}</option>
      {/each}
    </optgroup>
  {/if}
</select>

<style>
  select {
    height: 28px;
    min-width: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    padding: 0 6px;
  }
</style>

<!--
  The transition styles as options of a <select>, grouped by category
  (`transitions/transitions.ts`).
-->
<script lang="ts">
  import { t } from "../../i18n/i18n.svelte";
  import { TRANSITION_CATEGORIES } from "../../transitions/transitions";
</script>

{#each TRANSITION_CATEGORIES as { category, kinds } (category)}
  <optgroup label={t(`transitions.category.${category}`)}>
    {#each kinds as kind (kind)}
      <option value={kind}>{t(`transitions.kind.${kind}`)}</option>
    {/each}
  </optgroup>
{/each}

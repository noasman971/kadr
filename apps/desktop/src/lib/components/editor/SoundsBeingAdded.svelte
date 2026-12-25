<!--
  The sounds being added whose row is no longer in the list (another search was
  made meanwhile): each one can still be stopped, or go on after its download
  broke. Under the list of the Sounds tab, always in sight.
-->
<script lang="ts">
  import { t } from "../../i18n/i18n.svelte";
  import type { SoundAddition } from "../../state/soundSearch.svelte";
  import { soundSearch } from "../../state/soundSearch.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import DownloadRing from "./DownloadRing.svelte";

  interface Props {
    additions: SoundAddition[];
  }

  let { additions }: Props = $props();
</script>

<ul aria-label={t("sounds.adding")}>
  {#each additions as addition (addition.sound.id)}
    <li>
      <div class="words">
        <span class="title" title={addition.sound.title}>{addition.sound.title}</span>
        <span class="details">{t(addition.hasStopped ? "error.soundDownloadStopped" : "sounds.downloading")}</span>
      </div>
      {#if addition.hasStopped}
        <button type="button" class="continue" onclick={() => soundSearch.toggleAdding(addition.sound)}>
          {t("sounds.continue")}
        </button>
        <IconButton label={t("sounds.giveUp")} size="small" onclick={() => soundSearch.giveUpAdding(addition.sound.id)}>
          <Icon name="close" size={14} />
        </IconButton>
      {:else}
        <IconButton
          label={t("sounds.stopDownload")}
          size="small"
          onclick={() => soundSearch.toggleAdding(addition.sound)}
        >
          <DownloadRing progress={addition.progress} />
        </IconButton>
      {/if}
    </li>
  {/each}
</ul>

<style>
  ul {
    flex: none;
    max-height: 132px;
    margin: 0;
    padding: var(--space-1) var(--space-3);
    border-top: 1px solid var(--color-border);
    overflow: auto;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 4px 0;
  }
  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .title {
    overflow: hidden;
    font-size: var(--font-size-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .details {
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
  }
  .continue {
    flex: none;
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
</style>

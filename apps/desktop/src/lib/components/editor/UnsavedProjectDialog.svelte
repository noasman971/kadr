<!--
  Asked when the user leaves a project whose last changes could not be saved, for
  the home screen or by closing the window (docs/ux.md, "Edge states"): save it
  elsewhere, leave without them, or stay.
-->
<script lang="ts">
  import { t } from "../../i18n/i18n.svelte";
  import { leaving, type UnsavedQuestion } from "../../state/leaving.svelte";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";

  interface Props {
    question: UnsavedQuestion;
  }

  let { question }: Props = $props();
</script>

<Dialog title={t("unsaved.title")} widthInPixels={620} onClose={() => leaving.stay()}>
  <p>{question.failure.message}</p>
  <p class="consequence">{t("unsaved.consequence")}</p>
  <p class="details">{question.failure.details}</p>

  {#snippet footer()}
    <Button variant="danger" onclick={() => leaving.leaveWithoutSaving()}>
      {t(question.destination === "home" ? "unsaved.leave" : "unsaved.closeWindow")}
    </Button>
    <span class="spacer"></span>
    <Button onclick={() => leaving.stay()}>{t("unsaved.stay")}</Button>
    <Button variant="primary" onclick={() => leaving.saveElsewhereAndLeave()}>{t("unsaved.saveElsewhere")}</Button>
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0 0 var(--space-3);
  }
  .consequence {
    color: var(--color-text-secondary);
  }
  .details {
    margin-bottom: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  .spacer {
    flex: 1;
  }
</style>

<!--
  The words of a subtitle cue (phase 9i), opened by tapping the selected cue
  again or the hint's button. *Save* sends them to the cue the sheet was opened
  on, in the project it was opened in (`editorSession.cueWords`); nothing is
  sent when the sheet closes otherwise, so no blur or removal sends half-typed
  words. Line breaks are kept, and `<i>` and `<b>` mark italic and bold, as on
  the computer.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";

  import BottomSheet from "./BottomSheet.svelte";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { followKeyboard, keyboardSpace } from "../state/keyboardSpace.svelte";

  /** The words when the sheet opened: the sheet keeps them even if the session's state changes while it closes. */
  const wordsAtOpening = untrack(() => editorSession.cueWords?.text ?? "");
  let draft = $state(wordsAtOpening);
  let field: HTMLTextAreaElement | undefined = $state();

  const canSave = $derived(draft.trim() !== "" && draft !== wordsAtOpening);

  onMount(() => {
    const stopFollowing = followKeyboard();
    field?.focus();
    return stopFollowing;
  });

  function save(): void {
    void editorSession.saveCueWords(draft);
  }
</script>

<BottomSheet title={translate("cue.title")} onClose={() => editorSession.closeCueWords()} keyboard={keyboardSpace}>
  <div class="cue">
    <label class="field">
      <span>{translate("cue.words")}</span>
      <textarea bind:this={field} bind:value={draft} rows="3" enterkeyhint="done"></textarea>
    </label>
    <p class="hint">{translate("cue.hint")}</p>
    <div class="actions">
      <button class="secondary" type="button" onclick={() => editorSession.closeCueWords()}>
        {translate("cue.cancel")}
      </button>
      <button class="primary" type="button" disabled={!canSave} onclick={save}>
        {translate("cue.save")}
      </button>
    </div>
  </div>
</BottomSheet>

<style>
  .cue {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  textarea {
    min-height: 88px;
    padding: 10px 12px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
    resize: none;
  }

  .hint {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  button {
    min-height: var(--touch-target);
    border: none;
    border-radius: var(--control-radius);
    font-weight: 600;
  }

  button:disabled {
    opacity: 0.35;
  }

  .primary {
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .secondary {
    background: var(--color-bg-active);
  }
</style>

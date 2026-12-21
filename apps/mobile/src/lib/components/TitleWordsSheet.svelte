<!--
  A title's words (phase 9l, decision record 0150): a new title's, with the
  kind it starts as (title, subtitle, big word), or the selected title's.
  *Add* or *Save* sends them for the title and the project the sheet was
  opened on (`titleTool.svelte.ts`); closing it otherwise sends nothing.
  A new line starts a second line on the picture.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";

  import type { TitleStyle } from "$desktop/api/types";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.title;
  /** Whether the sheet makes a new title; kept from the opening, since the tool's state changes as it closes. */
  const isNew = untrack(() => tool.sheet === "newTitle");
  const wordsAtOpening = untrack(() => (isNew ? "" : (tool.title?.text?.text ?? "")));
  let draft = $state(wordsAtOpening);
  let kind = $state<TitleStyle>("title");
  let field: HTMLTextAreaElement | undefined = $state();

  const KINDS: Array<{ value: TitleStyle; label: string }> = [
    { value: "title", label: translate("title.kind.title") },
    { value: "subtitle", label: translate("title.kind.subtitle") },
    { value: "bigWord", label: translate("title.kind.bigWord") },
  ];

  const canSave = $derived(draft.trim() !== "" && draft !== wordsAtOpening);

  onMount(() => {
    field?.focus();
  });

  function save(): void {
    void (isNew ? tool.addTitle(draft, kind) : tool.saveWords(draft));
  }
</script>

<BottomSheet title={translate(isNew ? "title.new" : "title.words")} onClose={() => tool.close()}>
  <div class="words">
    <label class="field">
      <span>{translate("title.words")}</span>
      <textarea bind:this={field} bind:value={draft} rows="3" placeholder={translate("title.placeholder")}></textarea>
    </label>
    <p class="hint">{translate("title.wordsHint")}</p>
    {#if isNew}
      <div class="setting">
        <span class="label">{translate("title.kind")}</span>
        <ChoiceChips label={translate("title.kind")} options={KINDS} chosen={kind} onChoose={(value) => (kind = value)} />
      </div>
    {/if}
    <div class="actions">
      <button class="secondary" type="button" onclick={() => tool.close()}>
        {translate("title.cancel")}
      </button>
      <button class="primary" type="button" disabled={!canSave} onclick={save}>
        {translate(isNew ? "title.add" : "title.save")}
      </button>
    </div>
  </div>
</BottomSheet>

<style>
  .words {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .field,
  .setting {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .label {
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  textarea {
    min-height: 88px;
    padding: 10px 12px;
    border: 1px solid var(--color-border, var(--color-bg-active));
    border-radius: 12px;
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

  .actions button {
    min-height: var(--touch-target);
    border: none;
    border-radius: 12px;
    font-weight: 600;
  }

  .actions button:disabled {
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

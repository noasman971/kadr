<!--
  A project of the home screen (phase 9r, decision record 0144): its name,
  changed with *Rename*, and *Delete*, asked twice since nothing brings the
  project back. The videos it uses and its exports stay.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";

  import BottomSheet from "./BottomSheet.svelte";
  import Icon from "./Icon.svelte";
  import type { ProjectSummary } from "../api/editorBackend";
  import { LONGEST_PROJECT_NAME, isProjectName } from "../editing/projectNames";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { followKeyboard, keyboardSpace } from "../state/keyboardSpace.svelte";

  interface Props {
    project: ProjectSummary;
    onClose: () => void;
  }

  let { project, onClose }: Props = $props();

  /** The project the sheet opened on: the list may change under it. */
  const opened = untrack(() => project);
  let name = $state(opened.name);
  let isConfirming = $state(false);

  onMount(followKeyboard);

  const hasRefusedLetters = $derived(name.trim() !== "" && !isProjectName(name));
  const canRename = $derived(isProjectName(name) && name.trim() !== opened.name && !editorSession.isBusy);

  async function rename(): Promise<void> {
    if (canRename && (await editorSession.renameProject(opened.fileName, name.trim()))) {
      onClose();
    }
  }

  async function remove(): Promise<void> {
    if (await editorSession.deleteProject(opened.fileName)) {
      onClose();
    }
  }
</script>

<BottomSheet dims title={opened.name} {onClose} keyboard={keyboardSpace}>
  <div class="project-sheet">
    {#if editorSession.failure}
      <p class="failure" role="alert">{editorSession.failure}</p>
    {/if}
    {#if isConfirming}
      <p class="question">{translate("project.deleteQuestion", { name: opened.name })}</p>
      <p class="hint">{translate("project.deleteHint")}</p>
      <div class="actions">
        <button class="secondary" type="button" onclick={() => (isConfirming = false)}>{translate("project.keep")}</button>
        <button class="danger" type="button" disabled={editorSession.isBusy} onclick={remove}>
          {translate("project.deleteForGood")}
        </button>
      </div>
    {:else}
      <label class="field">
        <span>{translate("project.name")}</span>
        <input
          type="text"
          bind:value={name}
          maxlength={LONGEST_PROJECT_NAME}
          enterkeyhint="done"
          autocomplete="off"
          aria-invalid={hasRefusedLetters}
        />
      </label>
      {#if hasRefusedLetters}
        <p class="hint" role="status">{translate("project.nameRefused")}</p>
      {/if}
      <button class="primary" type="button" disabled={!canRename} onclick={rename}>{translate("project.rename")}</button>
      <button class="delete" type="button" onclick={() => (isConfirming = true)}>
        <Icon name="trash" size={20} />
        {translate("project.delete")}
      </button>
    {/if}
  </div>
</BottomSheet>

<style>
  .project-sheet {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  input {
    min-height: var(--touch-target);
    padding: 0 12px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  .question {
    margin: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .hint {
    margin: 0;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }

  .failure {
    margin: 0;
    color: var(--color-danger);
  }

  .actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: var(--touch-target);
    border: none;
    border-radius: var(--control-radius);
    font: inherit;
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
    color: var(--color-text);
  }

  .delete {
    background: none;
    color: var(--color-danger);
  }

  .danger {
    background: var(--color-danger);
    color: var(--color-bg-app);
  }
</style>

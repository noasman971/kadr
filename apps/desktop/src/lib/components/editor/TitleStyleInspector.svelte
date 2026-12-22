<!--
  The inspector's Style section for a title (docs/ux.md, "Style a title"):
  text templates (looks that move, decision record 0155), named styles (Kadr's
  and the user's, decision record 0091), bold, italic, underline, letter case,
  spacing, and the outline, shadow, glow and box. Every finished change is one
  edit, so one undo step; requests name only what changes.

  Like `ClipInspector`, it edits one title for its whole life: changes name the
  clip by the id it had when the section was created, in the project it was
  created on, and read the title's settings from that project when they are
  sent, never from `clip` (a field can commit while the section is being
  removed, when `clip` is already another item or another project's).
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { ClipView, EffectChange, LetterCase, TextChanges, TextEffectName, TextEffectViews, TextView } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import { titleStyles } from "../../state/titleStyles.svelte";
  import { withHexAlpha } from "../../subtitles/subtitleSettings";
  import { templateLabel, templatesByCategory } from "../../titles/textLibrary";
  import {
    builtInStyleLabel,
    faceButtonLabel,
    fontFaceNotes,
    opacityPercentOf,
    savedStyleNamed,
    styleNameProblem,
    withOpacityPercent,
  } from "../../titles/titleStyleSettings";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  const clipId = untrack(() => clip.id);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  const CASES: Array<{ value: LetterCase; label: MessageKey }> = [
    { value: "asTyped", label: "titleStyle.caseAsTyped" },
    { value: "uppercase", label: "titleStyle.caseUppercase" },
    { value: "lowercase", label: "titleStyle.caseLowercase" },
    { value: "titleCase", label: "titleStyle.caseTitle" },
  ];
  const EFFECTS: Array<{ name: TextEffectName; label: MessageKey; hint: MessageKey }> = [
    { name: "outline", label: "titleStyle.outline", hint: "titleStyle.outlineHint" },
    { name: "shadow", label: "titleStyle.shadow", hint: "titleStyle.shadowHint" },
    { name: "glow", label: "titleStyle.glow", hint: "titleStyle.glowHint" },
    { name: "background", label: "titleStyle.background", hint: "titleStyle.backgroundHint" },
  ];

  /** The title's words and style as the project has them now, or `undefined` once it is gone. */
  function currentText(): TextView | undefined {
    return editor.clipOfOpening(openingIdentity, clipId)?.text ?? undefined;
  }

  function setText(changes: TextChanges): void {
    if (currentText()) {
      void editor.edit({ type: "setClipText", clipId, changes }, openingIdentity);
    }
  }

  function setEffect<Name extends TextEffectName>(name: Name, change: EffectChange<TextEffectViews[Name]>): void {
    setText({ [name]: change } as TextChanges);
  }

  /** A colour picked for an effect, with the opacity the effect has now. */
  function setEffectColor(name: TextEffectName, pickedColor: string): void {
    const current = currentText()?.[name];
    if (current) {
      setEffect(name, { color: withHexAlpha(pickedColor, current.color) });
    }
  }

  function setEffectOpacity(name: TextEffectName, percent: number): void {
    const current = currentText()?.[name];
    if (current) {
      setEffect(name, { color: withOpacityPercent(current.color, percent) });
    }
  }

  function toggle(part: "bold" | "italic" | "underline"): void {
    const current = currentText();
    if (!current) {
      return;
    }
    const changes: TextChanges =
      part === "bold"
        ? { bold: !current.isBold }
        : part === "italic"
          ? { italic: !current.isItalic }
          : { underline: !current.isUnderlined };
    setText(changes);
  }

  // ----- Templates -----

  const templateGroups = $derived(titleStyles.library ? templatesByCategory(titleStyles.library) : []);

  $effect(() => {
    void titleStyles.load();
  });

  function applyChosenTemplate(event: Event & { currentTarget: HTMLSelectElement }): void {
    const templateId = event.currentTarget.value;
    event.currentTarget.value = "";
    if (templateId !== "" && currentText()) {
      void editor.edit({ type: "applyTextTemplate", clipId, templateId }, openingIdentity);
    }
  }

  // ----- Named styles -----

  const styles = $derived(titleStyles.view);
  const builtInStyles = $derived(styles?.styles.filter((style) => style.isBuiltIn) ?? []);
  const savedStyles = $derived(styles?.styles.filter((style) => !style.isBuiltIn) ?? []);

  let isNaming = $state(false);
  let styleName = $state("");
  let nameField: HTMLInputElement | undefined = $state();
  const nameProblem = $derived(styleNameProblem(styleName));
  const styleToReplace = $derived(savedStyleNamed(styles, styleName));

  $effect(() => {
    void titleStyles.refresh();
  });

  $effect(() => {
    if (isNaming && nameField) {
      nameField.focus();
    }
  });

  function applyChosenStyle(event: Event & { currentTarget: HTMLSelectElement }): void {
    const name = event.currentTarget.value;
    event.currentTarget.value = "";
    if (name !== "" && currentText()) {
      void titleStyles.apply(clipId, name, openingIdentity);
    }
  }

  function startNaming(): void {
    styleName = "";
    isNaming = true;
    void titleStyles.refresh();
  }

  async function saveStyle(): Promise<void> {
    if (styleNameProblem(styleName) !== null || !currentText()) {
      return;
    }
    if (await titleStyles.save(clipId, styleName, openingIdentity)) {
      isNaming = false;
    }
  }

  function handleNameKeydown(event: KeyboardEvent): void {
    // Typing a name is not using shortcuts.
    event.stopPropagation();
    if (event.key === "Enter") {
      event.preventDefault();
      void saveStyle();
    } else if (event.key === "Escape") {
      isNaming = false;
    }
  }

  // ----- The font's faces -----

  const fontFamily = $derived(clip.text?.fontFamily ?? "");
  const faces = $derived(titleStyles.facesOf(fontFamily));

  $effect(() => {
    void titleStyles.loadFontFaces(fontFamily);
  });
</script>

{#if clip.text}
  {@const text = clip.text}
  {@const notes = fontFaceNotes(faces, text.isBold, text.isItalic)}
  <section class="section">
    <div class="section-head"><h3>{t("titleStyle.section")}</h3></div>

    <label class="row" title={t("textTemplate.hint")}>
      <span>{t("textTemplate.template")}</span>
      <select value="" onchange={applyChosenTemplate} aria-label={t("textTemplate.apply")}>
        <option value="" disabled>{t("textTemplate.choose")}</option>
        {#each templateGroups as group (group.id)}
          <optgroup label={t(group.label)}>
            {#each group.items as template (template.id)}
              <option value={template.id}>{t(templateLabel(template.id))}</option>
            {/each}
          </optgroup>
        {/each}
      </select>
    </label>

    <label class="row">
      <span>{t("titleStyle.preset")}</span>
      <select value="" onchange={applyChosenStyle} aria-label={t("titleStyle.applyPreset")}>
        <option value="" disabled>{t("titleStyle.choosePreset")}</option>
        <optgroup label={t("titleStyle.builtInGroup")}>
          {#each builtInStyles as style (style.name)}
            {@const label = builtInStyleLabel(style)}
            <option value={style.name}>{label ? t(label) : style.name}</option>
          {/each}
        </optgroup>
        {#if savedStyles.length > 0}
          <optgroup label={t("titleStyle.savedGroup")}>
            {#each savedStyles as style (style.name)}
              <option value={style.name}>{style.name}</option>
            {/each}
          </optgroup>
        {/if}
      </select>
    </label>
    {#if styles?.problem}
      <p class="hint warning">{t("titleStyle.savedUnreadable")}</p>
    {:else if styles && styles.unreadableCount > 0}
      <p class="hint">{t("titleStyle.savedFromNewerKadr", { count: styles.unreadableCount })}</p>
    {/if}

    {#if isNaming}
      <div class="name-row">
        <input
          bind:this={nameField}
          bind:value={styleName}
          type="text"
          maxlength={80}
          placeholder={t("titleStyle.namePlaceholder")}
          aria-label={t("titleStyle.name")}
          onkeydown={handleNameKeydown}
        />
        <Button variant="primary" disabled={nameProblem !== null} onclick={() => void saveStyle()}>
          {styleToReplace ? t("titleStyle.replace") : t("titleStyle.save")}
        </Button>
        <Button variant="ghost" onclick={() => (isNaming = false)}>{t("titleStyle.cancel")}</Button>
      </div>
      {#if nameProblem && styleName.trim() !== ""}
        <p class="hint warning">{t(nameProblem)}</p>
      {:else if styleToReplace}
        <p class="hint">{t("titleStyle.willReplace", { name: styleToReplace.name })}</p>
      {/if}
    {:else}
      <div class="buttons-row">
        <Button onclick={startNaming}>{t("titleStyle.saveCurrent")}</Button>
      </div>
    {/if}

    {#if savedStyles.length > 0}
      <details>
        <summary>{t("titleStyle.savedStyles", { count: savedStyles.length })}</summary>
        <ul class="saved-list">
          {#each savedStyles as style (style.name)}
            <li>
              <span class="saved-name" title={style.name}>{style.name}</span>
              <IconButton size="small" label={t("titleStyle.deleteSaved", { name: style.name })} onclick={() => void titleStyles.delete(style.name)}>
                <Icon name="trash" size={14} />
              </IconButton>
            </li>
          {/each}
        </ul>
      </details>
    {/if}

    <div class="row">
      <span>{t("titleStyle.letters")}</span>
      <div class="segmented" role="group" aria-label={t("titleStyle.letters")}>
        <button type="button" class="face bold" aria-pressed={text.isBold} title={t(faceButtonLabel(faces, "bold"))} aria-label={t(faceButtonLabel(faces, "bold"))} onclick={() => toggle("bold")}>B</button>
        <button type="button" class="face italic" aria-pressed={text.isItalic} title={t(faceButtonLabel(faces, "italic"))} aria-label={t(faceButtonLabel(faces, "italic"))} onclick={() => toggle("italic")}>I</button>
        <button type="button" class="face underline" aria-pressed={text.isUnderlined} title={t("titleStyle.underline")} aria-label={t("titleStyle.underline")} onclick={() => toggle("underline")}>U</button>
      </div>
    </div>
    {#each notes as note (note)}
      <p class="hint">{t(note, { font: text.fontFamily })}</p>
    {/each}
    <label class="row">
      <span>{t("titleStyle.case")}</span>
      <select value={text.letterCase} onchange={(event) => setText({ letterCase: event.currentTarget.value as LetterCase })}>
        {#each CASES as letterCase (letterCase.value)}
          <option value={letterCase.value}>{t(letterCase.label)}</option>
        {/each}
      </select>
    </label>
    <NumberField label={t("titleStyle.letterSpacing")} unit="px" step={1} decimals={1} min={-200} max={1000} value={text.letterSpacing} onCommit={(letterSpacing) => setText({ letterSpacing })} />
    <NumberField label={t("titleStyle.lineSpacing")} unit="×" step={0.05} decimals={2} min={0.5} max={4} value={text.lineSpacing} onCommit={(lineSpacing) => setText({ lineSpacing })} />

    {#each EFFECTS as effect (effect.name)}
      {@const settings = text[effect.name]}
      <div class="effect">
        <label class="effect-toggle" title={t(effect.hint)}>
          <input type="checkbox" checked={settings !== null} onchange={(event) => setEffect(effect.name, { enabled: event.currentTarget.checked })} />
          <span>{t(effect.label)}</span>
        </label>
        {#if settings}
          <div class="effect-body">
            <label class="row">
              <span>{t("titleStyle.color")}</span>
              <input type="color" value={settings.color.slice(0, 7)} onchange={(event) => setEffectColor(effect.name, event.currentTarget.value)} />
            </label>
            {#if effect.name !== "glow"}
              <NumberField label={t("titleStyle.opacity")} unit="%" min={0} max={100} value={opacityPercentOf(settings.color)} onCommit={(percent) => setEffectOpacity(effect.name, percent)} />
            {/if}
            {#if text.outline && effect.name === "outline"}
              <NumberField label={t("titleStyle.outlineWidth")} unit="px" step={0.5} decimals={1} min={0.1} max={200} value={text.outline.width} onCommit={(width) => setEffect("outline", { width })} />
            {:else if text.shadow && effect.name === "shadow"}
              <NumberField label={t("titleStyle.offsetX")} unit="px" step={1} decimals={1} min={-1000} max={1000} value={text.shadow.offsetX} onCommit={(offsetX) => setEffect("shadow", { offsetX })} />
              <NumberField label={t("titleStyle.offsetY")} unit="px" step={1} decimals={1} min={-1000} max={1000} value={text.shadow.offsetY} onCommit={(offsetY) => setEffect("shadow", { offsetY })} />
              <NumberField label={t("titleStyle.softness")} unit="px" step={1} decimals={1} min={0} max={500} value={text.shadow.softness} onCommit={(softness) => setEffect("shadow", { softness })} />
            {:else if text.glow && effect.name === "glow"}
              <NumberField label={t("titleStyle.glowRadius")} unit="px" step={1} decimals={1} min={0.5} max={500} value={text.glow.radius} onCommit={(radius) => setEffect("glow", { radius })} />
              <NumberField label={t("titleStyle.glowStrength")} unit="%" min={0} max={100} value={text.glow.strength * 100} onCommit={(percent) => setEffect("glow", { strength: percent / 100 })} />
            {:else if text.background && effect.name === "background"}
              <NumberField label={t("titleStyle.padding")} unit="px" step={1} decimals={1} min={0} max={1000} value={text.background.padding} onCommit={(padding) => setEffect("background", { padding })} />
              <NumberField label={t("titleStyle.cornerRadius")} unit="px" step={1} decimals={1} min={0} max={1000} value={text.background.cornerRadius} onCommit={(cornerRadius) => setEffect("background", { cornerRadius })} />
            {/if}
          </div>
        {/if}
      </div>
    {/each}
  </section>
{/if}

<style>
  .section {
    padding: var(--space-3);
    border-bottom: 1px solid var(--color-border);
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 24px;
  }
  h3 {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-muted);
    line-height: 1.45;
  }
  .hint.warning {
    color: var(--color-warning);
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 140px;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .row > span:first-child {
    color: var(--color-text-secondary);
  }
  select,
  .name-row input {
    height: 28px;
    min-width: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    padding: 0 6px;
    font: inherit;
  }
  input[type="color"] {
    width: 100%;
    height: 28px;
    padding: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: transparent;
  }
  .name-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: var(--space-1);
    align-items: center;
  }
  .buttons-row {
    display: flex;
    justify-content: flex-end;
  }
  details summary {
    cursor: pointer;
    font-size: var(--font-size-sm);
    color: var(--color-text-secondary);
  }
  .saved-list {
    list-style: none;
    margin: var(--space-1) 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .saved-list li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .saved-name {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .segmented {
    display: flex;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .segmented button {
    flex: 1;
    min-height: 28px;
    padding: 0 6px;
    border: 0;
    border-right: 1px solid var(--color-border);
    background: var(--color-bg-inset);
    color: var(--color-text-secondary);
    cursor: pointer;
    font-family: Georgia, "Times New Roman", serif;
    font-size: var(--font-size-md);
  }
  .segmented button:last-child {
    border-right: 0;
  }
  .segmented button[aria-pressed="true"] {
    background: var(--color-accent-soft);
    color: var(--color-text);
  }
  .face.bold {
    font-weight: 700;
  }
  .face.italic {
    font-style: italic;
  }
  .face.underline {
    text-decoration: underline;
  }
  .effect {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .effect-toggle {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
    cursor: pointer;
  }
  .effect-toggle input {
    accent-color: var(--color-accent);
  }
  .effect-body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-left: var(--space-4);
  }
</style>

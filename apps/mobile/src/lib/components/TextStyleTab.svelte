<!--
  A title's style by hand: ready looks to start from, then its letters,
  outline, glow, shadow and background, each a colour and a few sliders that
  show on the preview as they move.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { LetterCase, TextAlignment, TextChanges, TextView } from "$desktop/api/types";
  import type { IconName } from "$desktop/ui/icons";

  import CategoryChips from "./CategoryChips.svelte";
  import ColorRow from "./ColorRow.svelte";
  import Icon from "./Icon.svelte";
  import NoneMark from "./NoneMark.svelte";
  import ReadyLookMark from "./ReadyLookMark.svelte";
  import Slider from "./Slider.svelte";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { LARGEST_TITLE_SIZE_FRACTION, SMALLEST_TITLE_SIZE_FRACTION } from "../state/titleTool.svelte";
  import {
    changesOfLook,
    colorChange,
    colorOfPart,
    hasAlready,
    READY_LOOKS,
    STYLE_PARTS,
    STYLE_SLIDERS,
    type StylePart,
  } from "../titles/titleStyle";

  const tool = editorSession.title;
  let part = $state<StylePart>("text");

  const canvasHeight = $derived(editorSession.view?.settings.canvasHeight ?? 1080);

  /** What a title not added yet will look like (`editing/titles.rs`): the settings show it. */
  const newText = $derived<TextView>({
    text: "",
    fontFamily: "Inter",
    fontSize: Math.round(canvasHeight * 0.09),
    color: "#FFFFFFFF",
    alignment: "center",
    isBold: false,
    isItalic: false,
    isUnderlined: false,
    letterCase: "asTyped",
    letterSpacing: 0,
    lineSpacing: 1,
    outline: null,
    shadow: null,
    glow: null,
    background: null,
  });
  const text = $derived(tool.title?.text ?? newText);
  const hasTitle = $derived(tool.title !== null);

  const PARTS = STYLE_PARTS.map((value) => ({ value, label: translate(`title.part.${value}`) }));
  const color = $derived(colorOfPart(text, part));
  const chosenLook = $derived(READY_LOOKS.find((look) => hasAlready(text, changesOfLook(look, text.fontSize)))?.id ?? null);

  const smallest = $derived(Math.round(canvasHeight * SMALLEST_TITLE_SIZE_FRACTION));
  const largest = $derived(Math.max(Math.round(canvasHeight * LARGEST_TITLE_SIZE_FRACTION), Math.round(text.fontSize)));

  const FACES = [
    { name: "bold", view: "isBold", letter: "B", label: translateDesktopText("titleStyle.bold") },
    { name: "italic", view: "isItalic", letter: "I", label: translateDesktopText("titleStyle.italic") },
    { name: "underline", view: "isUnderlined", letter: "U", label: translateDesktopText("titleStyle.underline") },
  ] as const;
  const ALIGNMENTS: Array<{ value: TextAlignment; icon: IconName; label: string }> = [
    { value: "left", icon: "alignLeft", label: translateDesktopText("inspector.alignLeft") },
    { value: "center", icon: "alignCenter", label: translateDesktopText("inspector.alignCenter") },
    { value: "right", icon: "alignRight", label: translateDesktopText("inspector.alignRight") },
  ];
  const CASES: Array<{ value: LetterCase; letters: string; label: string }> = [
    { value: "uppercase", letters: "AA", label: translateDesktopText("titleStyle.caseUppercase") },
    { value: "lowercase", letters: "aa", label: translateDesktopText("titleStyle.caseLowercase") },
    { value: "titleCase", letters: "Aa", label: translateDesktopText("titleStyle.caseTitle") },
  ];

  function change(changes: TextChanges): void {
    void tool.change(changes);
  }

  function tryColor(chosen: string): void {
    tool.sliderMoved(0);
    if (hasTitle) {
      editorSession.tryOut(() => tool.change(colorChange(text, part, chosen)));
    }
  }

  function chooseColor(chosen: string | null): void {
    tool.sliderMoved(null);
    const changes = colorChange(text, part, chosen);
    if (hasAlready(text, changes)) {
      editorSession.dropTrial();
    } else {
      change(changes);
    }
  }

  // Its chosen look starts in sight.
  let looks: HTMLElement | undefined = $state();
  $effect(() => {
    if (looks) {
      untrack(() => looks?.querySelector(".chosen")?.scrollIntoView({ inline: "center", block: "nearest" }));
    }
  });
</script>

<div class="looks" role="radiogroup" aria-label={translate("title.looks")} bind:this={looks}>
  {#each READY_LOOKS as look, index (look.id)}
    <button
      type="button"
      role="radio"
      aria-checked={chosenLook === look.id}
      aria-label={translate(`title.look.${look.id}`)}
      class:chosen={chosenLook === look.id}
      onclick={() => void tool.chooseLook(look)}
    >
      {#if index === 0}
        <NoneMark />
      {:else}
        <ReadyLookMark {look} />
      {/if}
    </button>
  {/each}
</div>

<CategoryChips label={translate("title.part")} options={PARTS} chosen={part} onChoose={(value) => (part = value)} />

{#key part}
  <ColorRow label={translate("title.color")} {color} hasNone={part !== "text"} onTry={tryColor} onChoose={chooseColor} />

  {#if part === "text"}
    <div class="buttons">
      <div class="group">
        {#each FACES as face (face.name)}
          <button
            type="button"
            class="face {face.name}"
            class:on={text[face.view]}
            aria-pressed={text[face.view]}
            aria-label={face.label}
            onclick={() => change({ [face.name]: !text[face.view] })}
          >
            {face.letter}
          </button>
        {/each}
      </div>
      <div class="group" role="radiogroup" aria-label={translateDesktopText("inspector.alignment")}>
        {#each ALIGNMENTS as alignment (alignment.value)}
          <button
            type="button"
            role="radio"
            class:on={text.alignment === alignment.value}
            aria-checked={text.alignment === alignment.value}
            aria-label={alignment.label}
            onclick={() => change({ alignment: alignment.value })}
          >
            <Icon name={alignment.icon} size={18} />
          </button>
        {/each}
      </div>
      <div class="group">
        {#each CASES as letterCase (letterCase.value)}
          {@const isOn = text.letterCase === letterCase.value}
          <button
            type="button"
            class:on={isOn}
            aria-pressed={isOn}
            aria-label={letterCase.label}
            onclick={() => change({ letterCase: isOn ? "asTyped" : letterCase.value })}
          >
            {letterCase.letters}
          </button>
        {/each}
      </div>
    </div>
    <Slider
      label={translate("title.size")}
      value={Math.round(text.fontSize)}
      minimum={smallest}
      maximum={largest}
      step={1}
      showsLive={hasTitle}
      onMove={(value) => tool.sliderMoved(value)}
      onCommit={(value) => change({ fontSize: value })}
    />
  {/if}

  {#if color !== null}
    {#each STYLE_SLIDERS[part] as slider (slider.id)}
      {@const value = slider.valueOf(text)}
      <Slider
        label={slider.label}
        {value}
        minimum={Math.min(slider.minimum, value)}
        maximum={Math.max(slider.maximum, value)}
        step={slider.step}
        neutral={slider.neutral}
        unit={slider.unit}
        showsLive={hasTitle}
        onMove={(moved) => tool.sliderMoved(moved)}
        onCommit={(chosen) => change(slider.changeOf(chosen, text))}
      />
    {/each}
  {/if}
{/key}

<style>
  .looks {
    display: flex;
    gap: 8px;
    margin: 0 -20px;
    padding: 12px 20px 8px;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .looks button {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 56px;
    height: 52px;
    padding: 0;
    overflow: hidden;
    border: none;
    border-radius: var(--control-radius);
    /* Neither black nor white: letters of both show. */
    background: #4a4a4a;
  }

  .looks button:first-child {
    background: var(--color-bg-active);
  }

  .looks .chosen {
    outline: 2px solid var(--color-chosen);
    outline-offset: 2px;
  }

  .buttons {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    margin: 8px 0 12px;
  }

  .group {
    flex: 1;
    display: flex;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
  }

  .group button {
    flex: 1;
    display: grid;
    place-items: center;
    min-height: 40px;
    padding: 0;
    border: none;
    border-radius: var(--control-radius);
    background: none;
    color: var(--color-text-secondary);
  }

  .group .on {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
  }

  .face {
    font-family: Georgia, "Noto Serif", serif;
    font-size: 17px;
  }

  .bold {
    font-weight: 700;
  }

  .italic {
    font-style: italic;
  }

  .underline {
    text-decoration: underline;
  }
</style>

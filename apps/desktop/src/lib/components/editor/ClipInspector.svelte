<!--
  The settings of one selected clip (docs/ux.md, "Adjust a clip"): picture (with
  the mirror), sound, speed, colour (with a colour LUT), transitions, the moment a
  freeze frame holds and text, each shown only for the
  clips it applies to, each with a Reset. Position, scale, rotation, opacity and
  volume can be animated with keyframes (`AnimatableField`). Every finished
  change is one edit, so one undo step.

  The settings are grouped in tabs. Pages not shown are hidden, not removed: a
  section keeps working (a loudness measure, a field being edited) while
  another tab is shown.
-->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { tick, untrack } from "svelte";

  import type { ClipView, ColorSettings, CropView, EditRequest, TextAlignment, TextSettings } from "../../api/types";
  import { quoted, t, translations } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { type InspectorTab, inspectorTab, tabToShow } from "../../state/inspectorTab.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { TICKS_PER_SECOND, formatTimecode } from "../../time/ticks";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import type { IconName } from "../../ui/icons";
  import NumberField from "../../ui/NumberField.svelte";
  import AnimatableField from "./AnimatableField.svelte";
  import BlurInspector from "./BlurInspector.svelte";
  import CompositingInspector from "./CompositingInspector.svelte";
  import StabilizationInspector from "./StabilizationInspector.svelte";
  import SoundInspector from "./SoundInspector.svelte";
  import SpeedInspector from "./SpeedInspector.svelte";
  import SoundEffectsInspector from "./SoundEffectsInspector.svelte";
  import BeatInspector from "./BeatInspector.svelte";
  import TitleStyleInspector from "./TitleStyleInspector.svelte";
  import TextAnimationInspector from "./TextAnimationInspector.svelte";
  import TransitionInspector from "./TransitionInspector.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  // The inspector panel keys this component by clip id, so it edits one clip
  // for its whole life. Changes name that clip by its id and read its settings
  // from the project, never from `clip`: a field can send its value while the
  // inspector closes (the colour picker does when it is removed), and by then
  // `clip` is no longer this clip.
  const clipId = untrack(() => clip.id);
  // The same goes for its project: Claude may open another one, where the same
  // id names another clip, before a field sends its value.
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  /** This clip as the project has it now, or `undefined` once it is gone. */
  function currentClip(): ClipView | undefined {
    return editor.clipOfOpening(openingIdentity, clipId);
  }

  function colorSettingsOf(view: ClipView): ColorSettings {
    const adjustment = view.colorAdjustment;
    return {
      ...NEUTRAL_COLOR,
      ...(adjustment
        ? {
            exposure: adjustment.exposure,
            contrast: adjustment.contrast,
            saturation: adjustment.saturation,
            temperature: adjustment.temperature,
            tint: adjustment.tint,
            hue: adjustment.hue,
            highlights: adjustment.highlights,
            shadows: adjustment.shadows,
          }
        : {}),
      sharpen: view.sharpen ?? 0,
      vignette: view.vignette?.amount ?? 0,
      vignetteSoftness: view.vignette?.softness ?? NEUTRAL_COLOR.vignetteSoftness,
    };
  }

  const KIND_ICONS: Record<ClipView["kind"], IconName> = {
    video: "film",
    audio: "music",
    image: "image",
    freezeFrame: "snowflake",
    text: "type",
    subtitle: "captions",
  };
  const FONT_FAMILIES = ["Inter", "Arial", "Georgia", "Times New Roman", "Courier New", "Impact", "Segoe UI", "Verdana"];
  const ALIGNMENTS: Array<{ value: TextAlignment; icon: IconName; label: "inspector.alignLeft" | "inspector.alignCenter" | "inspector.alignRight" }> = [
    { value: "left", icon: "alignLeft", label: "inspector.alignLeft" },
    { value: "center", icon: "alignCenter", label: "inspector.alignCenter" },
    { value: "right", icon: "alignRight", label: "inspector.alignRight" },
  ];
  const NEUTRAL_COLOR: ColorSettings = {
    exposure: 0,
    contrast: 1,
    saturation: 1,
    temperature: 0,
    tint: 0,
    hue: 0,
    highlights: 0,
    shadows: 0,
    sharpen: 0,
    vignette: 0,
    vignetteSoftness: 0.5,
  };

  const hasPictureSettings = $derived(clip.kind !== "audio");
  const hasSpeed = $derived(clip.kind === "video" || clip.kind === "audio");
  const hasColor = $derived(clip.kind === "video" || clip.kind === "image" || clip.kind === "freezeFrame");

  const TAB_LABELS: Record<InspectorTab, MessageKey> = {
    text: "inspector.tab.text",
    picture: "inspector.tab.picture",
    sound: "inspector.tab.sound",
    speed: "inspector.tab.speed",
    color: "inspector.tab.color",
    transitions: "inspector.tab.transitions",
    stabilize: "inspector.tab.stabilize",
    blur: "inspector.tab.blur",
  };
  /** The tabs this clip has, in the order they are drawn. */
  const tabs: InspectorTab[] = $derived.by(() => {
    const available: InspectorTab[] = [];
    if (clip.text) {
      available.push("text");
    }
    if (hasPictureSettings) {
      available.push("picture");
    }
    if (clip.hasSound) {
      available.push("sound");
    }
    if (hasSpeed) {
      available.push("speed");
    }
    if (hasColor) {
      available.push("color");
    }
    if (clip.transitions.canHaveTransitions) {
      available.push("transitions");
    }
    if (clip.kind === "video") {
      available.push("stabilize", "blur");
    }
    return available;
  });
  const shownTab = $derived(tabToShow(tabs, inspectorTab.chosen));

  // A title just added asks for its words: its text tab must be shown for the
  // field to take the focus.
  $effect(() => {
    if (editor.clipToFocusForText === clipId && clip.text) {
      inspectorTab.choose("text");
    }
  });

  /** Arrow keys move between tabs, as in any tab list. */
  function handleTabKeydown(event: KeyboardEvent, tab: InspectorTab): void {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    const index = tabs.indexOf(tab);
    const next = tabs[(index + step + tabs.length) % tabs.length];
    if (next) {
      inspectorTab.choose(next);
      const tabList = (event.currentTarget as HTMLElement).parentElement;
      tabList?.querySelector<HTMLElement>(`[data-tab="${next}"]`)?.focus();
    }
  }
  const colorSettings: ColorSettings = $derived(colorSettingsOf(clip));
  /** Whether any colour setting is on (Reset turns them all off). */
  const isColorTouched = $derived(
    clip.colorAdjustment !== null || clip.colorLut !== null || clip.sharpen !== null || clip.vignette !== null,
  );

  let textArea: HTMLTextAreaElement | undefined = $state();
  let draftText = $state("");

  /** The title's words as the project has them. */
  const savedWords = $derived(clip.text?.text ?? "");
  /** The words when the field got the focus; `null` while it does not have it. */
  let wordsAtFocus: string | null = null;

  // The field follows the project's words, but not while the user types in it:
  // the answer to an earlier change (the font size, say) can arrive meanwhile,
  // and must not replace what is being typed.
  $effect(() => {
    const words = savedWords;
    if (wordsAtFocus === null) {
      draftText = words;
    }
  });

  // A title just added asks for its words: focus the text field and select its
  // placeholder words, once they are rendered, so typing replaces them.
  $effect(() => {
    const field = textArea;
    if (editor.clipToFocusForText === clipId && field) {
      editor.clipToFocusForText = null;
      void tick().then(() => {
        field.focus();
        field.select();
      });
    }
  });

  function edit(request: EditRequest): void {
    void editor.edit(request, openingIdentity);
  }

  // Crop, colour and text changes name only what changed. The project here can
  // be behind the back end's (an earlier change not answered yet): sending the
  // other settings from it would put their old values back.

  function setCrop(side: keyof CropView, percent: number): void {
    if (currentClip()) {
      const changes: Partial<CropView> = {};
      changes[side] = percent / 100;
      edit({ type: "setClipCrop", clipId, changes });
    }
  }

  function setColor(changes: Partial<ColorSettings>): void {
    if (currentClip()) {
      edit({ type: "setClipColor", clipId, changes });
    }
  }

  /** Asks for a `.cube` file; the back end reads it before the clip takes its look. */
  async function chooseLutFile(): Promise<void> {
    const current = currentClip()?.colorLut;
    const file = await open({
      title: t("dialog.chooseLut"),
      multiple: false,
      directory: false,
      defaultPath: current && !current.isMissing ? current.filePath : undefined,
      filters: [{ name: t("dialog.lutFiles"), extensions: ["cube"] }],
    });
    // The clip may have been deleted while the dialog was open.
    if (typeof file === "string" && currentClip()) {
      await editor.chooseLutFile(clipId, file, openingIdentity);
    }
  }

  function setLutStrength(percent: number): void {
    if (currentClip()?.colorLut) {
      edit({ type: "setClipLut", clipId, changes: { strength: percent / 100 } });
    }
  }

  /** Mirrors the picture on one side, from the value the project has now. */
  function toggleFlip(side: "horizontally" | "vertically"): void {
    const current = currentClip();
    if (current) {
      edit(
        side === "horizontally"
          ? { type: "setClipFlip", clipId, horizontally: !current.isFlippedHorizontally }
          : { type: "setClipFlip", clipId, vertically: !current.isFlippedVertically },
      );
    }
  }

  function setText(changes: Partial<TextSettings>): void {
    if (currentClip()?.text) {
      edit({ type: "setClipText", clipId, changes });
    }
  }

  function startTypingWords(): void {
    wordsAtFocus = draftText;
  }

  /** Sends the words typed, if the user changed them. */
  function commitDraftText(): void {
    const typedOver = wordsAtFocus;
    wordsAtFocus = null;
    const current = currentClip()?.text;
    if (!current) {
      return;
    }
    const isChanged = draftText !== typedOver && draftText !== current.text;
    if (draftText.trim() !== "" && isChanged) {
      setText({ text: draftText });
    } else {
      draftText = current.text;
    }
  }

  function handleTextKeydown(event: KeyboardEvent): void {
    // Typing words is not using shortcuts. Ctrl+Enter validates.
    event.stopPropagation();
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      textArea?.blur();
    } else if (event.key === "Escape") {
      draftText = savedWords;
      textArea?.blur();
    }
  }

  /** A title's or a freeze frame's length: its end moves, its start stays. */
  function setLength(seconds: number): void {
    const current = currentClip();
    if (current) {
      edit({ type: "trimClip", clipId, edge: "end", timeTicks: current.startTicks + Math.round(seconds * TICKS_PER_SECOND) });
    }
  }
</script>

<div class="clip-header">
  <Icon name={KIND_ICONS[clip.kind]} size={16} />
  <span class="clip-name" title={clip.name}>{clip.name}</span>
</div>

{#if tabs.length > 1}
  <div class="tabs" role="tablist" aria-label={t("inspector.tabs")}>
    {#each tabs as tab (tab)}
      <button
        type="button"
        role="tab"
        data-tab={tab}
        aria-selected={shownTab === tab}
        tabindex={shownTab === tab ? 0 : -1}
        onclick={() => inspectorTab.choose(tab)}
        onkeydown={(event) => handleTabKeydown(event, tab)}
      >
        {t(TAB_LABELS[tab])}
      </button>
    {/each}
  </div>
{/if}

<div class="tab-page" role="tabpanel" hidden={shownTab !== "picture"}>
{#if hasPictureSettings}
  <section class="section">
    <div class="section-head">
      <h3>{t("inspector.picture")}</h3>
      <IconButton size="small" label={t("inspector.reset")} onclick={() => edit({ type: "resetClipPicture", clipId })}>
        <Icon name="undo" size={14} />
      </IconButton>
    </div>
    <AnimatableField {clip} value="positionX" label={t("inspector.positionX")} unit="px" />
    <AnimatableField {clip} value="positionY" label={t("inspector.positionY")} unit="px" />
    <AnimatableField {clip} value="scale" label={t("inspector.scale")} unit="%" min={1} max={1000} fieldFactor={100} />
    <AnimatableField {clip} value="rotation" label={t("inspector.rotation")} unit="°" min={-360} max={360} />
    <AnimatableField {clip} value="opacity" label={t("inspector.opacity")} unit="%" min={0} max={100} fieldFactor={100} />
    <div class="row">
      <span>{t("inspector.mirror")}</span>
      <div class="segmented" role="group" aria-label={t("inspector.mirror")}>
        <button
          type="button"
          aria-pressed={clip.isFlippedHorizontally}
          aria-label={t("inspector.flipHorizontally")}
          title={t("inspector.flipHorizontally")}
          onclick={() => toggleFlip("horizontally")}
        >
          <Icon name="flipHorizontal" size={14} />
        </button>
        <button
          type="button"
          aria-pressed={clip.isFlippedVertically}
          aria-label={t("inspector.flipVertically")}
          title={t("inspector.flipVertically")}
          onclick={() => toggleFlip("vertically")}
        >
          <Icon name="flipVertical" size={14} />
        </button>
      </div>
    </div>
    {#if clip.kind !== "text"}
      <details>
        <summary>{t("inspector.crop")}</summary>
        <div class="details-body">
          <NumberField label={t("inspector.cropLeft")} unit="%" min={0} max={90} value={clip.crop.left * 100} onCommit={(value) => setCrop("left", value)} />
          <NumberField label={t("inspector.cropTop")} unit="%" min={0} max={90} value={clip.crop.top * 100} onCommit={(value) => setCrop("top", value)} />
          <NumberField label={t("inspector.cropRight")} unit="%" min={0} max={90} value={clip.crop.right * 100} onCommit={(value) => setCrop("right", value)} />
          <NumberField label={t("inspector.cropBottom")} unit="%" min={0} max={90} value={clip.crop.bottom * 100} onCommit={(value) => setCrop("bottom", value)} />
        </div>
      </details>
    {/if}
  </section>
{/if}

{#if clip.kind === "freezeFrame"}
  <section class="section">
    <div class="section-head"><h3>{t("inspector.freezeFrame")}</h3></div>
    <p class="hint">
      {t("inspector.freezeFrameHolds", {
        time: formatTimecode(clip.sourceStartTicks ?? 0, editor.frameRate),
        name: quoted(clip.name),
      })}
    </p>
    <NumberField label={t("inspector.duration")} unit="s" step={0.5} decimals={2} min={0.1} max={3600} value={clip.durationTicks / TICKS_PER_SECOND} onCommit={setLength} />
  </section>
{/if}

{#if hasColor || clip.kind === "text"}
  <CompositingInspector {clip} />
{/if}
</div>

<div class="tab-page" role="tabpanel" hidden={shownTab !== "sound"}>
{#if clip.hasSound}
  <SoundInspector {clip} />
  <SoundEffectsInspector {clip} />
  <BeatInspector {clip} />
{/if}
</div>

<div class="tab-page" role="tabpanel" hidden={shownTab !== "speed"}>
{#if hasSpeed}
  <SpeedInspector {clip} />
{/if}
</div>

<div class="tab-page" role="tabpanel" hidden={shownTab !== "color"}>
{#if hasColor}
  <section class="section">
    <div class="section-head">
      <h3>{t("inspector.color")}</h3>
      <IconButton size="small" label={t("inspector.reset")} disabled={!isColorTouched} onclick={() => edit({ type: "resetClipColor", clipId })}>
        <Icon name="undo" size={14} />
      </IconButton>
    </div>
    {#if !isColorTouched}<p class="hint">{t("inspector.colorOff")}</p>{/if}
    <NumberField label={t("inspector.exposure")} step={0.1} decimals={1} min={-4} max={4} value={colorSettings.exposure} onCommit={(exposure) => setColor({ exposure })} />
    <NumberField label={t("inspector.contrast")} unit="%" min={0} max={200} value={colorSettings.contrast * 100} onCommit={(value) => setColor({ contrast: value / 100 })} />
    <NumberField label={t("inspector.highlights")} min={-100} max={100} value={colorSettings.highlights * 100} onCommit={(value) => setColor({ highlights: value / 100 })} />
    <NumberField label={t("inspector.shadows")} min={-100} max={100} value={colorSettings.shadows * 100} onCommit={(value) => setColor({ shadows: value / 100 })} />
    <NumberField label={t("inspector.saturation")} unit="%" min={0} max={200} value={colorSettings.saturation * 100} onCommit={(value) => setColor({ saturation: value / 100 })} />
    <NumberField label={t("inspector.hue")} unit="°" min={-180} max={180} value={colorSettings.hue} onCommit={(hue) => setColor({ hue })} />
    <NumberField label={t("inspector.temperature")} min={-100} max={100} value={colorSettings.temperature * 100} onCommit={(value) => setColor({ temperature: value / 100 })} />
    <NumberField label={t("inspector.tint")} min={-100} max={100} value={colorSettings.tint * 100} onCommit={(value) => setColor({ tint: value / 100 })} />
    <NumberField label={t("inspector.sharpen")} unit="%" min={0} max={100} value={colorSettings.sharpen * 100} onCommit={(value) => setColor({ sharpen: value / 100 })} />
    <NumberField label={t("inspector.vignette")} unit="%" min={0} max={100} value={colorSettings.vignette * 100} onCommit={(value) => setColor({ vignette: value / 100 })} />
    {#if clip.vignette}
      <NumberField label={t("inspector.vignetteSoftness")} unit="%" min={0} max={100} value={colorSettings.vignetteSoftness * 100} onCommit={(value) => setColor({ vignetteSoftness: value / 100 })} />
    {/if}
    <div class="lut-row">
      <span class="lut-label">{t("inspector.lut")}</span>
      {#if clip.colorLut}
        <span class="lut-name" title={clip.colorLut.filePath}>{clip.colorLut.fileName}</span>
        <IconButton size="small" label={t("inspector.lutChange")} onclick={() => void chooseLutFile()}>
          <Icon name="folderOpen" size={14} />
        </IconButton>
        <IconButton size="small" label={t("inspector.lutRemove")} onclick={() => edit({ type: "removeClipLut", clipId })}>
          <Icon name="trash" size={14} />
        </IconButton>
      {:else}
        <Button onclick={() => void chooseLutFile()}><Icon name="palette" size={14} />{t("inspector.lutChoose")}</Button>
      {/if}
    </div>
    {#if clip.colorLut}
      {#if clip.colorLut.isMissing}
        <p class="hint lut-missing"><Icon name="alert" size={12} />{t("inspector.lutMissing", { name: quoted(clip.colorLut.fileName) })}</p>
      {/if}
      <NumberField label={t("inspector.lutStrength")} unit="%" min={0} max={100} value={clip.colorLut.strength * 100} onCommit={setLutStrength} />
      <input
        class="slider"
        type="range"
        min="0"
        max="100"
        step="1"
        aria-label={t("inspector.lutStrength")}
        value={clip.colorLut.strength * 100}
        onchange={(event) => setLutStrength(Number(event.currentTarget.value))}
      />
    {:else}
      <p class="hint">{t("inspector.lutHint")}</p>
    {/if}
  </section>
{/if}

</div>

<div class="tab-page" role="tabpanel" hidden={shownTab !== "transitions"}>
{#if clip.transitions.canHaveTransitions}
  <TransitionInspector {clip} />
{/if}
</div>

{#if clip.kind === "video"}
  <div class="tab-page" role="tabpanel" hidden={shownTab !== "stabilize"}>
    <StabilizationInspector {clip} />
  </div>
  <div class="tab-page" role="tabpanel" hidden={shownTab !== "blur"}>
    <BlurInspector {clip} />
  </div>
{/if}

<div class="tab-page" role="tabpanel" hidden={shownTab !== "text"}>
{#if clip.text}
  {@const text = clip.text}
  <section class="section">
    <div class="section-head"><h3>{t("inspector.text")}</h3></div>
    <textarea
      bind:this={textArea}
      bind:value={draftText}
      rows="3"
      aria-label={t("inspector.words")}
      onfocus={startTypingWords}
      onblur={commitDraftText}
      onkeydown={handleTextKeydown}
    ></textarea>
    <label class="row">
      <span>{t("inspector.font")}</span>
      <select value={text.fontFamily} onchange={(event) => setText({ fontFamily: event.currentTarget.value })}>
        {#each FONT_FAMILIES.includes(text.fontFamily) ? FONT_FAMILIES : [text.fontFamily, ...FONT_FAMILIES] as family (family)}
          <option value={family}>{family}</option>
        {/each}
      </select>
    </label>
    <NumberField label={t("inspector.fontSize")} unit="px" min={4} max={1000} value={text.fontSize} onCommit={(fontSize) => setText({ fontSize })} />
    <label class="row">
      <span>{t("inspector.textColor")}</span>
      <input type="color" value={text.color.slice(0, 7)} onchange={(event) => setText({ color: event.currentTarget.value })} />
    </label>
    <div class="row">
      <span>{t("inspector.alignment")}</span>
      <div class="segmented" role="group" aria-label={t("inspector.alignment")}>
        {#each ALIGNMENTS as alignment (alignment.value)}
          <button type="button" aria-pressed={text.alignment === alignment.value} aria-label={t(alignment.label)} title={t(alignment.label)} onclick={() => setText({ alignment: alignment.value })}>
            <Icon name={alignment.icon} size={14} />
          </button>
        {/each}
      </div>
    </div>
    <NumberField label={t("inspector.duration")} unit="s" step={0.5} decimals={2} min={0.1} max={3600} value={clip.durationTicks / TICKS_PER_SECOND} onCommit={setLength} />
  </section>
  <TitleStyleInspector {clip} />
  <TextAnimationInspector {clip} />
{/if}
</div>

<style>
  .tabs {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--color-border);
  }
  .tabs button {
    min-height: 26px;
    padding: 0 var(--space-2);
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
    cursor: pointer;
  }
  .tabs button:hover {
    background: var(--color-bg-inset);
    color: var(--color-text);
  }
  .tabs button[aria-selected="true"] {
    background: var(--color-accent-soft);
    border-color: var(--color-border-strong);
    color: var(--color-text);
    font-weight: var(--font-weight-medium);
  }
  .tab-page[hidden] {
    display: none;
  }
  .clip-header {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3);
    border-bottom: 1px solid var(--color-border);
    color: var(--color-text-secondary);
  }
  .clip-name {
    color: var(--color-text);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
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
  details summary {
    cursor: pointer;
    font-size: var(--font-size-sm);
    color: var(--color-text-secondary);
  }
  .details-body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }
  .slider {
    width: 100%;
    accent-color: var(--color-accent);
  }
  .lut-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .lut-label {
    color: var(--color-text-secondary);
  }
  .lut-name {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    text-align: right;
  }
  .lut-missing {
    display: flex;
    gap: var(--space-1);
    align-items: flex-start;
    color: var(--color-warning);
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
    font-variant-numeric: tabular-nums;
    cursor: pointer;
    display: grid;
    place-items: center;
  }
  .segmented button:last-child {
    border-right: 0;
  }
  .segmented button[aria-pressed="true"] {
    background: var(--color-accent-soft);
    color: var(--color-text);
  }
  textarea {
    width: 100%;
    resize: vertical;
    padding: var(--space-2);
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    font: inherit;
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
  select {
    height: 28px;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
    padding: 0 6px;
  }
  input[type="color"] {
    width: 100%;
    height: 28px;
    padding: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: transparent;
  }
</style>

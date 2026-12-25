<!--
  How a video or image combines with the rest of the picture (docs/ux.md,
  "Adjust a clip"): its blend mode, what fills the canvas behind it when it
  does not cover it (decision record 0106), and its chroma key, whose colour is
  typed, chosen or picked on the preview with the eyedropper (decision record
  0107). Changes name only what changes, like the rest of the inspector.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import type { BackgroundFillKind, BlendModeName, ChromaKeyView, ClipView, EditRequest } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { editor } from "../../state/editor.svelte";
  import { keyColorPicker } from "../../state/keyColorPicker.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
  import IconButton from "../../ui/IconButton.svelte";
  import NumberField from "../../ui/NumberField.svelte";
  import CopyToClipsButton from "./CopyToClipsButton.svelte";

  interface Props {
    clip: ClipView;
  }

  let { clip }: Props = $props();

  // Like the rest of the inspector: changes name this clip by the id it had
  // when the section opened, in the project it opened on, and read its
  // settings from that project, never from `clip` (a field can commit while
  // the inspector closes; see ClipInspector).
  const clipId = untrack(() => clip.id);
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);

  function currentClip(): ClipView | undefined {
    return editor.clipOfOpening(openingIdentity, clipId);
  }

  function edit(request: EditRequest): void {
    void editor.edit(request, openingIdentity);
  }

  const BLEND_MODES: Array<{ value: BlendModeName; label: MessageKey }> = [
    { value: "normal", label: "compositing.blend.normal" },
    { value: "multiply", label: "compositing.blend.multiply" },
    { value: "screen", label: "compositing.blend.screen" },
    { value: "overlay", label: "compositing.blend.overlay" },
    { value: "softLight", label: "compositing.blend.softLight" },
    { value: "add", label: "compositing.blend.add" },
    { value: "darken", label: "compositing.blend.darken" },
    { value: "lighten", label: "compositing.blend.lighten" },
    { value: "difference", label: "compositing.blend.difference" },
  ];
  const FILL_KINDS: Array<{ value: BackgroundFillKind; label: MessageKey }> = [
    { value: "none", label: "compositing.fill.none" },
    { value: "blurredCopy", label: "compositing.fill.blurredCopy" },
    { value: "color", label: "compositing.fill.color" },
  ];

  const fillKind = $derived<BackgroundFillKind>(clip.backgroundFill?.kind ?? "none");
  /** A video, an image or a freeze frame: a title takes a blend mode, but no fill nor key. */
  const hasPictureOfItsOwn = $derived(clip.kind === "video" || clip.kind === "image" || clip.kind === "freezeFrame");
  const isPickingHere = $derived(keyColorPicker.clipId === clip.id);

  function setBlendMode(blendMode: BlendModeName): void {
    if (currentClip()) {
      edit({ type: "setClipBlendMode", clipId, blendMode });
    }
  }

  function setFill(changes: { kind?: BackgroundFillKind; blurStrength?: number; color?: string }): void {
    if (currentClip()) {
      edit({ type: "setClipBackgroundFill", clipId, changes });
    }
  }

  function setKey(changes: Partial<Omit<ChromaKeyView, "effectId" | "isEnabled">>): void {
    // Without a key, only a colour adds one; the back end changes nothing otherwise.
    if (currentClip()) {
      edit({ type: "setClipChromaKey", clipId, changes });
    }
  }

  function togglePicker(): void {
    if (keyColorPicker.clipId === clipId) {
      keyColorPicker.cancel();
    } else {
      keyColorPicker.start(clipId, openingIdentity);
    }
  }
</script>

<section class="section">
  <div class="section-head"><h3>{t("compositing.title")}</h3></div>
  <label class="row">
    <span>{t("compositing.blendMode")}</span>
    <select value={clip.blendMode} onchange={(event) => setBlendMode(event.currentTarget.value as BlendModeName)}>
      {#each BLEND_MODES as mode (mode.value)}
        <option value={mode.value}>{t(mode.label)}</option>
      {/each}
    </select>
  </label>
  {#if hasPictureOfItsOwn}
  <div class="row">
    <span>{t("compositing.fill")}</span>
    <div class="segmented" role="group" aria-label={t("compositing.fill")}>
      {#each FILL_KINDS as kind (kind.value)}
        <button type="button" aria-pressed={fillKind === kind.value} onclick={() => setFill({ kind: kind.value })}>
          {t(kind.label)}
        </button>
      {/each}
    </div>
  </div>
  {#if clip.backgroundFill?.kind === "blurredCopy"}
    <NumberField
      label={t("compositing.fillBlur")}
      unit="%"
      min={0}
      max={100}
      value={(clip.backgroundFill.blurStrength ?? 0.5) * 100}
      onCommit={(percent) => setFill({ blurStrength: percent / 100 })}
    />
  {:else if clip.backgroundFill?.kind === "color"}
    <label class="row">
      <span>{t("compositing.fillColor")}</span>
      <input
        type="color"
        value={clip.backgroundFill.color ?? "#000000"}
        onchange={(event) => setFill({ color: event.currentTarget.value })}
      />
    </label>
  {/if}
  <p class="hint">{t("compositing.fillHint")}</p>
  <CopyToClipsButton {clipId} setting="background" {openingIdentity} />
  {/if}
</section>

{#if hasPictureOfItsOwn}
<section class="section">
  <div class="section-head">
    <h3>{t("chromaKey.title")}</h3>
    {#if clip.chromaKey}
      <IconButton size="small" label={t("chromaKey.remove")} onclick={() => edit({ type: "removeClipChromaKey", clipId })}>
        <Icon name="trash" size={14} />
      </IconButton>
    {/if}
  </div>
  <div class="row">
    <span>{t("chromaKey.color")}</span>
    <div class="key-color">
      <input
        type="color"
        aria-label={t("chromaKey.color")}
        value={clip.chromaKey?.keyColor ?? "#00b140"}
        onchange={(event) => setKey({ keyColor: event.currentTarget.value })}
      />
      <IconButton size="small" label={t("chromaKey.pick")} pressed={isPickingHere} onclick={togglePicker}>
        <Icon name="pipette" size={14} />
      </IconButton>
    </div>
  </div>
  {#if clip.chromaKey}
    <NumberField label={t("chromaKey.similarity")} unit="%" min={0} max={100} value={clip.chromaKey.similarity * 100} onCommit={(percent) => setKey({ similarity: percent / 100 })} />
    <NumberField label={t("chromaKey.softness")} unit="%" min={0} max={100} value={clip.chromaKey.softness * 100} onCommit={(percent) => setKey({ softness: percent / 100 })} />
    <NumberField label={t("chromaKey.spill")} unit="%" min={0} max={100} value={clip.chromaKey.spillSuppression * 100} onCommit={(percent) => setKey({ spillSuppression: percent / 100 })} />
    <p class="hint">{t("chromaKey.tuneHint")}</p>
  {:else}
    <Button onclick={togglePicker}><Icon name="pipette" size={14} />{t("chromaKey.pickToStart")}</Button>
    <p class="hint">{t("chromaKey.hint")}</p>
  {/if}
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
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 160px;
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
  .segmented {
    display: flex;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .segmented button {
    flex: 1;
    min-height: 28px;
    padding: 0 4px;
    border: 0;
    border-right: 1px solid var(--color-border);
    background: var(--color-bg-inset);
    color: var(--color-text-secondary);
    font-size: var(--font-size-xs);
    cursor: pointer;
  }
  .segmented button:last-child {
    border-right: 0;
  }
  .segmented button[aria-pressed="true"] {
    background: var(--color-accent-soft);
    color: var(--color-text);
  }
  .key-color {
    display: flex;
    gap: var(--space-1);
    align-items: center;
  }
  input[type="color"] {
    flex: 1;
    width: 100%;
    height: 28px;
    padding: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: transparent;
  }
</style>

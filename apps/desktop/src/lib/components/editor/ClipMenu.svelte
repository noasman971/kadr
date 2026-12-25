<!--
  The menu of a clip, opened by a right click on it (docs/ux.md, "Cut and
  arrange"): duplicate, freeze frame, replace media, end a sound with the
  video, mirror, delete with or without closing the gap. Duplicate and the deletes act on the selection
  (the clip clicked is in it); the others on the clip clicked.

  Arrow keys move between the actions, Escape or a click elsewhere closes it.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";

  import type { ClipView } from "../../api/types";
  import { t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import { outlastsTheVideo } from "../../sounds/endWithVideo";
  import { canReplaceMediaOf } from "../../timeline/replaceMedia";
  import Icon from "../../ui/Icon.svelte";
  import type { IconName } from "../../ui/icons";

  interface Props {
    clip: ClipView;
    /** Where it opens, in the page's own pixels (`unzoomedClientPosition`). */
    x: number;
    y: number;
    onClose: () => void;
    onFreezeFrame: (clip: ClipView) => void;
    onReplaceMedia: (clip: ClipView) => void;
  }

  let { clip, x, y, onClose, onFreezeFrame, onReplaceMedia }: Props = $props();

  interface MenuAction {
    label: string;
    icon: IconName;
    shortcut?: string;
    disabledReason?: string;
    run: () => void;
  }

  /** How far the menu keeps from the window's edges. */
  const EDGE_MARGIN_IN_PIXELS = 8;

  // The menu acts on the clip and the project it was opened on. It never reads
  // its `clip` prop again: closing it clears the parent's state, which the prop
  // reads (an action run as it closes would get `null`).
  const opened = untrack(() => clip);
  const clipId = opened.id;
  const openingIdentity = untrack(() => editor.view?.openingIdentity ?? null);
  const selection = untrack(() => (editor.selectedClipIds.includes(clipId) ? [...editor.selectedClipIds] : [clipId]));

  let menu: HTMLDivElement | undefined = $state();
  let position = $state(untrack(() => ({ left: x, top: y })));

  const isPlayheadOnClip = $derived(
    opened.startTicks <= editor.playheadTicks && editor.playheadTicks <= opened.startTicks + opened.durationTicks,
  );
  const showsPicture = opened.kind !== "audio" && opened.kind !== "subtitle";

  /** Mirrors the clip on one side, from the value the project has now. */
  function toggleFlip(side: "horizontally" | "vertically"): void {
    const current = editor.clipOfOpening(openingIdentity, clipId);
    if (current) {
      void editor.edit(
        side === "horizontally"
          ? { type: "setClipFlip", clipId, horizontally: !current.isFlippedHorizontally }
          : { type: "setClipFlip", clipId, vertically: !current.isFlippedVertically },
        openingIdentity,
      );
    }
  }

  const actions: MenuAction[][] = $derived.by(() => {
    const making: MenuAction[] = [
      { label: t("clipMenu.duplicate"), icon: "copy", shortcut: "Ctrl+D", run: () => void editor.duplicateClips(selection) },
    ];
    if (opened.kind === "video") {
      making.push({
        label: t("clipMenu.freezeFrame"),
        icon: "snowflake",
        disabledReason: isPlayheadOnClip ? undefined : t("clipMenu.freezeFrameNeedsPlayhead"),
        run: () => onFreezeFrame(opened),
      });
    }
    if (canReplaceMediaOf(opened)) {
      making.push({ label: t("clipMenu.replaceMedia"), icon: "arrowLeftRight", run: () => onReplaceMedia(opened) });
    }
    if (opened.kind === "audio" && editor.view && outlastsTheVideo(editor.view, opened)) {
      making.push({
        label: t("clipMenu.fitSoundToVideo"),
        icon: "music",
        run: () => void editor.edit({ type: "fitSoundToVideo", clipId }, openingIdentity),
      });
    }
    const mirroring: MenuAction[] = showsPicture
      ? [
          { label: t("clipMenu.flipHorizontally"), icon: "flipHorizontal", run: () => toggleFlip("horizontally") },
          { label: t("clipMenu.flipVertically"), icon: "flipVertical", run: () => toggleFlip("vertically") },
        ]
      : [];
    const deleting: MenuAction[] = [
      { label: t("clipMenu.delete"), icon: "trash", shortcut: t("key.delete"), run: () => void editor.deleteClips(selection) },
      {
        label: t("clipMenu.deleteAndCloseGap"),
        icon: "trash",
        shortcut: `${t("key.shift")}+${t("key.delete")}`,
        run: () => void editor.deleteClips(selection, true),
      },
    ];
    return [making, mirroring, deleting].filter((group) => group.length > 0);
  });

  function choose(action: MenuAction): void {
    if (action.disabledReason) {
      return;
    }
    action.run();
    onClose();
  }

  function menuItems(): HTMLButtonElement[] {
    return menu ? [...menu.querySelectorAll<HTMLButtonElement>("button[role=menuitem]:not(:disabled)")] : [];
  }

  function handleKeydown(event: KeyboardEvent): void {
    // The editor's shortcuts wait while the menu is open.
    event.stopPropagation();
    const items = menuItems();
    const current = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      onClose();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      items[(current + step + items.length) % items.length]?.focus();
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      (event.key === "Home" ? items[0] : items[items.length - 1])?.focus();
    }
  }

  function closeOnPressOutside(event: PointerEvent): void {
    if (menu && !menu.contains(event.target as Node)) {
      onClose();
    }
  }

  onMount(() => {
    // Keep the whole menu in the window.
    if (menu) {
      const zoom = document.body.currentCSSZoom || 1;
      const width = menu.offsetWidth;
      const height = menu.offsetHeight;
      position = {
        left: Math.max(EDGE_MARGIN_IN_PIXELS, Math.min(x, window.innerWidth / zoom - width - EDGE_MARGIN_IN_PIXELS)),
        top: Math.max(EDGE_MARGIN_IN_PIXELS, Math.min(y, window.innerHeight / zoom - height - EDGE_MARGIN_IN_PIXELS)),
      };
    }
    void tick().then(() => menuItems()[0]?.focus());
    window.addEventListener("pointerdown", closeOnPressOutside, true);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", closeOnPressOutside, true);
      window.removeEventListener("blur", onClose);
    };
  });
</script>

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
  bind:this={menu}
  class="menu"
  role="menu"
  aria-label={t("clipMenu.label", { name: opened.name })}
  style:left="{position.left}px"
  style:top="{position.top}px"
  onkeydown={handleKeydown}
  oncontextmenu={(event) => event.preventDefault()}
>
  {#each actions as group, groupIndex (groupIndex)}
    {#if groupIndex > 0}<div class="separator" role="separator"></div>{/if}
    {#each group as action (action.label)}
      <button
        type="button"
        role="menuitem"
        disabled={action.disabledReason !== undefined}
        title={action.disabledReason}
        onclick={() => choose(action)}
      >
        <Icon name={action.icon} size={14} />
        <span class="action-label">{action.label}</span>
        {#if action.shortcut}<span class="shortcut">{action.shortcut}</span>{/if}
      </button>
    {/each}
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    z-index: 50;
    min-width: 230px;
    padding: var(--space-1);
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-raised);
    box-shadow: var(--shadow-popover);
    display: flex;
    flex-direction: column;
  }
  button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 28px;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--color-text);
    text-align: left;
    cursor: pointer;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--color-bg-hover);
    outline: none;
  }
  button:disabled {
    color: var(--color-text-secondary);
    cursor: default;
    opacity: 0.6;
  }
  .action-label {
    flex: 1 1 auto;
  }
  .shortcut {
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
  }
  .separator {
    height: 1px;
    margin: var(--space-1) 0;
    background: var(--color-border);
  }
</style>

<!--
  The row of tools at the bottom of the editor, within thumb reach (decision
  records 0140 and 0147). With nothing selected: what is added to the project,
  and the blur, the colour and the look of the clip under the playhead, which
  they select. With something selected: everything that changes it, the ones
  used most first, after the way back to the tools of the whole project.
-->
<script lang="ts">
  import { outlastsTheVideo } from "$desktop/sounds/endWithVideo";
  import type { IconName } from "$desktop/ui/icons";

  import Icon from "./Icon.svelte";
  import { clipAt, mainTrackOf } from "../editing/mainTrack";
  import { moveOnTopRequestOf } from "../editing/overlayLanes";
  import { hasSoundSettings, hasSpeedSettings } from "../editing/soundAndSpeed";
  import { canFreeze } from "../editing/clipMenu";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { hasEditablePicture, type PictureTab } from "../state/pictureTool.svelte";

  interface Tool {
    icon: IconName;
    label: MobileMessageKey;
    run: () => void;
    isOff?: boolean;
  }

  const view = $derived(editorSession.view);
  const isEmpty = $derived(!view || view.durationTicks === 0);
  /** The main track's clip the tools act on when nothing is selected. */
  const clipUnderPlayhead = $derived.by(() => {
    const track = view ? mainTrackOf(view) : null;
    return track ? clipAt(track, editorSession.playheadTicks) : null;
  });
  const keyed = $derived(editorSession.keyframes.selection);
  const hasCurve = $derived(keyed !== null && editorSession.keyframes.placeOf(keyed).stretchStart !== null);

  const split = $derived<Tool>({
    icon: "scissors",
    label: "editor.split",
    isOff: !editorSession.canSplit,
    run: () => void editorSession.splitAtPlayhead(),
  });
  const remove: Tool = { icon: "trash", label: "editor.delete", run: () => void editorSession.deleteSelected() };
  const curve = $derived<Tool[]>(
    keyed && hasCurve ? [{ icon: "spline", label: "keyframes.curve", run: () => editorSession.keyframes.openCurve(keyed) }] : [],
  );

  function pictureTool(icon: IconName, tab: PictureTab, clipId: number | undefined): Tool {
    return {
      icon,
      label: `picture.tab.${tab}`,
      run: () => {
        if (clipId !== undefined) {
          editorSession.select(clipId);
          editorSession.picture.open(tab);
        }
      },
    };
  }

  /** The tools of the whole project. */
  const projectTools = $derived.by<Tool[]>(() => {
    const clip = clipUnderPlayhead;
    const pictureClipId = hasEditablePicture(clip) ? clip.id : undefined;
    return [
      split,
      { icon: "music", label: "editor.music", isOff: !view, run: () => editorSession.soundFinder.open() },
      { icon: "layers", label: "overlay.add", isOff: !view || editorSession.isBusy, run: () => void editorSession.addOverlay() },
      { icon: "type", label: "editor.text", isOff: !view, run: () => editorSession.title.openNewTitle() },
      { icon: "captions", label: "editor.subtitles", isOff: isEmpty, run: () => void editorSession.openSubtitles() },
      {
        icon: "scanFace",
        label: "editor.blur",
        isOff: clip?.kind !== "video",
        run: () => {
          if (clip) {
            editorSession.select(clip.id);
            editorSession.blur.open(clip.id);
          }
        },
      },
      { ...pictureTool("sliders", "color", pictureClipId), isOff: pictureClipId === undefined },
      { ...pictureTool("palette", "look", pictureClipId), isOff: pictureClipId === undefined },
      { icon: "frame", label: "editor.format", isOff: !view, run: () => editorSession.format.open() },
    ];
  });

  /** The tools of the selected clip of the main track. */
  const clipTools = $derived.by<Tool[]>(() => {
    const clip = editorSession.selectedClip;
    if (!clip) {
      return [];
    }
    const hasPicture = hasEditablePicture(clip);
    /** An action of the clip's menu, run at once. */
    const fromMenu = (action: "duplicate" | "freeze" | "mirror" | "replace") => () => {
      editorSession.clipMenu.open(clip.id);
      void editorSession.clipMenu[action]();
    };
    const tools: Tool[] = [split];
    if (hasSpeedSettings(clip)) {
      tools.push({ icon: "gauge", label: "editor.speed", run: () => editorSession.settings.open("speed", clip.id) });
    }
    if (hasSoundSettings(clip)) {
      tools.push({ icon: "volume", label: "editor.sound", run: () => editorSession.settings.open("sound", clip.id) });
    }
    if (view && moveOnTopRequestOf(view, clip.id)) {
      tools.push({ icon: "arrowUpFromLine", label: "overlay.moveOnTop", run: () => void editorSession.moveClipOnTop(clip.id) });
    }
    tools.push(remove);
    if (clip.kind === "video") {
      tools.push({ icon: "scanFace", label: "editor.blur", run: () => editorSession.blur.open(clip.id) });
    }
    if (hasPicture) {
      tools.push(
        pictureTool("sliders", "color", clip.id),
        pictureTool("palette", "look", clip.id),
        pictureTool("crop", "frame", clip.id),
        pictureTool("layers", "background", clip.id),
      );
    }
    if (clip.transitions.canHaveTransitions) {
      tools.push({ icon: "arrowLeftRight", label: "editor.transition", run: () => editorSession.transition.openForClip(clip.id) });
    }
    tools.push(...curve, { icon: "copy", label: "clipMenu.duplicate", run: fromMenu("duplicate") });
    if (clip.kind === "video") {
      tools.push({ icon: "replace", label: "clipMenu.replace", isOff: editorSession.isBusy, run: fromMenu("replace") });
    }
    if (canFreeze(clip)) {
      tools.push({ icon: "snowflake", label: "clipMenu.freeze", run: fromMenu("freeze") });
    }
    if (hasPicture) {
      tools.push(
        { icon: "flipHorizontal", label: "clipMenu.mirror", run: fromMenu("mirror") },
        pictureTool("pipette", "key", clip.id),
        pictureTool("blend", "blend", clip.id),
        pictureTool("steady", "steady", clip.id),
      );
    }
    return tools;
  });

  /** The tools of the selected video or photo over the main one (decision record 0157). */
  const overlayTools = $derived.by<Tool[]>(() => {
    const clip = editorSession.selectedOverlay?.clip;
    if (!clip) {
      return [];
    }
    const tools: Tool[] = [split];
    if (hasSoundSettings(clip)) {
      tools.push({ icon: "volume", label: "editor.sound", run: () => editorSession.settings.open("sound", clip.id) });
    }
    if (hasSpeedSettings(clip)) {
      tools.push({ icon: "gauge", label: "editor.speed", run: () => editorSession.settings.open("speed", clip.id) });
    }
    if (hasEditablePicture(clip)) {
      tools.push(
        pictureTool("sliders", "color", clip.id),
        pictureTool("palette", "look", clip.id),
        pictureTool("crop", "frame", clip.id),
        pictureTool("pipette", "key", clip.id),
        pictureTool("blend", "blend", clip.id),
      );
    }
    tools.push(
      ...curve,
      { icon: "ellipsis", label: "home.more", run: () => editorSession.clipMenu.open(clip.id) },
      { icon: "arrowDownToLine", label: "overlay.moveToVideo", run: () => void editorSession.moveOverlayToVideo(clip.id) },
      remove,
    );
    return tools;
  });

  const soundTools = $derived.by<Tool[]>(() => {
    const clip = editorSession.selectedAudioClip?.clip;
    if (!clip) {
      return [];
    }
    return [
      split,
      { icon: "volume", label: "editor.sound", run: () => editorSession.settings.open("sound", clip.id) },
      { icon: "gauge", label: "editor.speed", isOff: !hasSpeedSettings(clip), run: () => editorSession.settings.open("speed", clip.id) },
      ...curve,
      {
        icon: "skipForward",
        label: "editor.endWithVideo",
        isOff: !view || !outlastsTheVideo(view, clip),
        run: () => void editorSession.edit({ type: "fitSoundToVideo", clipId: clip.id }),
      },
      remove,
    ];
  });

  const titleTools = $derived<Tool[]>([
    { icon: "pencil", label: "title.words", run: () => editorSession.title.open() },
    { icon: "palette", label: "title.style", run: () => editorSession.title.open("style") },
    { icon: "film", label: "title.animation", run: () => editorSession.title.open("animations") },
    split,
    ...curve,
    remove,
  ]);

  const cueTools = $derived.by<Tool[]>(() => {
    const cue = editorSession.selectedCue;
    return [
      { icon: "pencil", label: "editor.editCueWords", run: () => editorSession.openCueWords() },
      { icon: "palette", label: "editor.cueStyle", run: () => cue && editorSession.subtitleTools.openStyle(cue.track.id) },
      split,
      remove,
    ];
  });

  const isSomethingSelected = $derived(
    !!(
      editorSession.selectedCue ||
      editorSession.selectedTitle ||
      editorSession.selectedOverlay ||
      editorSession.selectedClip ||
      editorSession.selectedAudioClip
    ),
  );
  const tools = $derived(
    editorSession.selectedCue
      ? cueTools
      : editorSession.selectedTitle
        ? titleTools
        : editorSession.selectedOverlay
          ? overlayTools
          : editorSession.selectedClip
            ? clipTools
            : editorSession.selectedAudioClip
              ? soundTools
              : projectTools,
  );

  let row: HTMLElement | undefined = $state();
  /** What the row is about: another kind of thing shows its first tools again. */
  const subject = $derived(
    editorSession.selectedCue
      ? "cue"
      : editorSession.selectedTitle
        ? "title"
        : editorSession.selectedOverlay
          ? "overlay"
          : isSomethingSelected
            ? "clip"
            : "project",
  );
  $effect(() => {
    void subject;
    row?.scrollTo({ left: 0 });
  });
</script>

<div class="tool-row">
  {#if isSomethingSelected}
    <button class="all-tools" type="button" aria-label={translate("editor.allTools")} onclick={() => editorSession.select(null)}>
      <Icon name="chevronsLeft" size={20} />
    </button>
  {/if}
  <nav class="tools" aria-label={translate("editor.tools")} bind:this={row}>
    {#each tools as tool (tool.label)}
      <button class="tool" type="button" disabled={tool.isOff} onclick={tool.run}>
        <Icon name={tool.icon} size={22} />
        <span>{translate(tool.label)}</span>
      </button>
    {/each}
  </nav>
</div>

<style>
  .tool-row {
    display: flex;
    align-items: center;
    padding: 4px 0 calc(4px + var(--safe-bottom));
  }

  /* One row the thumb scrolls when the tools outgrow the screen. */
  .tools {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    overflow-x: auto;
    scrollbar-width: none;
    padding: 0 8px;
  }

  .all-tools {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 40px;
    height: 52px;
    margin-left: 8px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-raised);
  }

  .tool {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 7px;
    min-width: 68px;
    min-height: 60px;
    padding: 0 6px;
    border: none;
    border-radius: var(--control-radius);
    background: none;
    font-size: var(--font-size-tool);
    white-space: nowrap;
  }

  .tool:disabled {
    opacity: 0.3;
  }

  .tool:active,
  .all-tools:active {
    background: var(--color-bg-hover);
  }
</style>

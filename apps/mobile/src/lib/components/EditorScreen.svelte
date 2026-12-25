<!--
  The editor (decision record 0047), built for a phone held upright: the way
  out and the export on top; the preview; the time, play, the keyframe at the
  playhead, undo and redo; the touch timeline, whose plus adds videos and
  photos; and a row of tools within thumb reach at the bottom, which follows
  the selection (`ToolRow.svelte`). The blur tool's box is drawn on the
  preview, and its panel takes the tools' place while it is open; two fingers
  then zoom into the picture (decision record 0149).

  *Text* (decision records 0150 and 0155) opens the text sheet, which adds a
  title at the playhead; the selected title's box on the preview moves and
  pinches it, that sheet open or not.

  *Transition* with a clip selected, or a tap on a cut of the timeline,
  opens the transition sheet (phase 9o, decision record 0151).

  *Format*, with nothing selected, opens the project's shape, background
  colour and frame rate; the export sheet chooses the video's resolution,
  frame rate and quality, a GIF or a picture (phase 9p, decision record 0152).
  *Music* opens the search for music and sounds (decision record 0156).
  A clip's colour, look, frame, background, chroma key, blend mode and
  stabilisation share a sheet; the selected clip is moved and pinched on the
  preview, and a long press on it in the timeline opens its menu (phase 9n,
  decision record 0153).

  Its look is dark, the picture the only colours (decision records 0145 and
  0147): what the editor has to say floats over the preview, so that nothing
  moves; an open sheet makes the preview smaller rather than hide it; and the
  preview can take the whole screen, the picture alone then: a tap on it plays
  or pauses, and nothing on it can be selected or moved.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";

  import { ticksPerFrame } from "$desktop/time/ticks";

  import BlurOverlay from "./BlurOverlay.svelte";
  import BlurPanel from "./BlurPanel.svelte";
  import BlurSheet from "./BlurSheet.svelte";
  import ClipMenuSheet from "./ClipMenuSheet.svelte";
  import ClipPictureOverlay from "./ClipPictureOverlay.svelte";
  import EditorTimeline from "./EditorTimeline.svelte";
  import CueWordsSheet from "./CueWordsSheet.svelte";
  import EditorNotice from "./EditorNotice.svelte";
  import ExportSheet from "./ExportSheet.svelte";
  import FindSoundSheet from "./FindSoundSheet.svelte";
  import FormatSheet from "./FormatSheet.svelte";
  import Icon from "./Icon.svelte";
  import KeyframeBar from "./KeyframeBar.svelte";
  import KeyframeCurveSheet from "./KeyframeCurveSheet.svelte";
  import LoadingLine from "./LoadingLine.svelte";
  import PicturePanel from "./PicturePanel.svelte";
  import PictureSheet from "./PictureSheet.svelte";
  import PlaceOverlay from "./PlaceOverlay.svelte";
  import PreviewSurface from "./PreviewSurface.svelte";
  import Slider from "./Slider.svelte";
  import SoundSheet from "./SoundSheet.svelte";
  import SpeedSheet from "./SpeedSheet.svelte";
  import SubtitleStyleSheet from "./SubtitleStyleSheet.svelte";
  import SubtitlesSheet from "./SubtitlesSheet.svelte";
  import TextSheet from "./TextSheet.svelte";
  import ToolRow from "./ToolRow.svelte";
  import TransitionSheet from "./TransitionSheet.svelte";
  import { clockOf } from "../editing/clock";
  import { frameRateOf } from "../editing/mainTrack";
  import { translate, translateDesktopText } from "../i18n/translate";
  import { pictureTransform } from "../preview/previewZoom";
  import { addBackStep } from "../state/backSteps";
  import { editorSession } from "../state/editorSession.svelte";
  import { keyboardSpace } from "../state/keyboardSpace.svelte";
  import { NOTICE_MILLISECONDS, NOTICE_WITH_UNDO_MILLISECONDS, onceRead } from "../state/noticeMoment";
  import { SMALLEST_PREVIEW_HEIGHT, previewCover, sheetSpace } from "../state/sheetSpace.svelte";

  let topBar: HTMLElement | undefined = $state();
  let timeRow: HTMLElement | undefined = $state();
  /** How much shorter the preview is, so that the open sheet does not hide it. */
  const cover = $derived.by(() => {
    if (!topBar || !timeRow || sheetSpace.height === 0) {
      return 0;
    }
    // Neither bar moves when the preview shrinks: its margin takes the place.
    const preview = { top: topBar.getBoundingClientRect().bottom, bottom: timeRow.getBoundingClientRect().top };
    return previewCover(sheetSpace.height, window.innerHeight, preview, SMALLEST_PREVIEW_HEIGHT);
  });

  const view = $derived(editorSession.view);
  const blurPhase = $derived(editorSession.blur.state.phase);
  const isTextSheetOpen = $derived(editorSession.title.isOpen);
  const picturePhase = $derived(editorSession.picture.phase);
  /** Whether the tool row gives way to a panel: a box to blur, a crop, a colour to key out. */
  const isOnAPanel = $derived(
    blurPhase === "drawing" || blurPhase === "tracking" || picturePhase === "cropping" || picturePhase === "pickingKey",
  );
  /** What the diamond beside the play button keys: the picture of a clip or a title, a sound's volume. */
  const keyed = $derived(isOnAPanel ? null : editorSession.keyframes.selection);
  const isEmpty = $derived(!view || view.durationTicks === 0);
  /** The picture, shown closer while a box to blur is placed. */
  const zoomedPicture = $derived.by(() => {
    const { cssWidth, cssHeight } = editorSession.previewArea;
    const zoom = editorSession.previewZoom;
    return view && zoom && cssWidth > 0
      ? pictureTransform(
          zoom,
          { width: cssWidth, height: cssHeight },
          { width: view.settings.canvasWidth, height: view.settings.canvasHeight },
        )
      : null;
  });
  /** The preview takes the whole screen. */
  let isFullScreen = $state(false);

  /** What the editor waits for, in words (`null`: nothing). */
  const loadingLabel = $derived.by(() => {
    const loading = editorSession.loading;
    if (loading === null) {
      return null;
    }
    // A single file: its number says nothing.
    return loading.total > 1 && loading.copied < loading.total
      ? translate("editor.loadingFiles", { copied: loading.copied, total: loading.total })
      : translate("editor.loadingProject");
  });
  const loadingFraction = $derived(
    editorSession.loading && editorSession.loading.total > 1 ? editorSession.loading.copied / editorSession.loading.total : null,
  );
  /** What stands in the preview before its first frame. */
  const previewPlaceholder = $derived(
    loadingLabel ?? translate(view && view.durationTicks === 0 ? "editor.noFrame" : "editor.loadingProject"),
  );

  // The phone's back button: out of the project, the selection first, and out
  // of the full screen; the panels and the sheets put their own steps over these.
  onMount(() => addBackStep(() => void editorSession.closeProject(), "project"));
  $effect(() => (editorSession.selectedClipId === null ? undefined : addBackStep(() => editorSession.select(null), "selection")));
  $effect(() => (isFullScreen ? addBackStep(() => (isFullScreen = false), "fullScreen") : undefined));

  // Leaving the app (home button, another app, the screen turned off) pauses
  // playback and a sound being listened to: they would otherwise go on in the
  // background.
  onMount(() => {
    const pauseWhenHidden = () => {
      if (document.hidden) {
        editorSession.pauseAndRest();
        editorSession.soundFinder.stopListening();
      }
    };
    document.addEventListener("visibilitychange", pauseWhenHidden);
    return () => document.removeEventListener("visibilitychange", pauseWhenHidden);
  });

  // A notice ("Undone: …") fades after a moment, counted from when it was
  // shown: the same words shown again start the moment again.
  $effect(() => {
    void editorSession.noticesShown;
    if (untrack(() => editorSession.notice === null || editorSession.isNoticeKept)) {
      return;
    }
    const moment = untrack(() => editorSession.canUndoNoticedStep) ? NOTICE_WITH_UNDO_MILLISECONDS : NOTICE_MILLISECONDS;
    return onceRead(() => (editorSession.notice = null), document, moment);
  });

  const preparedVideos = editorSession.preparedVideos;
  // Asked again after an edit: it may have added a video.
  $effect(() => {
    if (view?.revision !== undefined) {
      return preparedVideos.follow();
    }
  });
</script>

<main
  class="editor"
  class:full-screen={isFullScreen}
  class:on-text={isTextSheetOpen}
  style:--preview-cover={`${cover}px`}
  style:transform={keyboardSpace.slidBy > 0 ? `translateY(${keyboardSpace.slidBy}px)` : null}
>
  {#if !isFullScreen}
    <header class="top-bar" bind:this={topBar}>
      <button class="icon-button" type="button" aria-label={translate("editor.back")} onclick={() => editorSession.closeProject()}>
        <Icon name="close" size={24} />
      </button>
      {#if !loadingLabel && preparedVideos.current && preparedVideos.percent !== null}
        <span
          class="preparation"
          title={translate("editor.preparingVideos", {
            prepared: preparedVideos.current.preparedCount,
            total: preparedVideos.current.videoCount,
          })}
        >
          {translate("editor.preparation", { percent: preparedVideos.percent })}
        </span>
      {/if}
      <button class="size" type="button" aria-label={translate("editor.exportSettings")} disabled={isEmpty} onclick={() => editorSession.chooseExport()}>
        <span>{editorSession.exportChoices.sizeName}<Icon name="chevronDown" size={16} /></span>
      </button>
      <button class="export" type="button" onclick={() => editorSession.chooseExport()} disabled={isEmpty}>
        <span>{translate("editor.export")}</span>
      </button>
    </header>
    {#if loadingLabel}
      <LoadingLine label={loadingLabel} fraction={loadingFraction} />
    {:else if editorSession.soundFinder.isDownloading}
      <!-- Its sheet may be closed: the sound still comes. -->
      <LoadingLine label={translateDesktopText("sounds.downloading")} fraction={editorSession.soundFinder.downloadFraction} />
    {/if}
  {/if}

  <PreviewSurface
    target={editorSession}
    label={translate("editor.preview")}
    placeholder={previewPlaceholder}
    pictureTransform={zoomedPicture}
  >
    {#if isFullScreen}
      <!-- The play button below does the same for a keyboard and a screen reader. -->
      <div class="whole-picture" role="presentation" onclick={() => editorSession.togglePlayback()}></div>
    {:else}
      <BlurOverlay />
      <PlaceOverlay />
      <ClipPictureOverlay />
    {/if}
    <EditorNotice
      failure={editorSession.failure}
      notice={editorSession.notice ?? (view ? loadingLabel : null)}
      isNoticeKept={editorSession.isNoticeKept}
      onDismiss={() => (editorSession.failure = null)}
      onDismissNotice={() => (editorSession.notice = null)}
      onUndo={editorSession.canUndoNoticedStep ? () => void editorSession.undoNoticedStep() : null}
    />
  </PreviewSurface>

  {#if isFullScreen}
    <div class="scrub">
      <Slider
        label={translate("editor.timeline")}
        value={editorSession.playheadTicks}
        minimum={0}
        maximum={view?.durationTicks ?? 0}
        step={view ? ticksPerFrame(frameRateOf(view)) : 1}
        isBare
        format={clockOf}
        onMove={(ticks) => ticks !== null && editorSession.seek(ticks)}
        onCommit={(ticks) => editorSession.seek(ticks)}
      />
    </div>
  {/if}

  <div class="transport" bind:this={timeRow}>
    <div class="side">
      <button
        class="icon-button"
        type="button"
        aria-label={translate(isFullScreen ? "editor.leaveFullScreen" : "editor.fullScreen")}
        disabled={isEmpty || isOnAPanel}
        onclick={() => (isFullScreen = !isFullScreen)}
      >
        <Icon name={isFullScreen ? "minimize" : "stretch"} size={18} />
      </button>
      <span class="times">
        <span>{clockOf(editorSession.playheadTicks)}</span>
        <span class="duration">/ {clockOf(view?.durationTicks ?? 0)}</span>
      </span>
    </div>
    <button
      class="icon-button"
      type="button"
      aria-label={editorSession.isPlaying ? translate("editor.pause") : translate("editor.play")}
      onclick={() => editorSession.togglePlayback()}
      disabled={isEmpty || blurPhase === "drawing" || blurPhase === "tracking"}
    >
      <Icon name={editorSession.isPlaying ? "pause" : "play"} size={26} filled />
    </button>
    <div class="side end">
      {#if !isFullScreen}
        {#if keyed}
          <KeyframeBar target={keyed} label={translate("keyframes.label")} isDiamondAlone />
        {/if}
        <button class="icon-button" type="button" aria-label={translate("editor.undo")} disabled={!view?.undoLabel} onclick={() => editorSession.undo()}>
          <Icon name="undo" size={20} />
        </button>
        <button class="icon-button" type="button" aria-label={translate("editor.redo")} disabled={!view?.redoLabel} onclick={() => editorSession.redo()}>
          <Icon name="redo" size={20} />
        </button>
      {/if}
    </div>
  </div>

  <EditorTimeline isHidden={isFullScreen} />

  {#if !isFullScreen}
    {#if blurPhase === "drawing" || blurPhase === "tracking"}
      <BlurPanel />
    {:else if picturePhase === "cropping" || picturePhase === "pickingKey"}
      <PicturePanel />
    {:else}
      <ToolRow />
    {/if}
  {/if}

  {#if editorSession.exportState.phase !== "idle"}
    <ExportSheet />
  {/if}

  {#if editorSession.transcription.phase !== "closed"}
    <SubtitlesSheet />
  {/if}

  {#if editorSession.cueWords}
    <CueWordsSheet />
  {/if}

  {#if blurPhase === "sheet"}
    <BlurSheet />
  {/if}

  {#if editorSession.settings.sheet === "sound"}
    <SoundSheet />
  {:else if editorSession.settings.sheet === "speed"}
    <SpeedSheet />
  {/if}

  {#if editorSession.subtitleTools.styleTrackId !== null}
    <SubtitleStyleSheet />
  {/if}

  {#if editorSession.keyframes.curveSheet !== null}
    <KeyframeCurveSheet />
  {/if}

  {#if editorSession.transition.target}
    <TransitionSheet />
  {/if}

  {#if editorSession.soundFinder.isOpen}
    <FindSoundSheet />
  {/if}

  {#if editorSession.format.isOpen}
    <FormatSheet />
  {/if}

  {#if picturePhase === "sheet"}
    <PictureSheet />
  {/if}

  {#if editorSession.clipMenu.isOpen}
    <ClipMenuSheet />
  {/if}

  {#if isTextSheetOpen}
    <TextSheet />
  {/if}
</main>

<style>
  .editor {
    --timeline-height: 98px;
    height: 100%;
    display: flex;
    flex-direction: column;
    padding-top: var(--safe-top);
  }

  /* Over the text sheet's backdrop: a title is moved while its sheet is open. */
  .editor.on-text :global(.preview) {
    z-index: 11;
  }

  .editor.full-screen {
    padding-bottom: calc(8px + var(--safe-bottom));
  }

  .top-bar {
    display: flex;
    align-items: center;
    padding: 0 12px 4px 4px;
  }

  .icon-button {
    display: grid;
    place-items: center;
    width: var(--touch-target-small);
    height: var(--touch-target-small);
    padding: 0;
    border: none;
    border-radius: 50%;
    background: none;
  }

  .icon-button:active {
    background: var(--color-bg-hover);
  }

  .icon-button:disabled,
  .size:disabled,
  .export:disabled {
    opacity: 0.3;
  }

  /* The fingers' targets are taller than what is drawn. */
  .size,
  .export {
    min-height: var(--touch-target-small);
    padding: 0;
    border: none;
    background: none;
    font-size: 14px;
  }

  .preparation {
    min-width: 0;
    overflow: hidden;
    color: var(--color-text-muted);
    font-size: var(--font-size-label);
    font-variant-numeric: tabular-nums;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .size {
    margin-left: auto;
    font-weight: var(--font-weight-medium);
  }

  .export {
    margin-left: 8px;
    color: var(--color-on-accent);
    font-weight: var(--font-weight-semibold);
  }

  .size span,
  .export span {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 34px;
    border-radius: 17px;
  }

  .size span {
    padding: 0 10px 0 14px;
    background: var(--color-bg-raised);
  }

  .export span {
    padding: 0 18px;
    background: var(--color-accent);
  }

  .export:active span,
  .size:active span {
    opacity: 0.8;
  }

  .whole-picture {
    position: absolute;
    inset: 0;
  }

  .scrub {
    padding: 0 20px;
  }

  .transport {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    padding: 2px 4px;
  }

  .side {
    display: flex;
    align-items: center;
  }

  .side.end {
    justify-content: flex-end;
  }

  .times {
    display: flex;
    gap: 4px;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }

  .duration {
    color: var(--color-text-muted);
  }
</style>

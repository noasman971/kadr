<!--
  The editor (decision record 0047), built for a phone held upright: the
  project's name, undo, redo and export on top; the preview; the time and
  play; the touch timeline; and a row of tools within thumb reach at the
  bottom, which follows the selection (decision record 0140): with nothing
  selected, split at the playhead, add a video or a photo, add music (phase
  9k) and subtitles (automatic, decision record 0125, or by hand and from an
  `.srt` file, phase 9q); with a clip, split, blur (phase 9j), its sound and
  speed (phase 9m) and delete; with a subtitle cue, split, its words (phase
  9i), its track's style (phase 9q) and delete; with a sound, split, its
  sound and speed, and delete. The blur tool's box is drawn on the preview,
  and its panel takes the tools' place while it is open.

  *Text* (phase 9l, decision record 0150) adds a title at the playhead; with
  a title selected, the tools are split, its words, its style, its animation
  and delete, and its box on the preview moves and pinches it.

  *Transition* with a clip selected, or a tap on a cut of the timeline,
  opens the transition sheet (phase 9o, decision record 0151).

  *Format*, with nothing selected, opens the project's shape, background
  colour and frame rate; the export sheet chooses the video's resolution,
  frame rate and quality, a GIF or a picture (phase 9p, decision record 0152).
  *Picture*, with a clip selected, opens its colour, look, frame, background,
  chroma key, blend mode and stabilisation; the selected clip is moved and
  pinched on the preview, and a long press on it in the timeline opens its
  menu (phase 9n, decision record 0153).

  Its look is dark, the picture the only colours (phase 9s, decision record
  0145): with something selected, the tool row starts with the way back to the
  tools of the whole project, and an open sheet makes the preview smaller
  rather than hide it.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";

  import { formatTimecode } from "$desktop/time/ticks";

  import BlurOverlay from "./BlurOverlay.svelte";
  import BlurPanel from "./BlurPanel.svelte";
  import BlurSheet from "./BlurSheet.svelte";
  import ClipMenuSheet from "./ClipMenuSheet.svelte";
  import ClipPictureOverlay from "./ClipPictureOverlay.svelte";
  import EditorTimeline from "./EditorTimeline.svelte";
  import CueWordsSheet from "./CueWordsSheet.svelte";
  import ExportSheet from "./ExportSheet.svelte";
  import FormatSheet from "./FormatSheet.svelte";
  import Icon from "./Icon.svelte";
  import KeyframeBar from "./KeyframeBar.svelte";
  import KeyframeCurveSheet from "./KeyframeCurveSheet.svelte";
  import LoadingLine from "./LoadingLine.svelte";
  import PicturePanel from "./PicturePanel.svelte";
  import PictureSheet from "./PictureSheet.svelte";
  import PreviewSurface from "./PreviewSurface.svelte";
  import SoundSheet from "./SoundSheet.svelte";
  import SpeedSheet from "./SpeedSheet.svelte";
  import SubtitleStyleSheet from "./SubtitleStyleSheet.svelte";
  import SubtitlesSheet from "./SubtitlesSheet.svelte";
  import TitleAnimationSheet from "./TitleAnimationSheet.svelte";
  import TitleOverlay from "./TitleOverlay.svelte";
  import TitleStyleSheet from "./TitleStyleSheet.svelte";
  import TitleWordsSheet from "./TitleWordsSheet.svelte";
  import TransitionSheet from "./TransitionSheet.svelte";
  import { frameRateOf } from "../editing/mainTrack";
  import { hasSoundSettings, hasSpeedSettings } from "../editing/soundAndSpeed";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { previewCover, sheetSpace } from "../state/sheetSpace.svelte";

  /** What an open sheet leaves of the preview at least, in CSS pixels. */
  const SMALLEST_PREVIEW_HEIGHT = 160;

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
  const frameRate = $derived(view ? frameRateOf(view) : { numerator: 30, denominator: 1 });
  const blurPhase = $derived(editorSession.blur.state.phase);
  /** What the tools act on: a clip of the main track, a subtitle cue, a title, a sound on a sound lane, or nothing. */
  const selection = $derived<"cue" | "title" | "clip" | "sound" | "nothing">(
    editorSession.selectedCue
      ? "cue"
      : editorSession.selectedTitle
        ? "title"
        : editorSession.selectedClip
          ? "clip"
          : editorSession.selectedAudioClip
            ? "sound"
            : "nothing",
  );
  const titleSheet = $derived(editorSession.title.sheet);
  const selectedVideo = $derived(editorSession.selectedClip?.kind === "video" ? editorSession.selectedClip : null);
  const picturePhase = $derived(editorSession.picture.phase);
  /** Whether the tool row gives way to a panel: a box to blur, a crop, a colour to key out. */
  const isOnAPanel = $derived(
    blurPhase === "drawing" || blurPhase === "tracking" || picturePhase === "cropping" || picturePhase === "pickingKey",
  );
  /** What the diamond beside the play button keys: the picture of a clip or a title, a sound's volume. */
  const keyed = $derived(isOnAPanel ? null : editorSession.keyframes.selection);
  const hasCurve = $derived(keyed !== null && editorSession.keyframes.placeOf(keyed).stretchStart !== null);
  /** The clip or sound the Sound and Speed tools act on. */
  const selectedMedia = $derived(editorSession.selectedClip ?? editorSession.selectedAudioClip?.clip ?? null);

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

  // Leaving the app (home button, another app, the screen turned off) pauses
  // playback: its sound would otherwise go on in the background.
  onMount(() => {
    const pauseWhenHidden = () => {
      if (document.hidden) {
        editorSession.pause();
      }
    };
    document.addEventListener("visibilitychange", pauseWhenHidden);
    return () => document.removeEventListener("visibilitychange", pauseWhenHidden);
  });

  // A notice ("Undone: …") fades after a moment, counted from when it was
  // shown: the same words shown again start the moment again.
  $effect(() => {
    void editorSession.noticesShown;
    if (untrack(() => editorSession.notice) === null) {
      return;
    }
    const timer = setTimeout(() => (editorSession.notice = null), 2500);
    return () => clearTimeout(timer);
  });
</script>

<main class="editor" style:--preview-cover={`${cover}px`}>
  <header class="top-bar" bind:this={topBar}>
    <button class="icon-button" type="button" aria-label={translate("editor.back")} disabled={!view} onclick={() => editorSession.closeProject()}>
      <Icon name="chevronLeft" size={26} />
    </button>
    <span class="name">{view?.name ?? ""}</span>
    <button
      class="icon-button"
      type="button"
      aria-label={translate("editor.undo")}
      disabled={!view?.undoLabel}
      onclick={() => editorSession.undo()}
    >
      <Icon name="undo" size={22} />
    </button>
    <button
      class="icon-button"
      type="button"
      aria-label={translate("editor.redo")}
      disabled={!view?.redoLabel}
      onclick={() => editorSession.redo()}
    >
      <Icon name="redo" size={22} />
    </button>
    <button class="export" type="button" onclick={() => editorSession.chooseExport()} disabled={!view || view.durationTicks === 0}>
      <span>{translate("editor.export")}</span>
    </button>
  </header>
  {#if loadingLabel}
    <LoadingLine label={loadingLabel} fraction={loadingFraction} />
  {/if}

  <PreviewSurface target={editorSession} label={translate("editor.preview")} placeholder={previewPlaceholder}>
    <BlurOverlay />
    <TitleOverlay />
    <ClipPictureOverlay />
  </PreviewSurface>

  <div class="time-row" bind:this={timeRow}>
    <span class="times">
      <span class="time">{formatTimecode(editorSession.playheadTicks, frameRate)}</span>
      <span class="duration">/ {formatTimecode(view?.durationTicks ?? 0, frameRate)}</span>
    </span>
    <button
      class="play"
      type="button"
      aria-label={editorSession.isPlaying ? translate("editor.pause") : translate("editor.play")}
      onclick={() => editorSession.togglePlayback()}
      disabled={!view || view.durationTicks === 0 || blurPhase === "drawing" || blurPhase === "tracking"}
    >
      <Icon name={editorSession.isPlaying ? "pause" : "play"} size={28} filled />
    </button>
    {#if keyed}
      <KeyframeBar target={keyed} label={translate("keyframes.label")} />
    {:else}
      <span class="times"></span>
    {/if}
  </div>

  {#if editorSession.failure}
    <p class="message failure" role="alert">
      {editorSession.failure}
      <button class="dismiss" type="button" onclick={() => (editorSession.failure = null)}>
        {translate("failure.dismiss")}
      </button>
    </p>
  {:else if loadingLabel && view}
    <p class="message" role="status">{loadingLabel}</p>
  {:else if editorSession.notice}
    <p class="message" role="status">{editorSession.notice}</p>
  {:else if blurPhase === "drawing" || blurPhase === "tracking"}
    <p class="message"></p>
  {:else if editorSession.selectedCue}
    <p class="message hint">{translate("editor.cueHint")}</p>
  {:else if editorSession.selectedTitle}
    <p class="message hint">{translate("editor.titleHint")}</p>
  {:else if editorSession.picture.selectedPictureClip && picturePhase === "closed"}
    <p class="message hint">{translate("editor.clipHint")}</p>
  {:else if editorSession.selectedClipId === null}
    <p class="message hint">{translate("editor.selectHint")}</p>
  {/if}

  <EditorTimeline />

  {#if blurPhase === "drawing" || blurPhase === "tracking"}
    <BlurPanel />
  {:else if picturePhase === "cropping" || picturePhase === "pickingKey"}
    <PicturePanel />
  {:else}
    <div class="tool-row">
      {#if selection !== "nothing"}
        <button class="all-tools" type="button" aria-label={translate("editor.allTools")} onclick={() => editorSession.select(null)}>
          <Icon name="chevronLeft" size={22} />
        </button>
      {/if}
      <nav class="toolbar" aria-label={translate("editor.tools")}>
        <button class="tool" type="button" disabled={!editorSession.canSplit} onclick={() => editorSession.splitAtPlayhead()}>
          <Icon name="scissors" size={24} />
          <span>{translate("editor.split")}</span>
        </button>
        {#if selection === "nothing"}
          <button class="tool" type="button" disabled={editorSession.isBusy} onclick={() => editorSession.addMedia()}>
            <Icon name="plus" size={24} />
            <span>{translate("editor.add")}</span>
          </button>
          <button class="tool" type="button" disabled={editorSession.isBusy} onclick={() => editorSession.addMusic()}>
            <Icon name="music" size={24} />
            <span>{translate("editor.music")}</span>
          </button>
          <button class="tool" type="button" disabled={!view} onclick={() => editorSession.title.openNewTitle()}>
            <Icon name="type" size={24} />
            <span>{translate("editor.text")}</span>
          </button>
          <button class="tool" type="button" disabled={!view || view.durationTicks === 0} onclick={() => editorSession.openSubtitles()}>
            <Icon name="captions" size={24} />
            <span>{translate("editor.subtitles")}</span>
          </button>
          <button class="tool" type="button" disabled={!view} onclick={() => editorSession.format.open()}>
            <Icon name="frame" size={24} />
            <span>{translate("editor.format")}</span>
          </button>
        {:else if selection === "clip"}
          <button
            class="tool"
            type="button"
            disabled={selectedVideo === null}
            onclick={() => selectedVideo && editorSession.blur.open(selectedVideo.id)}
          >
            <Icon name="scanFace" size={24} />
            <span>{translate("editor.blur")}</span>
          </button>
        {/if}
        {#if selectedMedia && (selection === "clip" || selection === "sound")}
          {@const media = selectedMedia}
          {#if hasSoundSettings(media)}
            <button class="tool" type="button" onclick={() => editorSession.settings.open("sound", media.id)}>
              <Icon name="volume" size={24} />
              <span>{translate("editor.sound")}</span>
            </button>
          {/if}
          {#if hasSpeedSettings(media)}
            <button class="tool" type="button" onclick={() => editorSession.settings.open("speed", media.id)}>
              <Icon name="gauge" size={24} />
              <span>{translate("editor.speed")}</span>
            </button>
          {/if}
        {/if}
        {#if selection === "clip"}
          <button
            class="tool"
            type="button"
            disabled={editorSession.picture.selectedPictureClip === null}
            onclick={() => editorSession.picture.open()}
          >
            <Icon name="palette" size={24} />
            <span>{translate("editor.picture")}</span>
          </button>
          <button
            class="tool"
            type="button"
            disabled={!editorSession.selectedClip?.transitions.canHaveTransitions}
            onclick={() => editorSession.selectedClip && editorSession.transition.openForClip(editorSession.selectedClip.id)}
          >
            <Icon name="arrowLeftRight" size={24} />
            <span>{translate("editor.transition")}</span>
          </button>
        {:else if selection === "title"}
          <button class="tool" type="button" onclick={() => editorSession.title.open("words")}>
            <Icon name="type" size={24} />
            <span>{translate("title.words")}</span>
          </button>
          <button class="tool" type="button" onclick={() => editorSession.title.open("style")}>
            <Icon name="palette" size={24} />
            <span>{translate("title.style")}</span>
          </button>
          <button class="tool" type="button" onclick={() => editorSession.title.open("animation")}>
            <Icon name="film" size={24} />
            <span>{translate("title.animation")}</span>
          </button>
        {:else if selection === "cue"}
          <button class="tool" type="button" onclick={() => editorSession.openCueWords()}>
            <Icon name="type" size={24} />
            <span>{translate("editor.editCueWords")}</span>
          </button>
          <button
            class="tool"
            type="button"
            onclick={() => editorSession.selectedCue && editorSession.subtitleTools.openStyle(editorSession.selectedCue.track.id)}
          >
            <Icon name="palette" size={24} />
            <span>{translate("editor.cueStyle")}</span>
          </button>
        {/if}
        {#if keyed && hasCurve}
          {@const target = keyed}
          <button class="tool" type="button" onclick={() => editorSession.keyframes.openCurve(target)}>
            <Icon name="spline" size={24} />
            <span>{translate("keyframes.curve")}</span>
          </button>
        {/if}
        {#if selection !== "nothing"}
          <button class="tool" type="button" onclick={() => editorSession.deleteSelected()}>
            <Icon name="trash" size={24} />
            <span>{translate("editor.delete")}</span>
          </button>
        {/if}
      </nav>
    </div>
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

  {#if editorSession.format.isOpen}
    <FormatSheet />
  {/if}

  {#if picturePhase === "sheet"}
    <PictureSheet />
  {/if}

  {#if editorSession.clipMenu.isOpen}
    <ClipMenuSheet />
  {/if}

  {#if titleSheet === "newTitle" || titleSheet === "words"}
    <TitleWordsSheet />
  {:else if titleSheet === "style"}
    <TitleStyleSheet />
  {:else if titleSheet === "animation"}
    <TitleAnimationSheet />
  {/if}
</main>

<style>
  .editor {
    --timeline-height: 112px;
    height: 100%;
    display: flex;
    flex-direction: column;
    padding-top: var(--safe-top);
  }

  .top-bar {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 2px 12px 2px 2px;
  }

  .name {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--font-weight-semibold);
  }

  .icon-button {
    display: flex;
    align-items: center;
    justify-content: center;
    min-width: var(--touch-target);
    min-height: var(--touch-target);
    border: none;
    background: none;
  }

  .icon-button:disabled,
  .tool:disabled,
  .play:disabled,
  .export:disabled {
    opacity: 0.35;
  }

  /* The finger's target is taller than what is drawn. */
  .export {
    min-height: var(--touch-target-small);
    margin-left: 6px;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-on-accent);
    font-weight: var(--font-weight-semibold);
  }

  .export span {
    display: flex;
    align-items: center;
    height: 34px;
    padding: 0 16px;
    border-radius: 8px;
    background: var(--color-accent);
  }

  .time-row {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    padding: 2px 8px 2px 16px;
    font-size: var(--font-size-label);
    font-variant-numeric: tabular-nums;
  }

  .times {
    display: flex;
    gap: 6px;
  }

  .duration {
    color: var(--color-text-muted);
  }

  .message {
    margin: 0;
    padding: 4px 16px 6px;
    min-height: 28px;
    border: none;
    background: none;
    text-align: center;
    font-size: var(--font-size-label);
    color: var(--color-text-muted);
  }

  .failure {
    color: var(--color-danger);
  }

  .dismiss {
    min-height: var(--touch-target-small);
    padding: 0 8px;
    border: none;
    background: none;
    color: var(--color-text);
    text-decoration: underline;
  }

  .tool-row {
    display: flex;
    align-items: center;
    padding: 6px 0 calc(6px + var(--safe-bottom));
  }

  /* One row the thumb scrolls when the tools outgrow the screen. */
  .toolbar {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 2px;
    overflow-x: auto;
    scrollbar-width: none;
    padding: 0 8px;
  }

  .all-tools {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 44px;
    height: 56px;
    margin-left: 8px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
  }

  .tool {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    min-width: 66px;
    min-height: 60px;
    padding: 0 6px;
    justify-content: center;
    border: none;
    border-radius: var(--control-radius);
    background: none;
    font-size: var(--font-size-tool);
  }

  .tool:active,
  .all-tools:active,
  .icon-button:active {
    background: var(--color-bg-hover);
  }

  .icon-button {
    border-radius: 50%;
  }

  .play {
    display: flex;
    align-items: center;
    justify-content: center;
    width: var(--touch-target);
    height: var(--touch-target);
    border: none;
    border-radius: 50%;
    background: none;
    color: var(--color-text);
  }
</style>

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

<main class="editor">
  <header class="top-bar">
    <button class="icon-button" type="button" aria-label={translate("editor.back")} onclick={() => editorSession.closeProject()}>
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
      {translate("editor.export")}
    </button>
  </header>

  <PreviewSurface target={editorSession} label={translate("editor.preview")} placeholder={translate("editor.noFrame")}>
    <BlurOverlay />
    <TitleOverlay />
    <ClipPictureOverlay />
  </PreviewSurface>

  <div class="time-row">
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
      <Icon name={editorSession.isPlaying ? "pause" : "play"} size={26} filled />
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
    gap: 4px;
    padding: 4px 12px 4px 4px;
  }

  .name {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--font-size-title);
    font-weight: 600;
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

  .export {
    min-height: 36px;
    padding: 0 16px;
    border: none;
    border-radius: 18px;
    background: var(--color-accent);
    color: var(--color-on-accent);
    font-weight: 600;
  }

  .time-row {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    padding: 4px 16px 2px;
    font-variant-numeric: tabular-nums;
  }

  .times {
    display: flex;
    gap: 6px;
  }

  .duration {
    color: var(--color-text-secondary);
  }

  .message {
    margin: 0;
    padding: 4px 16px;
    min-height: 28px;
    border: none;
    background: none;
    text-align: center;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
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

  /* One row the thumb scrolls when the tools outgrow the screen. */
  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-around;
    gap: 4px;
    overflow-x: auto;
    padding: 8px 12px calc(8px + var(--safe-bottom));
  }

  .tool {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    min-width: 72px;
    min-height: var(--touch-target-large);
    justify-content: center;
    border: none;
    background: none;
    font-size: var(--font-size-label);
  }

  .play {
    display: flex;
    align-items: center;
    justify-content: center;
    width: var(--touch-target);
    height: var(--touch-target);
    border: none;
    border-radius: 50%;
    background: var(--color-accent);
    color: var(--color-on-accent);
  }
</style>

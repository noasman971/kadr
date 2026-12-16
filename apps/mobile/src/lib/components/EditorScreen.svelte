<!--
  The editor (decision record 0047), built for a phone held upright: the
  project's name, undo, redo, automatic subtitles (decision record 0125) and
  export on top; the preview; the time; the touch timeline; and the tools
  within thumb reach at the bottom: split at the playhead, play, delete the
  selected clip or subtitle cue. A selected cue's words open in a sheet
  (phase 9i).
-->
<script lang="ts">
  import { onMount } from "svelte";

  import { formatTimecode } from "$desktop/time/ticks";

  import EditorTimeline from "./EditorTimeline.svelte";
  import CueWordsSheet from "./CueWordsSheet.svelte";
  import ExportSheet from "./ExportSheet.svelte";
  import Icon from "./Icon.svelte";
  import PreviewSurface from "./PreviewSurface.svelte";
  import SubtitlesSheet from "./SubtitlesSheet.svelte";
  import { frameRateOf } from "../editing/mainTrack";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const view = $derived(editorSession.view);
  const frameRate = $derived(view ? frameRateOf(view) : { numerator: 30, denominator: 1 });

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

  // A notice ("Undone: …") fades after a moment.
  $effect(() => {
    if (editorSession.notice === null) {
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
    <button
      class="icon-button"
      type="button"
      aria-label={translate("editor.subtitles")}
      disabled={!view || view.durationTicks === 0}
      onclick={() => editorSession.openSubtitles()}
    >
      <Icon name="captions" size={22} />
    </button>
    <button class="export" type="button" onclick={() => editorSession.chooseExport()} disabled={!view || view.durationTicks === 0}>
      {translate("editor.export")}
    </button>
  </header>

  <PreviewSurface target={editorSession} label={translate("editor.preview")} placeholder={translate("editor.noFrame")} />

  <div class="time-row">
    <span class="time">{formatTimecode(editorSession.playheadTicks, frameRate)}</span>
    <span class="duration">/ {formatTimecode(view?.durationTicks ?? 0, frameRate)}</span>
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
  {:else if editorSession.selectedCue}
    <p class="message hint">
      {translate("editor.cueHint")}
      <button class="inline-action" type="button" onclick={() => editorSession.openCueWords()}>
        {translate("editor.editCueWords")}
      </button>
    </p>
  {:else if editorSession.selectedClipId === null}
    <p class="message hint">{translate("editor.selectHint")}</p>
  {/if}

  <EditorTimeline />

  <nav class="toolbar" aria-label="Tools">
    <button class="tool" type="button" disabled={!editorSession.canSplit} onclick={() => editorSession.splitAtPlayhead()}>
      <Icon name="scissors" size={24} />
      <span>{translate("editor.split")}</span>
    </button>
    <button
      class="play"
      type="button"
      aria-label={editorSession.isPlaying ? translate("editor.pause") : translate("editor.play")}
      onclick={() => editorSession.togglePlayback()}
      disabled={!view || view.durationTicks === 0}
    >
      <Icon name={editorSession.isPlaying ? "pause" : "play"} size={30} filled />
    </button>
    <button
      class="tool"
      type="button"
      disabled={editorSession.selectedClipId === null}
      onclick={() => editorSession.deleteSelected()}
    >
      <Icon name="trash" size={24} />
      <span>{translate("editor.delete")}</span>
    </button>
  </nav>

  {#if editorSession.exportState.phase !== "idle"}
    <ExportSheet />
  {/if}

  {#if editorSession.transcription.phase !== "closed"}
    <SubtitlesSheet />
  {/if}

  {#if editorSession.cueWords}
    <CueWordsSheet />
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
    display: flex;
    justify-content: center;
    gap: 6px;
    padding: 6px 0 2px;
    font-variant-numeric: tabular-nums;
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

  .inline-action {
    min-height: var(--touch-target-small);
    padding: 0 8px;
    border: none;
    background: none;
    color: var(--color-accent);
    font-weight: 600;
  }

  .dismiss {
    min-height: var(--touch-target-small);
    padding: 0 8px;
    border: none;
    background: none;
    color: var(--color-text);
    text-decoration: underline;
  }

  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-around;
    padding: 8px 12px calc(8px + var(--safe-bottom));
  }

  .tool {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    min-width: var(--touch-target-large);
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
    width: var(--touch-target-large);
    height: var(--touch-target-large);
    border: none;
    border-radius: 50%;
    background: var(--color-accent);
    color: var(--color-on-accent);
  }
</style>

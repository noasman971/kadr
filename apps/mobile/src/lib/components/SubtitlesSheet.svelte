<!--
  Subtitles on the phone. By hand (phase 9q, decision record 0143): a cue added
  at the playhead, its words opened at once, or the cues of an `.srt` file
  chosen in the phone's files, each one undo step.
  Automatic subtitles (decision record 0125): choose the language
  spoken and the model, then Kadr recognises the timeline's speech on the phone
  and adds the cues on a new subtitle track, as one undo step. A model missing
  from the phone is downloaded only once the sheet has said its size and where
  it comes from, and the user tapped the button that says so. Closing the sheet
  stops a transcription.
-->
<script lang="ts">
  import type { SpeechModelName, SpeechModelView, TranscriptionStage } from "$desktop/api/types";
  import { DETECTED_LANGUAGE, TRANSCRIPTION_LANGUAGES } from "$desktop/subtitles/transcription";

  import BottomSheet from "./BottomSheet.svelte";
  import { systemLanguage, translate } from "../i18n/translate";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { editorSession } from "../state/editorSession.svelte";

  const state = $derived(editorSession.transcription);
  const languageNames = new Intl.DisplayNames([systemLanguage()], { type: "language" });

  const MODEL_LABELS: Record<SpeechModelName, MobileMessageKey> = {
    fast: "subtitles.model.fast",
    balanced: "subtitles.model.balanced",
    accurate: "subtitles.model.accurate",
  };

  const STAGE_MESSAGES: Record<TranscriptionStage, MobileMessageKey> = {
    downloadingModel: "subtitles.stage.downloadingModel",
    loadingModel: "subtitles.stage.loadingModel",
    mixingSound: "subtitles.stage.mixingSound",
    recognisingSpeech: "subtitles.stage.recognisingSpeech",
  };

  const chosenModel = $derived.by((): SpeechModelView | undefined => {
    if (state.phase !== "choosing" || !state.models) {
      return undefined;
    }
    return state.models.models.find((model) => model.name === editorSession.chosenSpeechModel);
  });
  const needsDownload = $derived(chosenModel !== undefined && !chosenModel.isDownloaded);

  function languageName(code: string): string {
    return languageNames.of(code) ?? code;
  }

  function percentOf(fraction: number): number {
    return Math.floor(Math.min(1, Math.max(0, fraction)) * 100);
  }
</script>

<BottomSheet title={translate("subtitles.title")} onClose={() => editorSession.closeSubtitles()}>
  <div class="body">
    {#if state.phase === "choosing"}
      <p class="detail">{translate("subtitles.intro")}</p>
      {#if !editorSession.hasSound}
        <p role="alert">{translate("subtitles.noSound")}</p>
      {/if}

      <label class="field">
        <span>{translate("subtitles.language")}</span>
        <select bind:value={editorSession.chosenSpeechLanguage}>
          <option value={DETECTED_LANGUAGE}>{translate("subtitles.language.detect")}</option>
          {#each TRANSCRIPTION_LANGUAGES as code (code)}
            <option value={code}>{languageName(code)}</option>
          {/each}
        </select>
      </label>

      {#if state.models === null}
        <p role="status">{translate("subtitles.loadingModels")}</p>
      {:else}
        <fieldset>
          <legend>{translate("subtitles.model")}</legend>
          {#each state.models.models as model (model.name)}
            <label class="model">
              <input type="radio" name="speech-model" value={model.name} bind:group={editorSession.chosenSpeechModel} />
              <span class="model-name">{translate(MODEL_LABELS[model.name])}</span>
              <span class="detail">
                {translate("subtitles.size", { size: model.sizeInMegabytes })}{model.isDownloaded
                  ? ` · ${translate("subtitles.onPhone")}`
                  : ""}
              </span>
            </label>
          {/each}
        </fieldset>
        <p class="detail">{translate("subtitles.modelHint")}</p>

        {#if chosenModel && needsDownload}
          <p class="notice">
            {translate("subtitles.downloadNotice", { size: chosenModel.sizeInMegabytes, source: state.models.source })}
          </p>
          <button
            type="button"
            class="primary"
            disabled={!editorSession.hasSound}
            onclick={() => editorSession.startTranscription(true)}
          >
            {translate("subtitles.downloadAndStart", { size: chosenModel.sizeInMegabytes })}
          </button>
        {:else}
          <button
            type="button"
            class="primary"
            disabled={!chosenModel || !editorSession.hasSound}
            onclick={() => editorSession.startTranscription(false)}
          >
            {translate("subtitles.start")}
          </button>
        {/if}
      {/if}

      <h3 class="heading">{translate("subtitles.byHand")}</h3>
      <div class="by-hand">
        <button type="button" class="secondary" onclick={() => void editorSession.subtitleTools.addHere()}>
          {translate("subtitles.addHere")}
        </button>
        <button
          type="button"
          class="secondary"
          disabled={editorSession.isBusy}
          onclick={() => void editorSession.subtitleTools.importFile()}
        >
          {translate("subtitles.importFile")}
        </button>
      </div>
    {:else if state.phase === "running"}
      <p role="status">{translate(STAGE_MESSAGES[state.stage], { percent: percentOf(state.fraction) })}</p>
      {#if state.stage === "loadingModel"}
        <progress></progress>
      {:else}
        <progress max="1" value={state.fraction}></progress>
      {/if}
      <p class="detail">{translate("subtitles.keepOpen")}</p>
      <button type="button" class="secondary" onclick={() => editorSession.stopTranscription()}>
        {translate("subtitles.stop")}
      </button>
    {:else if state.phase === "failed"}
      <p role="alert">{state.message}</p>
      {#if state.details && state.details !== state.message}
        <p class="detail">{state.details}</p>
      {/if}
      <button type="button" class="primary" onclick={() => editorSession.retrySubtitles()}>
        {translate("subtitles.retry")}
      </button>
      <button type="button" class="secondary" onclick={() => editorSession.closeSubtitles()}>
        {translate("subtitles.close")}
      </button>
    {/if}
  </div>
</BottomSheet>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  p {
    margin: 0;
  }

  .by-hand {
    display: flex;
    gap: 8px;
  }

  .by-hand button {
    flex: 1 1 0;
    padding: 6px 8px;
  }

  .heading {
    margin: 8px 0 0;
    font-size: var(--font-size-label);
    font-weight: var(--font-weight-regular);
    color: var(--color-text-secondary);
  }

  .detail {
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
    overflow-wrap: anywhere;
  }

  .notice {
    font-size: var(--font-size-label);
  }

  .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  select {
    min-width: 0;
    min-height: var(--touch-target-small);
    padding: 0 12px;
    border: none;
    border-radius: var(--control-radius);
    background: var(--color-bg-active);
    color: var(--color-text);
    font: inherit;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
    padding: 0;
    border: none;
  }

  legend {
    padding: 0 0 4px;
  }

  .model {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: var(--touch-target);
  }

  .model input {
    width: 20px;
    height: 20px;
  }

  .model-name {
    flex: 1 1 auto;
  }

  progress {
    width: 100%;
    height: 8px;
  }

  button {
    min-height: var(--touch-target);
    border: none;
    border-radius: var(--control-radius);
    font-weight: 600;
  }

  button:disabled {
    opacity: 0.35;
  }

  .primary {
    background: var(--color-accent);
    color: var(--color-on-accent);
  }

  .secondary {
    background: var(--color-bg-active);
  }
</style>

<!--
  Automatic subtitles (docs/desktop-app.md, "Automatic subtitles", decision
  record 0057): the speech of the whole timeline is recognised on this computer
  and becomes subtitle cues, on a new track or replacing a track's cues. A
  missing model is downloaded once, only after the user clicked a button that
  names its size and where it comes from. Nothing changes in the project before
  the transcription ends; the cues are then added as one undo step.
-->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";

  import { backend } from "../../api/backend";
  import type { SpeechModelName, SpeechModelsView, TranscriptionProgress } from "../../api/types";
  import { t, trackDisplayName, translations } from "../../i18n/i18n.svelte";
  import { describeError, isSupersededError } from "../../state/errors";
  import { editor } from "../../state/editor.svelte";
  import {
    DETECTED_LANGUAGE,
    TRANSCRIPTION_LANGUAGES,
    findModel,
    modelLabelKey,
    replaceableSubtitleTracks,
    stageMessageKey,
    timelineHasSound,
  } from "../../subtitles/transcription";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Icon from "../../ui/Icon.svelte";

  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();

  /** `""` puts the cues on a new track; otherwise the id of the track whose cues are replaced. */
  const NEW_TRACK = "";

  let models = $state<SpeechModelsView | null>(null);
  let modelName = $state<SpeechModelName>("balanced");
  let language = $state<string>(DETECTED_LANGUAGE);
  let destination = $state<string>(NEW_TRACK);
  let phase = $state<"choosing" | "running" | "failed">("choosing");
  let progress = $state<TranscriptionProgress | null>(null);
  let failure = $state("");
  let failureDetails = $state("");
  /** Increases with every start or stop, so a late answer is ignored. */
  let runNumber = 0;

  const tracks = $derived(editor.view?.tracks ?? []);
  const subtitleTracks = $derived(replaceableSubtitleTracks(tracks));
  const hasSound = $derived(timelineHasSound(tracks));
  const chosenModel = $derived(models ? findModel(models.models, modelName) : undefined);
  const needsDownload = $derived(chosenModel !== undefined && !chosenModel.isDownloaded);
  const canStart = $derived(models !== null && hasSound && phase !== "running");
  const languageNames = $derived(new Intl.DisplayNames([translations.language], { type: "language" }));

  onMount(async () => {
    try {
      models = await backend.listSpeechModels();
      modelName = models.defaultModel;
    } catch (error) {
      showFailure(error);
    }
  });

  onDestroy(() => {
    runNumber += 1;
    void backend.stopTranscription().catch(() => undefined);
  });

  function languageName(code: string): string {
    return languageNames.of(code) ?? code;
  }

  function showFailure(error: unknown): void {
    const described = describeError(error);
    failure = described.message;
    failureDetails = described.details ?? "";
    phase = "failed";
  }

  async function transcribe(): Promise<void> {
    const thisRun = ++runNumber;
    phase = "running";
    progress = null;
    try {
      const transcript = await backend.transcribeSpeech(
        {
          model: modelName,
          language: language === DETECTED_LANGUAGE ? null : language,
          range: null,
          allowModelDownload: needsDownload,
        },
        (update) => {
          if (thisRun === runNumber) {
            progress = update;
          }
        },
      );
      if (thisRun !== runNumber) {
        return;
      }
      const createdClipIds = await editor.addTranscribedSubtitles({
        cues: transcript.cues,
        language: transcript.language,
        range: transcript.range,
        trackId: destination === NEW_TRACK ? null : Number(destination),
        soundLayout: transcript.soundLayout,
      });
      if (createdClipIds.length > 0) {
        editor.selectedClipIds = createdClipIds;
      }
      onClose();
    } catch (error) {
      if (thisRun === runNumber && !isSupersededError(error)) {
        showFailure(error);
      }
    }
  }

  function stop(): void {
    runNumber += 1;
    void backend.stopTranscription().catch(() => undefined);
    phase = "choosing";
    progress = null;
    void refreshModels();
  }

  /** A model may have finished downloading before the stop. */
  async function refreshModels(): Promise<void> {
    try {
      models = await backend.listSpeechModels();
    } catch {
      // The list shown stays as it was.
    }
  }

  function megabytes(size: number): string {
    return translations.formatNumber(size, 0);
  }
</script>

<Dialog title={t("transcription.title")} widthInPixels={560} {onClose}>
  <p class="intro">{t("transcription.intro")}</p>

  <div class="settings">
    <label for="transcription-language">{t("transcription.language")}</label>
    <select id="transcription-language" bind:value={language} disabled={phase === "running"}>
      <option value={DETECTED_LANGUAGE}>{t("transcription.language.detect")}</option>
      {#each TRANSCRIPTION_LANGUAGES as code (code)}
        <option value={code}>{languageName(code)}</option>
      {/each}
    </select>

    <label for="transcription-model">{t("transcription.model")}</label>
    <select id="transcription-model" bind:value={modelName} disabled={phase === "running" || models === null}>
      {#each models?.models ?? [] as model (model.name)}
        <option value={model.name}>
          {t(modelLabelKey(model.name))} · {megabytes(model.sizeInMegabytes)} {t("transcription.megabytes")}{model.isDownloaded
            ? ` · ${t("transcription.downloaded")}`
            : ""}
        </option>
      {/each}
    </select>

    <label for="transcription-destination">{t("transcription.destination")}</label>
    <select id="transcription-destination" bind:value={destination} disabled={phase === "running"}>
      <option value={NEW_TRACK}>{t("transcription.destination.newTrack")}</option>
      {#each subtitleTracks as track (track.id)}
        <option value={String(track.id)}>
          {t("transcription.destination.replace", { name: trackDisplayName(track.name) })}
        </option>
      {/each}
    </select>
  </div>
  <p class="hint">{t("transcription.modelHint")}</p>

  <div class="result" aria-live="polite">
    {#if !hasSound}
      <p>{t("transcription.noSound")}</p>
    {:else if phase === "running"}
      {@const percent = Math.floor((progress?.fraction ?? 0) * 100)}
      <p>{t(stageMessageKey(progress?.stage ?? "loadingModel"), { percent })}</p>
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={percent}>
        <span style:width="{percent}%"></span>
      </div>
    {:else if phase === "failed"}
      <p class="failure"><Icon name="alert" size={16} />{failure}</p>
      {#if failureDetails !== ""}
        <p class="details">{failureDetails}</p>
      {/if}
    {:else if needsDownload && chosenModel && models}
      <p>
        <Icon name="download" size={14} />
        {t("transcription.downloadNotice", {
          size: megabytes(chosenModel.sizeInMegabytes),
          source: models.source,
        })}
      </p>
    {:else}
      <p>{t("transcription.ready")}</p>
    {/if}
  </div>

  {#snippet footer()}
    <span class="spacer"></span>
    {#if phase === "running"}
      <Button onclick={stop}>{t("transcription.stop")}</Button>
    {:else}
      <Button onclick={onClose}>{t("common.cancel")}</Button>
      <Button variant="primary" disabled={!canStart} onclick={() => void transcribe()}>
        {#if needsDownload}
          <Icon name="download" />{t("transcription.downloadAndStart", {
            size: megabytes(chosenModel?.sizeInMegabytes ?? 0),
          })}
        {:else}
          <Icon name="captions" />{t("transcription.start")}
        {/if}
      </Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .intro,
  .hint {
    margin: 0;
    color: var(--color-text-secondary);
  }
  .hint {
    font-size: var(--font-size-sm);
  }
  .settings {
    display: grid;
    grid-template-columns: max-content 1fr;
    align-items: center;
    gap: var(--space-3) var(--space-4);
    margin: var(--space-5) 0 var(--space-2);
  }
  select {
    height: var(--control-height);
    padding: 0 var(--space-2);
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-md);
    background: var(--color-bg-inset);
  }
  .result {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-height: 88px;
    margin-top: var(--space-5);
    padding: var(--space-4);
    border-radius: var(--radius-lg);
    background: var(--color-bg-inset);
  }
  .result p {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
  }
  .bar {
    height: 8px;
    border-radius: 4px;
    background: var(--color-bg-raised);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--color-accent);
    transition: width var(--duration-fast) linear;
  }
  .failure {
    color: var(--color-danger);
  }
  .details {
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
    user-select: text;
  }
  .spacer {
    flex: 1;
  }
</style>

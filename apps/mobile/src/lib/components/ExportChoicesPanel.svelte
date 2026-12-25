<!--
  The export's choices (decision records 0147 and 0152): what is written as
  tabs, then a slider with named steps for each thing a video has (its
  resolution, its frames per second, its bit rate), the size to expect, and
  the button, always in sight.
-->
<script lang="ts">
  import type { FrameRateChoice } from "$desktop/api/types";
  import { copiesEverything, copySentenceOf } from "$desktop/export/copying";
  import { GIF_FRAME_RATES, GIF_SHORTER_SIDES } from "$desktop/export/exportSizes";

  import { TICKS_PER_SECOND, formatShortDuration } from "$desktop/time/ticks";
  import { untrack } from "svelte";

  import ChoiceChips from "./ChoiceChips.svelte";
  import StepSlider from "./StepSlider.svelte";
  import { bitRateStepsAround, resolutionNameOf, type ExportKind, type PictureFormat } from "../editing/exportChoices";
  import { formatNumber, translate, translateDesktopText } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";

  const tool = editorSession.exportChoices;

  /** A quantity to give an idea: one decimal below ten, none above. */
  const roughly = (value: number) => formatNumber(value, value < 10 ? 1 : 0);

  const choices = $derived(tool.choices);

  const kinds = $derived<Array<{ value: ExportKind; label: string }>>([
    { value: "video", label: translate("export.video") },
    { value: "gif", label: translate("export.gif") },
    ...(editorSession.hasSound ? [{ value: "sound" as const, label: translate("export.sound") }] : []),
    { value: "picture", label: translate("export.picture") },
  ]);

  const sizeSteps = $derived(tool.sizeSteps.map(({ size, picture }) => ({ value: size, name: resolutionNameOf(picture) })));
  const chosenPicture = $derived(tool.sizes.find((choice) => choice.size === choices.size)?.picture ?? null);
  const frameRateSteps = $derived(
    tool.frameRateSteps.map(({ choice, framesPerSecond }) => ({
      value: choice,
      name: formatNumber(framesPerSecond, 2),
    })),
  );
  const bitRateSteps = $derived(
    bitRateStepsAround(tool.recommendedMegabits).map((rate) => ({
      value: rate,
      name: rate === null ? translate("export.quality.recommended") : String(rate),
    })),
  );
  const copyLine = $derived.by(() => {
    const { key, lengths } = copySentenceOf(choices.copiesUnchangedParts, tool.copyAnswer, (seconds) =>
      formatShortDuration(seconds * TICKS_PER_SECOND),
    );
    return translateDesktopText(key, lengths);
  });
  /** The file's compression, when the videos copied decide it. */
  const codecOfCopies = $derived(
    tool.copies ? `${tool.copies.videoCodec === "hevc" ? "HEVC" : "H.264"}, ${translateDesktopText("export.copy.codec")}` : null,
  );
  /**
   * What the answer depends on, as one text: the choices are a new object at every change,
   * and the bit rate's slider would otherwise ask the question again at each step.
   */
  const copyQuestion = $derived(
    [
      choices.kind,
      choices.copiesUnchangedParts,
      choices.size,
      choices.frameRate,
      choices.codec,
      tool.offersHevc,
      editorSession.view?.revision,
    ].join(" "),
  );
  $effect(() => {
    void copyQuestion;
    untrack(() => void tool.askForCopyEstimate());
  });

  const codecOptions = [
    { value: "h264" as const, label: translate("export.codec.h264") },
    { value: "hevc" as const, label: translate("export.codec.hevc") },
  ];
  const pictureOptions = [
    { value: "jpeg" as const, label: translate("export.picture.jpeg") },
    { value: "png" as const, label: translate("export.picture.png") },
  ];

  const canExport = $derived(choices.kind !== "sound" || editorSession.hasSound);
  /** A sound still downloading is not in the project yet; a GIF and a picture have no sound to miss. */
  const willMissSound = $derived(
    editorSession.soundFinder.isDownloading && (choices.kind === "video" || choices.kind === "sound"),
  );
  const megabytes = $derived(tool.estimatedBytes === null ? null : Math.max(0.1, tool.estimatedBytes / 1_000_000));
</script>

<div class="choices">
  <ChoiceChips label={translate("export.what")} options={kinds} chosen={choices.kind} onChoose={(kind) => tool.choose({ kind })} asTabs />

  {#if choices.kind === "video" || choices.kind === "picture"}
    <StepSlider
      label={translate("export.resolution")}
      hint={chosenPicture ? translate("export.pictureSize", { width: chosenPicture.width, height: chosenPicture.height }) : undefined}
      steps={sizeSteps}
      chosen={choices.size}
      onChoose={(size) => tool.choose({ size })}
    />
  {/if}

  {#if choices.kind === "video"}
    <StepSlider
      label={translate("export.frameRate")}
      hint={choices.frameRate === null ? translate("export.sameAsProject") : undefined}
      steps={frameRateSteps}
      chosen={choices.frameRate}
      onChoose={(frameRate: FrameRateChoice | null) => tool.choose({ frameRate })}
    />
    <!-- Nothing is encoded when everything is copied. -->
    {#if !tool.copies || !copiesEverything(tool.copies)}
      <StepSlider
        label={translate("export.bitRate")}
        hint={translate("export.megabits", { megabits: roughly(tool.writtenMegabits) })}
        steps={bitRateSteps}
        chosen={choices.megabitsPerSecond}
        onChoose={(megabitsPerSecond) => tool.choose({ megabitsPerSecond })}
      />
    {/if}
    <div class="copying">
      <label class="switch">
        <span>{translateDesktopText("export.copy")}</span>
        <input
          type="checkbox"
          role="switch"
          checked={choices.copiesUnchangedParts}
          aria-describedby="copy-line"
          onchange={(event) => tool.choose({ copiesUnchangedParts: event.currentTarget.checked })}
        />
      </label>
      <p id="copy-line" class="hint" aria-live="polite">{copyLine}</p>
    </div>
    {#if codecOfCopies}
      <p class="written">
        <span>{translate("export.codec")}</span>
        <span class="hint">{codecOfCopies}</span>
      </p>
    {:else if tool.offersHevc}
      <ChoiceChips label={translate("export.codec")} options={codecOptions} chosen={choices.codec} onChoose={(codec) => tool.choose({ codec })} />
    {/if}
  {:else if choices.kind === "gif"}
    <StepSlider
      label={translate("export.gifSize")}
      steps={GIF_SHORTER_SIDES.map((side) => ({ value: side as number, name: `${side}p` }))}
      chosen={choices.gifShorterSide}
      onChoose={(gifShorterSide) => tool.choose({ gifShorterSide })}
    />
    <StepSlider
      label={translate("export.gifFramesPerSecond")}
      steps={GIF_FRAME_RATES.map((rate) => ({ value: rate as number, name: String(rate) }))}
      chosen={choices.gifFramesPerSecond}
      onChoose={(gifFramesPerSecond) => tool.choose({ gifFramesPerSecond })}
    />
    <p class="hint">{translate(tool.gifIsShortened ? "export.gifShortened" : "export.gifHint")}</p>
  {:else if choices.kind === "sound"}
    <p class="hint">{translate("export.soundHint")}</p>
  {:else}
    <ChoiceChips
      label={translate("export.pictureFormat")}
      options={pictureOptions}
      chosen={choices.pictureFormat}
      onChoose={(pictureFormat: PictureFormat) => tool.choose({ pictureFormat })}
    />
    <p class="hint">{translate("export.pictureHint")}</p>
  {/if}

  <!-- Over the button, where it is read before it; the button stays in place once the sound is there. -->
  {#if willMissSound}
    <p class="hint" role="status">{translate("export.soundOnItsWay")}</p>
  {/if}

  <div class="end">
    <span class="estimate">{megabytes === null ? "" : translate("export.estimate", { megabytes: roughly(megabytes) })}</span>
    <button type="button" class="primary" disabled={!canExport} onclick={() => void tool.start()}>
      {translate("export.start")}
    </button>
  </div>
</div>

<style>
  .choices {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .copying label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    min-height: var(--touch-target);
  }

  .written {
    display: flex;
    justify-content: space-between;
    gap: 16px;
    margin: 0;
  }

  .hint {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-label);
  }

  .end {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding-top: 4px;
  }

  .estimate {
    color: var(--color-text-secondary);
  }

  .primary {
    min-width: 148px;
    min-height: var(--touch-target);
    padding: 0 24px;
    border: none;
    border-radius: var(--radius-full);
    background: var(--color-accent);
    color: var(--color-on-accent);
    font: inherit;
    font-weight: var(--font-weight-semibold);
  }

  .primary:disabled {
    opacity: 0.4;
  }
</style>

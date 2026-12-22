<!--
  The measurement: runs the trial's protocol on the open video (playback and
  scrubbing at two sizes), then shows the main numbers and where the full
  report was saved.
-->
<script lang="ts">
  import { describeFailure } from "../api/mobileBackend";
  import { describeVerdict } from "../measurement/passCriteria";
  import type { Distribution } from "../measurement/statistics";
  import { session } from "../state/trialSession.svelte";
  import BottomSheet from "./BottomSheet.svelte";

  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();

  const measurement = $derived(session.measurement);

  async function run(): Promise<void> {
    // Nothing covers the preview while it is measured; the app opens this
    // sheet again with the results.
    onClose();
    try {
      await session.measure({ label: "Measure button" });
    } catch (error) {
      console.error("the measurement failed", describeFailure(error));
    }
  }

  function median(distribution: Distribution | null): string {
    return distribution ? `${distribution.p50}` : "–";
  }

  function percentile95(distribution: Distribution | null): string {
    return distribution ? `${distribution.p95}` : "–";
  }
</script>

<BottomSheet dims title="Measure" {onClose}>
  {#if measurement.phase === "running"}
    <p class="progress" role="status">{measurement.progress}</p>
  {:else}
    <p class="intro">
      Plays {session.video?.name ?? "the open video"} for a few seconds at two preview sizes, then jumps to 30
      scattered times at each, and saves a report in the app's folder.
    </p>
    <button class="run" type="button" disabled={!session.video} onclick={run}>Run the measurement</button>
  {/if}

  {#if measurement.phase === "failed"}
    <p class="failure" role="alert">{measurement.message}</p>
  {/if}

  {#if measurement.phase === "done"}
    <table>
      <thead>
        <tr>
          <th scope="col">Run</th>
          <th scope="col">fps</th>
          <th scope="col">On time</th>
          <th scope="col">Engine ms<br /><small>p50 / p95</small></th>
          <th scope="col">Tauri ms<br /><small>p50 / p95</small></th>
        </tr>
      </thead>
      <tbody>
        {#each measurement.report.runs as run, index (index)}
          <tr>
            <th scope="row">{run.kind === "playback" ? "Play" : "Scrub"} {run.requestedSize.width}×{run.requestedSize.height}</th>
            {#if run.kind === "playback"}
              <td>{run.summary.achievedFramesPerSecond} / {run.summary.targetFramesPerSecond}</td>
              <td>{run.summary.onTimeFrames} / {run.summary.plannedFrames}</td>
              <td>{median(run.summary.engineRenderingMilliseconds)} / {percentile95(run.summary.engineRenderingMilliseconds)}</td>
              <td>{median(run.summary.tauriCostMilliseconds)} / {percentile95(run.summary.tauriCostMilliseconds)}</td>
            {:else}
              <td colspan="2">latency {median(run.summary.latencyMilliseconds)} / {percentile95(run.summary.latencyMilliseconds)} ms</td>
              <td>{median(run.summary.engineRenderingMilliseconds)} / {percentile95(run.summary.engineRenderingMilliseconds)}</td>
              <td>{median(run.summary.tauriCostMilliseconds)} / {percentile95(run.summary.tauriCostMilliseconds)}</td>
            {/if}
          </tr>
        {/each}
      </tbody>
    </table>
    <ul class="verdicts">
      {#each measurement.report.verdicts as verdict (verdict.sizeName)}
        <li>
          {verdict.size.width}×{verdict.size.height}: <strong>{describeVerdict(verdict.passed)}</strong>
          (playback and scrubbing {describeVerdict(verdict.playbackAndScrubbingPassed)})
          {#each verdict.criteria.filter((criterion) => criterion.passed !== true) as criterion (criterion.criterion)}
            <br /><small>{criterion.criterion}: {criterion.measured ?? "–"} (limit {criterion.limit})</small>
          {/each}
        </li>
      {/each}
    </ul>
    <p class="saved">Saved to <span class="path">{measurement.savedPath}</span></p>
  {/if}
</BottomSheet>

<style>
  .intro,
  .progress,
  .saved {
    color: var(--color-text-secondary);
    line-height: 1.4;
  }

  .progress {
    color: var(--color-text);
    min-height: var(--touch-target);
  }

  .run {
    width: 100%;
    min-height: var(--touch-target);
    border: none;
    border-radius: var(--radius-lg);
    background: var(--color-accent);
    color: var(--color-on-accent);
    font-weight: var(--font-weight-semibold);
  }

  .run:disabled {
    opacity: 0.5;
  }

  .failure {
    color: var(--color-danger);
  }

  table {
    width: 100%;
    margin-top: 16px;
    border-collapse: collapse;
    font-size: var(--font-size-label);
    font-variant-numeric: tabular-nums;
  }

  th,
  td {
    padding: 6px 4px;
    text-align: right;
    border-bottom: 1px solid var(--color-border);
  }

  th[scope="row"],
  thead th:first-child {
    text-align: left;
  }

  small {
    color: var(--color-text-muted);
    font-weight: var(--font-weight-regular);
  }

  .verdicts {
    margin: 12px 0 0;
    padding-left: 18px;
    font-size: var(--font-size-label);
    line-height: 1.4;
  }

  .path {
    font-family: ui-monospace, monospace;
    word-break: break-all;
    color: var(--color-text);
  }
</style>

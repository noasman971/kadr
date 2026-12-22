<!--
  The mobile app (decision record 0047): the home screen with the projects,
  the editor, and the measurement screen of the phase 9 trial, which a script
  starts by leaving a measurement request in the app's folder.
-->
<script lang="ts">
  import { onMount, tick } from "svelte";

  import EditorScreen from "./lib/components/EditorScreen.svelte";
  import HomeScreen from "./lib/components/HomeScreen.svelte";
  import MeasureScreen from "./lib/components/MeasureScreen.svelte";
  import { describeFailure, takeMeasurementRequest } from "./lib/api/mobileBackend";
  import { parseMeasurementRequest } from "./lib/measurement/measurementRun";
  import { listenToTheBackButton } from "./lib/state/backSteps";
  import { editorSession } from "./lib/state/editorSession.svelte";
  import { session } from "./lib/state/trialSession.svelte";

  type Screen = "starting" | "home" | "measure";

  let screen = $state<Screen>("starting");

  async function showMeasureScreen(): Promise<void> {
    screen = "measure";
    // The preview surface attaches its renderer when it mounts.
    await tick();
  }

  onMount(() => {
    // For scripts driving the app through Chrome DevTools (docs/android.md).
    Object.assign(window, {
      kadrTrial: {
        /** Runs a measurement (a request object or its JSON text) and answers the report's path. */
        measure: async (request: unknown) => {
          await showMeasureScreen();
          return session.measure(
            parseMeasurementRequest(typeof request === "string" ? request : JSON.stringify(request ?? {})),
          );
        },
        /** The latest measurement's state, with its report once done. */
        measurement: () => JSON.parse(JSON.stringify(session.measurement)) as unknown,
        /** What the measurement screen shows. */
        state: () => ({
          video: session.video,
          proxy: session.proxy,
          playheadTicks: session.playheadTicks,
          isPlaying: session.isPlaying,
          hasFrame: session.hasFrame,
          previewArea: session.previewArea,
          failure: session.failure,
        }),
      },
      /** The editor, for scripts (the emulator's checks in docs/android.md). */
      kadrEditor: editorSession,
    });
    listenToTheBackButton();
    void start();
  });

  /** Runs the measurement a script asked for, if any; otherwise shows the projects. */
  async function start(): Promise<void> {
    let requestText: string | null = null;
    try {
      requestText = await takeMeasurementRequest();
    } catch (error) {
      session.failure = describeFailure(error);
    }
    if (requestText === null) {
      void editorSession.closeProjectOfEarlierPage();
      screen = "home";
      return;
    }
    await showMeasureScreen();
    await session.start(requestText);
  }

  async function openMeasureScreen(): Promise<void> {
    await showMeasureScreen();
    await session.start(null);
  }

  function leaveMeasureScreen(): void {
    session.leave();
    screen = "home";
  }
</script>

{#if screen === "measure"}
  <MeasureScreen onBack={leaveMeasureScreen} />
{:else if screen === "home"}
  {#if editorSession.view || editorSession.loading?.what === "project"}
    <EditorScreen />
  {:else}
    <HomeScreen onMeasure={openMeasureScreen} />
  {/if}
{/if}

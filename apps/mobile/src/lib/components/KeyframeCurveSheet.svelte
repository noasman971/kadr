<!--
  How a clip's values travel from one keyframe to the next, for the stretch the
  playhead was in when the sheet opened (phase 9r, decision record 0144):
  steady, starting slowly, slowing down, both, or held until the next keyframe.
  One undo step per choice, sent for the clip, the moment and the project the
  sheet was opened on.
-->
<script lang="ts">
  import type { PresetCurveName } from "$desktop/keyframes/keyframes";

  import BottomSheet from "./BottomSheet.svelte";
  import ChoiceChips from "./ChoiceChips.svelte";
  import type { MobileMessageKey } from "../i18n/messages.en";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import { KEYFRAME_CURVES, sharedCurveAt } from "../state/keyframeTool.svelte";

  const tool = editorSession.keyframes;
  const CURVE_LABELS: Record<PresetCurveName, MobileMessageKey> = {
    linear: "keyframes.curve.linear",
    easeIn: "keyframes.curve.easeIn",
    easeOut: "keyframes.curve.easeOut",
    easeInOut: "keyframes.curve.easeInOut",
    hold: "keyframes.curve.hold",
  };
  const options = KEYFRAME_CURVES.map((curve) => ({ value: curve, label: translate(CURVE_LABELS[curve]) }));
  const target = $derived(tool.curveTarget);
  const chosen = $derived(target ? sharedCurveAt(target.clip, target.values, target.offsetTicks) : null);
</script>

<BottomSheet title={translate("keyframes.curveTitle")} onClose={() => tool.closeCurve()}>
  {#if target}
    <div class="curves">
      <p class="hint">{translate("keyframes.curveHint")}</p>
      <ChoiceChips
        label={translate("keyframes.curveTitle")}
        {options}
        {chosen}
        wraps
        onChoose={(curve) => void tool.setCurve(curve)}
      />
    </div>
  {/if}
</BottomSheet>

<style>
  .curves {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .hint {
    margin: 0;
    font-size: var(--font-size-label);
    color: var(--color-text-secondary);
  }
</style>

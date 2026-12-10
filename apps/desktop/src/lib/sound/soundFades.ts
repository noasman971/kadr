// Sound fades on a timeline clip (docs/ux.md, "Sound"; decision record 0085):
// a ramp from silence over the clip's first moments, and to silence over its
// last ones. Fades longer than the clip together are shortened in proportion,
// as the engine plays them (`kadr_core::sound_fades::SoundFades::fitted_to`).

import type { ClipEdgeName, ClipView } from "../api/types";
import { fittedEdgeTicks } from "../transitions/transitions";

/** A fade drawn on a timeline clip. */
export interface SoundFadeMark {
  edge: ClipEdgeName;
  /** Pixels from the clip's left edge. */
  left: number;
  width: number;
}

/** The marks of a clip's sound fades, in pixels; none for a clip without sound. */
export function soundFadeMarksOf(clip: ClipView, pixelsPerTick: number): SoundFadeMark[] {
  if (!clip.hasSound) {
    return [];
  }
  const [fadeInTicks, fadeOutTicks] = fittedEdgeTicks(
    clip.soundFades.fadeInTicks,
    clip.soundFades.fadeOutTicks,
    clip.durationTicks,
  );
  const clipWidth = clip.durationTicks * pixelsPerTick;
  const marks: SoundFadeMark[] = [];
  if (fadeInTicks > 0) {
    marks.push({ edge: "start", left: 0, width: fadeInTicks * pixelsPerTick });
  }
  if (fadeOutTicks > 0) {
    const width = fadeOutTicks * pixelsPerTick;
    marks.push({ edge: "end", left: clipWidth - width, width });
  }
  return marks;
}

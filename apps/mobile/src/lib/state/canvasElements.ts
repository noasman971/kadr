// What shows on the canvas at a moment, asked to the phone's back end
// (`$desktop/preview/canvasElements.ts`, which the computer's preview shares).

import type { ProjectView } from "$desktop/api/types";
import { elementsShownAt as elementsShown, type PlacedPicture } from "$desktop/preview/canvasElements";

import * as backend from "../api/editorBackend";

export { elementUnder, placedClip, placedTitle } from "$desktop/preview/canvasElements";

/** Every title and picture `view` shows at `ticks`, the top one first. */
export function elementsShownAt(view: ProjectView, ticks: number): Promise<PlacedPicture[]> {
  return elementsShown(view, ticks, backend);
}

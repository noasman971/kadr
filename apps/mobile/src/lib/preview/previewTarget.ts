// What the preview surface draws for: the editor or the measurement session.

import type { FrameRenderer } from "$desktop/preview/yuvFrameRenderer";

import type { PreviewArea } from "../measurement/measurementRun";

export interface PreviewTarget {
  /** Draws frames with `renderer` from now on (`null`: none); `gl` is its WebGL context, if any. */
  attachRenderer(renderer: FrameRenderer | null, gl?: WebGL2RenderingContext | null): void;
  /** The preview area's size, which frames are asked at. */
  previewArea: PreviewArea;
  /** Whether a frame has been drawn. */
  readonly hasFrame: boolean;
}

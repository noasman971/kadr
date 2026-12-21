// The mobile format tool (phase 9p, decision record 0152): *Format*, with
// nothing selected, opens a sheet for the project's shape (9:16, 16:9, 1:1,
// 4:5), its background colour and its frame rate. Each choice is one undo
// step that names only what changes (`setCanvasSize`, `setProjectSettings`),
// as the desktop's project inspector does; a new shape keeps the canvas's
// shorter side (`$desktop/components/editor/projectShapes`).
//
// The sheet keeps the opening it was opened on: a choice made after another
// project opened is not sent.

import type { EditRequest, FrameRateChoice, ProjectView } from "$desktop/api/types";
import {
  FRAME_RATE_CHOICES,
  canvasInShape,
  frameRateChoiceOf,
  shapeOfCanvas,
  type ProjectShape,
} from "$desktop/components/editor/projectShapes";

/** What the tool needs of the editor. */
export interface FormatToolHost {
  readonly view: ProjectView | null;
  pause(): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
}

/** The shapes the phone offers, in the sheet's order. */
export const MOBILE_SHAPES: readonly ProjectShape[] = ["vertical", "landscape", "square", "portrait"];

/** The frame rates the sheet offers. */
export const MOBILE_FRAME_RATES: readonly FrameRateChoice[] = FRAME_RATE_CHOICES.map((entry) => entry.choice);

/** The background colours the sheet offers (`#RRGGBB`): black first, the default. */
export const BACKGROUND_COLORS: readonly string[] = [
  "#000000",
  "#FFFFFF",
  "#3A3A3C",
  "#8E8E93",
  "#0A3D91",
  "#1B7F5B",
  "#C62828",
  "#F2A900",
  "#6A1B9A",
];

export class FormatTool {
  /** Whether the sheet is open. */
  isOpen = $state(false);

  private openingIdentity: number | null = null;

  constructor(private readonly host: FormatToolHost) {}

  /** The project the sheet shows, while it is the one it was opened on. */
  get view(): ProjectView | null {
    const view = this.host.view;
    return this.isOpen && view && view.openingIdentity === this.openingIdentity ? view : null;
  }

  /** The project's shape, or `null` for a size of its own (a video's). */
  get shape(): ProjectShape | null {
    const view = this.view;
    return view ? shapeOfCanvas({ width: view.settings.canvasWidth, height: view.settings.canvasHeight }) : null;
  }

  /** The project's frame rate, or `null` for one taken from a video (not offered). */
  get frameRate(): FrameRateChoice | null {
    const view = this.view;
    return view ? frameRateChoiceOf(view.settings) : null;
  }

  /** The project's background colour, `#RRGGBB` in capitals. */
  get backgroundColor(): string | null {
    return this.view?.settings.backgroundColor.slice(0, 7).toUpperCase() ?? null;
  }

  open(): void {
    const view = this.host.view;
    if (!view) {
      return;
    }
    this.host.pause();
    this.openingIdentity = view.openingIdentity;
    this.isOpen = true;
  }

  close(): void {
    this.isOpen = false;
  }

  /** Another project is shown: the sheet closes. */
  forget(): void {
    this.isOpen = false;
    this.openingIdentity = null;
  }

  /** The project takes `shape`, its shorter side kept; nothing is sent when it has it already. */
  chooseShape(shape: ProjectShape): void {
    const view = this.view;
    if (!view) {
      return;
    }
    const current = { width: view.settings.canvasWidth, height: view.settings.canvasHeight };
    const size = canvasInShape(shape, current);
    if (size.width !== current.width || size.height !== current.height) {
      this.send({ type: "setCanvasSize", width: size.width, height: size.height });
    }
  }

  chooseFrameRate(frameRate: FrameRateChoice): void {
    if (this.view && frameRate !== this.frameRate) {
      this.send({ type: "setProjectSettings", changes: { frameRate } });
    }
  }

  /** `color` is `#RRGGBB`. */
  chooseBackground(color: string): void {
    if (this.view && color.toUpperCase() !== this.backgroundColor) {
      this.send({ type: "setProjectSettings", changes: { backgroundColor: color } });
    }
  }

  private send(request: EditRequest): void {
    void this.host.edit(request, this.openingIdentity);
  }
}

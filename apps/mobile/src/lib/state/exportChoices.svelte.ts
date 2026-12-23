// The export sheet's choices (phase 9p, decision record 0152): the video,
// its sound alone, a GIF or the picture at the playhead; a video's
// resolution (480p to 4K in the project's shape), frame rate, bit rate and
// HEVC, offered only when the phone has an encoder for it
// (`get_export_formats`, asked once). The back end checks the whole export
// (`check_file_export`) before it starts, so a choice the phone cannot write
// is refused at once. The choices stay from one export to the next; one the
// new project does not offer (a size, a frame rate, the sound alone of a silent
// one) goes back to the usual one.

import type { ExportFormats, ProjectView } from "$desktop/api/types";
import type { ExportChoice } from "$desktop/export/exportSizes";

import * as backend from "../api/editorBackend";
import type { MobileExportChoices, MobileExportFormat } from "../api/editorBackend";
import {
  DEFAULT_EXPORT_SHEET_CHOICES,
  canvasOf,
  estimatedExportBytes,
  frameRateStepsOf,
  recommendedMegabitsPerSecond,
  resolutionNameOf,
  sizeStepsOf,
  exportRequestOf,
  exportSizesOf,
  gifRangeAt,
  writesHevc,
  type ExportSheetChoices,
} from "../editing/exportChoices";

/** What the sheet needs of the editor. */
export interface ExportChoicesHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  /** Whether the timeline has something to listen to. */
  readonly hasSound: boolean;
  startExport(format: MobileExportFormat, choices: MobileExportChoices): Promise<void>;
}

export class ExportChoicesTool {
  choices = $state<ExportSheetChoices>({ ...DEFAULT_EXPORT_SHEET_CHOICES });
  /** What the phone can write; `null` until it answers (HEVC is not offered then). */
  formats = $state<ExportFormats | null>(null);

  private formatsAsked = false;

  constructor(private readonly host: ExportChoicesHost) {}

  /** The sizes offered for the open project: its own, then 480p to 4K in its shape. */
  get sizes(): ExportChoice[] {
    const view = this.host.view;
    return view ? exportSizesOf(canvasOf(view)) : [];
  }

  /** The steps of the three sliders: sizes, frame rates, and the bit rate Kadr recommends. */
  get sizeSteps(): ExportChoice[] {
    const view = this.host.view;
    return view ? sizeStepsOf(canvasOf(view)) : [];
  }

  get frameRateSteps(): ReturnType<typeof frameRateStepsOf> {
    const view = this.host.view;
    return view ? frameRateStepsOf(view) : [];
  }

  get recommendedMegabits(): number {
    const view = this.host.view;
    return view ? recommendedMegabitsPerSecond(this.choices, view, this.formats) : 0;
  }

  /** The chosen size as people name it ("1080p"): the editor's top bar shows it. */
  get sizeName(): string {
    const picture = this.sizes.find((choice) => choice.size === this.choices.size)?.picture;
    return picture ? resolutionNameOf(picture) : "";
  }

  /** Whether *HEVC* is offered. */
  get offersHevc(): boolean {
    return writesHevc(this.formats);
  }

  /** About how many bytes the export weighs; `null` for a picture or without a project. */
  get estimatedBytes(): number | null {
    const view = this.host.view;
    return view ? estimatedExportBytes(this.choices, view, this.formats) : null;
  }

  /** Whether a GIF shows only the minute from the playhead (the timeline is longer). */
  get gifIsShortened(): boolean {
    const view = this.host.view;
    return view !== null && gifRangeAt(view.durationTicks, this.host.playheadTicks) !== null;
  }

  /** Asks once what the phone can write; a failure leaves HEVC out. */
  async loadFormats(): Promise<void> {
    if (this.formatsAsked) {
      return;
    }
    this.formatsAsked = true;
    try {
      this.formats = await backend.getExportFormats();
    } catch {
      this.formatsAsked = false;
    }
  }

  choose(changes: Partial<ExportSheetChoices>): void {
    this.choices = { ...this.choices, ...changes };
  }

  /** Starts the export the sheet describes. */
  async start(): Promise<void> {
    const view = this.host.view;
    if (!view) {
      return;
    }
    const request = exportRequestOf(this.choices, view, this.host.playheadTicks, this.formats);
    await this.host.startExport(request.format, request.choices);
  }

  /**
   * The project changed: a size or a frame rate it no longer offers goes back
   * to the project's (30 frames per second is no step of its own in a project
   * at 30), and the sound alone of a project without sound to the video.
   */
  viewChanged(): void {
    if (!this.host.view) {
      return;
    }
    if (!this.sizes.some((choice) => choice.size === this.choices.size)) {
      this.choose({ size: "project" });
    }
    if (!this.frameRateSteps.some((step) => step.choice === this.choices.frameRate)) {
      this.choose({ frameRate: null });
    }
    if (this.choices.kind === "sound" && !this.host.hasSound) {
      this.choose({ kind: "video" });
    }
  }
}

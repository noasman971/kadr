// The export sheet's choices (phase 9p, decision record 0152): the video,
// its sound alone, a GIF or the picture at the playhead; a video's
// resolution (480p to 4K in the project's shape), frame rate, bit rate and
// HEVC, offered only when the phone has an encoder for it
// (`get_export_formats`, asked once). The back end checks the whole export
// (`check_file_export`) before it starts, so a choice the phone cannot write
// is refused at once. The choices stay from one export to the next; one the
// new project does not offer (a size, a frame rate, the sound alone of a silent
// one) goes back to the usual one.

import type { CopyEstimate, ExportFormats, ProjectView } from "$desktop/api/types";
import { copiedMegabitsPerSecond, copiesIn, type CopyAnswer } from "$desktop/export/copying";
import type { ExportChoice } from "$desktop/export/exportSizes";

import * as backend from "../api/editorBackend";
import type { MobileExportChoices, MobileExportFormat } from "../api/editorBackend";
import {
  DEFAULT_EXPORT_SHEET_CHOICES,
  canvasOf,
  codecOf,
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

/** Where the phone remembers that exports copy what is not edited. */
const COPYING_KEY = "kadr.export.copiesUnchangedParts";

/** Storage can fail (cleared data, no page): exports then encode everything, as at first. */
function remembersCopying(): boolean {
  try {
    return localStorage.getItem(COPYING_KEY) === "true";
  } catch {
    return false;
  }
}

function rememberCopying(copies: boolean): void {
  try {
    localStorage.setItem(COPYING_KEY, String(copies));
  } catch {
    // Asked again next time.
  }
}

export class ExportChoicesTool {
  choices = $state<ExportSheetChoices>({ ...DEFAULT_EXPORT_SHEET_CHOICES, copiesUnchangedParts: remembersCopying() });
  /** What copying the unchanged parts would copy, when it is asked for. */
  copyAnswer = $state.raw<CopyAnswer>("asking");
  /** What the phone can write; `null` until it answers (HEVC is not offered then). */
  formats = $state<ExportFormats | null>(null);

  private formatsAsked = false;
  /** Only the answer to the last question about copies counts. */
  private copyQuestions = 0;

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

  /** The bit rate Kadr recommends: what is encoded is never lighter than what is copied. */
  get recommendedMegabits(): number {
    const view = this.host.view;
    return view ? recommendedMegabitsPerSecond(this.choices, view, this.formats, this.copies) : 0;
  }

  /** The bit rate of what is encoded: the one chosen, or that of the pictures copied. */
  get writtenMegabits(): number {
    const chosen = this.choices.megabitsPerSecond ?? this.recommendedMegabits;
    return Math.max(chosen, this.copies ? (copiedMegabitsPerSecond(this.copies) ?? 0) : 0);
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

  /** What is copied, when something is: the file then takes the compression format of the videos. */
  get copies(): CopyEstimate | null {
    return this.choices.kind === "video" && this.choices.copiesUnchangedParts ? copiesIn(this.copyAnswer) : null;
  }

  /** About how many bytes the export weighs; `null` for a picture or without a project. */
  get estimatedBytes(): number | null {
    const view = this.host.view;
    return view ? estimatedExportBytes(this.choices, view, this.formats, this.copies) : null;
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
    if (changes.copiesUnchangedParts !== undefined) {
      rememberCopying(changes.copiesUnchangedParts);
    }
  }

  /**
   * Asks what would be copied of the project as it is, at the chosen size and frame rate.
   * The export copies what it can even when the answer does not come.
   */
  async askForCopyEstimate(): Promise<void> {
    this.copyQuestions += 1;
    const question = this.copyQuestions;
    this.copyAnswer = "asking";
    const { kind, copiesUnchangedParts, size, frameRate } = this.choices;
    const view = this.host.view;
    if (!view || kind !== "video" || !copiesUnchangedParts) {
      return;
    }
    const videoCodec = codecOf(this.choices, this.formats);
    const answer = await backend
      .getCopyEstimate(view.openingIdentity, { size, frameRate, videoCodec })
      .catch(() => "unknown" as const);
    if (question === this.copyQuestions) {
      this.copyAnswer = answer;
    }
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

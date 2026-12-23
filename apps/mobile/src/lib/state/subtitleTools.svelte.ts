// Subtitles by hand on the phone (phase 9q, decision record 0143): a cue added
// at the playhead, the cues of an `.srt` file imported on a track of their
// own, and the style a subtitle track draws all its cues with.
//
// The style sheet keeps the track and the opening it was opened on, like the
// other tools: every request names them, and a project opened meanwhile
// closes it (its tracks have the same ids). Each change is one undo step that
// names only the setting changed (`setSubtitleStyle`).

import type {
  EditRequest,
  EditResponse,
  ProjectView,
  SubtitleBackdrop,
  SubtitlePlacement,
  SubtitleStyleChanges,
  SubtitleStyleView,
  TrackView,
} from "$desktop/api/types";

import * as backend from "../api/editorBackend";
import { cueAt, cueOf, subtitleTracksOf } from "../editing/subtitleLanes";
import { translate, translateDesktopText } from "../i18n/translate";

/** Font sizes the style sheet's slider reaches, as fractions of the canvas height. */
export const SMALLEST_SUBTITLE_SIZE_FRACTION = 0.02;
export const LARGEST_SUBTITLE_SIZE_FRACTION = 0.1;

/** What the subtitle tools need of the editor. */
export interface SubtitleToolsHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  notice: string | null;
  pause(): void;
  select(clipId: number | null): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
  /** Sends a change made by another command than `apply_edit`, in order. */
  sendChange(change: () => Promise<EditResponse>): Promise<number[]>;
  /** Has the user choose a file, and says why when it could not be copied; `null` when none came. */
  whilePicking<Picked>(pick: () => Promise<Picked | null>): Promise<Picked | null>;
  /** Closes the subtitles sheet (the automatic subtitles' choice). */
  closeSubtitles(): void;
  /** Opens the sheet that changes the selected cue's words. */
  openCueWords(): void;
}

/** `#RRGGBB` as the `#RRGGBBAA` a style stores, opaque. */
export function opaqueColor(color: string): string {
  return color.length === 7 ? `${color}FF`.toUpperCase() : color.toUpperCase();
}

/** Whether `style` draws its letters in `color` (`#RRGGBB`), whatever its opacity. */
export function hasTextColor(style: SubtitleStyleView, color: string): boolean {
  return style.textColor.slice(0, 7).toUpperCase() === color.toUpperCase();
}

/** The request that changes subtitle track `trackId`'s `changes`; `null` when they change nothing. */
export function subtitleStyleRequest(
  track: TrackView,
  changes: SubtitleStyleChanges,
): Extract<EditRequest, { type: "setSubtitleStyle" }> | null {
  const style = track.subtitleStyle;
  if (!style) {
    return null;
  }
  const changed = Object.fromEntries(
    Object.entries(changes).filter(([name, value]) => style[name as keyof SubtitleStyleView] !== value),
  ) as SubtitleStyleChanges;
  return Object.keys(changed).length === 0 ? null : { type: "setSubtitleStyle", trackId: track.id, changes: changed };
}

export class SubtitleTools {
  /** The subtitle track whose style the sheet shows (`null`: closed). */
  styleTrackId = $state<number | null>(null);

  private styleOpening: number | null = null;

  constructor(private readonly host: SubtitleToolsHost) {}

  /** The track the style sheet is open on, while it is in that opening. */
  get styleTrack(): TrackView | null {
    const view = this.host.view;
    if (!view || this.styleTrackId === null || view.openingIdentity !== this.styleOpening) {
      return null;
    }
    return view.tracks.find((track) => track.id === this.styleTrackId && track.subtitleStyle !== null) ?? null;
  }

  /**
   * Adds a cue at the playhead, selects it and opens its words (one undo step).
   * Where the track that would take it shows a cue already, opens that one's.
   */
  async addHere(): Promise<void> {
    const view = this.host.view;
    if (!view) {
      return;
    }
    const opening = view.openingIdentity;
    // The back end adds to the top subtitle track, the first one of the view.
    const topTrack = subtitleTracksOf(view)[0];
    const cueThere = topTrack ? cueAt(topTrack, this.host.playheadTicks) : null;
    if (cueThere) {
      this.host.closeSubtitles();
      this.host.select(cueThere.id);
      this.host.openCueWords();
      return;
    }
    const created = await this.host.edit(
      {
        type: "addSubtitleCue",
        startTicks: Math.max(0, Math.round(this.host.playheadTicks)),
        trackId: null,
        text: translateDesktopText("subtitles.newCueText"),
      },
      opening,
    );
    const cue = created[0];
    if (cue !== undefined && this.host.view?.openingIdentity === opening) {
      this.host.closeSubtitles();
      this.host.select(cue);
      this.host.openCueWords();
    }
  }

  /**
   * Lets the user choose an `.srt` file, then adds its cues on a new subtitle
   * track (one undo step) and selects the first one. Nothing happens when the
   * user closes the picker; a file that cannot be copied is said.
   */
  async importFile(): Promise<void> {
    const opening = this.host.view?.openingIdentity ?? null;
    const fileName = await this.host.whilePicking(() => backend.pickMedia("subtitles"));
    if (fileName === null) {
      return;
    }
    const created = await this.host.sendChange(() => backend.importSubtitleFile(fileName, opening));
    const first = created[0];
    const view = this.host.view;
    if (first === undefined || !view || view.openingIdentity !== opening) {
      return;
    }
    this.host.closeSubtitles();
    this.host.select(first);
    const count = cueOf(view, first)?.track.clips.length ?? 0;
    this.host.notice = translate("subtitles.imported", { count });
  }

  /** Opens the style sheet on subtitle track `trackId`; playback pauses. */
  openStyle(trackId: number): void {
    this.host.pause();
    this.styleTrackId = trackId;
    this.styleOpening = this.host.view?.openingIdentity ?? null;
  }

  closeStyle(): void {
    this.styleTrackId = null;
    this.styleOpening = null;
  }

  /** Closes the style sheet when its track is gone (deleted, or undone away). */
  viewChanged(): void {
    if (this.styleTrackId !== null && this.styleTrack === null) {
      this.closeStyle();
    }
  }

  /** The project was left. */
  forget(): void {
    this.closeStyle();
  }

  setFontSize(pixels: number): Promise<void> {
    return this.changeStyle({ fontSize: pixels });
  }

  setTextColor(color: string): Promise<void> {
    const style = this.styleTrack?.subtitleStyle;
    return style && hasTextColor(style, color) ? Promise.resolve() : this.changeStyle({ textColor: opaqueColor(color) });
  }

  setBold(isBold: boolean): Promise<void> {
    return this.changeStyle({ isBold });
  }

  setBackdrop(backdrop: SubtitleBackdrop): Promise<void> {
    return this.changeStyle({ backdrop });
  }

  setPlacement(placement: SubtitlePlacement): Promise<void> {
    return this.changeStyle({ placement });
  }

  setUppercase(isUppercase: boolean): Promise<void> {
    return this.changeStyle({ letterCase: isUppercase ? "uppercase" : "asTyped" });
  }

  private async changeStyle(changes: SubtitleStyleChanges): Promise<void> {
    const track = this.styleTrack;
    const request = track ? subtitleStyleRequest(track, changes) : null;
    if (request) {
      await this.host.edit(request, this.styleOpening);
    }
  }
}

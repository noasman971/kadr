// Small helpers of the subtitle inspector and import (decision record 0056).

import type { SubtitleStyleChanges, SubtitleStyleView } from "../api/types";

/** Characters Windows refuses in file names. */
const FORBIDDEN_FILE_NAME_CHARACTERS = /[<>:"/\\|?*]/g;

/** Extensions of subtitle files the app imports. */
export const SUBTITLE_FILE_EXTENSIONS = ["srt"];

/**
 * A colour picked as `#rrggbb` (colour inputs have no opacity) with the opacity
 * of the current `#RRGGBBAA` colour, so a half-transparent box stays so.
 */
export function withHexAlpha(pickedColor: string, currentColor: string): string {
  const alpha = currentColor.length === 9 ? currentColor.slice(7, 9) : "FF";
  return `${pickedColor.slice(0, 7).toUpperCase()}${alpha.toUpperCase()}`;
}

/** The parts of a subtitle style the inspector's colour pickers set. */
export type SubtitleColorPart = "textColor" | "backdropColor";

/**
 * The change a colour picked for the words or the backdrop of a subtitle track
 * makes: that colour with the opacity the part has in `style`, the track's
 * style as the project has it when the picker reports. The inspector must not
 * pass the style it shows: WebView2 reports a picked colour while the inspector
 * closes, and by then what it shows can be another track's. `null` when the
 * track has no style any more, or no backdrop to colour.
 */
export function pickedColorChange(
  style: SubtitleStyleView | null | undefined,
  part: SubtitleColorPart,
  pickedColor: string,
): SubtitleStyleChanges | null {
  const currentColor = style?.[part];
  if (!currentColor) {
    return null;
  }
  const color = withHexAlpha(pickedColor, currentColor);
  return part === "textColor" ? { textColor: color } : { backdropColor: color };
}

/** The file name offered when a subtitle track is exported: its name, `.srt`. */
export function subtitleFileNameFor(trackName: string): string {
  const cleaned = trackName.replace(FORBIDDEN_FILE_NAME_CHARACTERS, " ").trim();
  return `${cleaned === "" ? "subtitles" : cleaned}.srt`;
}

/** Whether a path names a subtitle file (`.srt`, any case). */
export function isSubtitleFilePath(filePath: string): boolean {
  const extension = /\.([^./\\]+)$/.exec(filePath)?.[1]?.toLowerCase();
  return extension !== undefined && SUBTITLE_FILE_EXTENSIONS.includes(extension);
}

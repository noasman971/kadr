// Small helpers of the title style inspector (docs/ux.md, "Style a title"):
// colours with an opacity, the named styles' display names, and what the
// font's faces mean for bold and italic.

import type { FontFacesView, TitleStyleEntry, TitleStylesView } from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

/** The longest name a saved style may have (`MAXIMUM_PRESET_NAME_LENGTH`). */
export const MAXIMUM_STYLE_NAME_LENGTH = 60;

/** The built-in styles, by id, in the order the back end lists them. */
export const BUILT_IN_STYLE_NAMES = [
  "soft_shadow",
  "bold_outline",
  "caption_box",
  "highlight",
  "neon",
  "cinematic",
  "pop",
  "sticker",
  "comic",
  "breaking",
  "hollow",
  "riso_print",
  "marker",
  "pill",
  "neon_sign",
  "neon_script",
  "diner",
  "western",
  "terminal",
  "typewriter",
  "editorial",
  "gold",
  "signature",
] as const;

export type BuiltInStyleName = (typeof BUILT_IN_STYLE_NAMES)[number];

/** The message naming a built-in style, or `null` for a style the user saved. */
export function builtInStyleLabel(style: TitleStyleEntry): MessageKey | null {
  return style.isBuiltIn && (BUILT_IN_STYLE_NAMES as readonly string[]).includes(style.name)
    ? (`titleStyle.preset.${style.name as BuiltInStyleName}` as MessageKey)
    : null;
}

/** The opacity of a `#RRGGBBAA` colour, in percent (a colour without one is opaque). */
export function opacityPercentOf(color: string): number {
  if (color.length !== 9) {
    return 100;
  }
  const alpha = Number.parseInt(color.slice(7, 9), 16);
  return Number.isNaN(alpha) ? 100 : Math.round((alpha / 255) * 100);
}

/** `color` with the opacity `percent` (0 to 100), as `#RRGGBBAA`. */
export function withOpacityPercent(color: string, percent: number): string {
  const clamped = Math.min(100, Math.max(0, percent));
  const alpha = Math.round((clamped / 100) * 255)
    .toString(16)
    .padStart(2, "0");
  return `${color.slice(0, 7)}${alpha}`.toUpperCase();
}

/** Why `name` cannot be given to a saved style, or `null` when it can. */
export function styleNameProblem(name: string): MessageKey | null {
  const trimmed = name.trim();
  if (trimmed === "") {
    return "titleStyle.nameEmpty";
  }
  if ([...trimmed].length > MAXIMUM_STYLE_NAME_LENGTH) {
    return "titleStyle.nameTooLong";
  }
  if ((BUILT_IN_STYLE_NAMES as readonly string[]).includes(trimmed.toLowerCase())) {
    return "titleStyle.nameBuiltIn";
  }
  return null;
}

/** The saved style that saving under `name` would replace (names match in any case). */
export function savedStyleNamed(styles: TitleStylesView | null, name: string): TitleStyleEntry | undefined {
  const wanted = name.trim().toLowerCase();
  return styles?.styles.find((style) => !style.isBuiltIn && style.name.trim().toLowerCase() === wanted);
}

/**
 * What to tell about the font: not installed, or bold and italic made by Kadr
 * because the font has no such face. Nothing while it is not known yet.
 */
export function fontFaceNotes(faces: FontFacesView | null, isBold: boolean, isItalic: boolean): MessageKey[] {
  if (!faces) {
    return [];
  }
  if (!faces.isInstalled) {
    return ["titleStyle.fontMissing"];
  }
  const notes: MessageKey[] = [];
  if (isBold && !faces.hasBoldFace) {
    notes.push("titleStyle.boldMade");
  }
  if (isItalic && !faces.hasItalicFace) {
    notes.push("titleStyle.italicMade");
  }
  return notes;
}

/** The tooltip of the Bold or Italic button: whether the font's face is used. */
export function faceButtonLabel(
  faces: FontFacesView | null,
  part: "bold" | "italic",
): MessageKey {
  const hasFace = part === "bold" ? faces?.hasBoldFace : faces?.hasItalicFace;
  if (!faces || !faces.isInstalled) {
    return part === "bold" ? "titleStyle.bold" : "titleStyle.italic";
  }
  if (part === "bold") {
    return hasFace ? "titleStyle.boldReal" : "titleStyle.boldMadeShort";
  }
  return hasFace ? "titleStyle.italicReal" : "titleStyle.italicMadeShort";
}

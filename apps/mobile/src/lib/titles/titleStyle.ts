// What the *Style* tab changes (decision record 0155): the swatches, the ready
// looks, and the few sliders of each part of a title. Lengths are shown as
// fractions of the letters' size, so that a value means the same on a small
// title and on a large one. Pure functions of the title's text.

import type { TextChanges, TextView } from "$desktop/api/types";
import { opacityPercentOf, withOpacityPercent } from "$desktop/titles/titleStyleSettings";

import { translate, translateDesktopText } from "../i18n/translate";

/** The parts of a title's style, each a page of the tab. */
export type StylePart = "text" | "outline" | "glow" | "shadow" | "background";
export const STYLE_PARTS: StylePart[] = ["text", "outline", "glow", "shadow", "background"];

/** The colours offered, as `#RRGGBB`. */
export const SWATCHES = [
  "#FFFFFF",
  "#111111",
  "#FFE45C",
  "#FFB020",
  "#FF6B4A",
  "#E5383B",
  "#FF5C9A",
  "#B07CFF",
  "#4C6FFF",
  "#38BDF8",
  "#2DD4BF",
  "#5ED37A",
  "#F3E3C7",
  "#8A8A8A",
];

/** A shadow's opacity when a colour turns it on. */
const NEW_SHADOW_OPACITY_PERCENT = 70;

// ----- Ready looks -----

type ReadyLookId =
  | "plain"
  | "softShadow"
  | "outlined"
  | "inverse"
  | "whiteLabel"
  | "blackLabel"
  | "caption"
  | "yellowLabel"
  | "redLabel"
  | "hardShadow"
  | "warmLight"
  | "coolLight"
  | "candy"
  | "cream";

/** A ready look: a colour and the effects around the letters, lengths in font sizes. */
export interface ReadyLook {
  id: ReadyLookId;
  color: string;
  outline?: { color: string; width: number };
  glow?: { color: string; radius: number; strength: number };
  shadow?: { color: string; offsetX: number; offsetY: number; softness: number };
  background?: { color: string; padding: number; cornerRadius: number };
}

/** The first one takes every effect off. */
export const READY_LOOKS: ReadyLook[] = [
  { id: "plain", color: "#FFFFFF" },
  { id: "softShadow", color: "#FFFFFF", shadow: { color: "#000000A6", offsetX: 0, offsetY: 0.04, softness: 0.16 } },
  { id: "outlined", color: "#FFFFFF", outline: { color: "#111111", width: 0.08 } },
  { id: "inverse", color: "#111111", outline: { color: "#FFFFFF", width: 0.08 } },
  { id: "whiteLabel", color: "#111111", background: { color: "#FFFFFF", padding: 0.22, cornerRadius: 0.14 } },
  { id: "blackLabel", color: "#FFFFFF", background: { color: "#111111D9", padding: 0.22, cornerRadius: 0.14 } },
  { id: "caption", color: "#FFE45C", outline: { color: "#111111", width: 0.08 } },
  { id: "yellowLabel", color: "#111111", background: { color: "#FFE45C", padding: 0.22, cornerRadius: 0 } },
  { id: "redLabel", color: "#FFFFFF", background: { color: "#E5383B", padding: 0.22, cornerRadius: 0.14 } },
  { id: "hardShadow", color: "#FFFFFF", shadow: { color: "#111111", offsetX: 0.07, offsetY: 0.07, softness: 0 } },
  { id: "warmLight", color: "#FFF4DC", glow: { color: "#FF8A3D", radius: 0.3, strength: 0.9 } },
  { id: "coolLight", color: "#EAF6FF", glow: { color: "#3D8BFF", radius: 0.3, strength: 0.9 } },
  { id: "candy", color: "#FF5C9A", outline: { color: "#FFFFFF", width: 0.08 } },
  { id: "cream", color: "#F3E3C7", shadow: { color: "#5B2E1F", offsetX: 0.05, offsetY: 0.05, softness: 0 } },
];

/** What gives a title of `fontSize` pixels the look, taking off the effects it does not have. */
export function changesOfLook(look: ReadyLook, fontSize: number): TextChanges {
  const { outline, glow, shadow, background } = look;
  return {
    color: look.color,
    outline: outline ? { color: outline.color, width: outline.width * fontSize } : { enabled: false },
    glow: glow ? { ...glow, radius: glow.radius * fontSize } : { enabled: false },
    shadow: shadow
      ? {
          color: shadow.color,
          offsetX: shadow.offsetX * fontSize,
          offsetY: shadow.offsetY * fontSize,
          softness: shadow.softness * fontSize,
        }
      : { enabled: false },
    background: background
      ? {
          color: background.color,
          padding: background.padding * fontSize,
          cornerRadius: background.cornerRadius * fontSize,
        }
      : { enabled: false },
  };
}

// ----- Colours -----

/** The colour of `part`, `null` when it is off. */
export function colorOfPart(text: TextView, part: StylePart): string | null {
  return part === "text" ? text.color : (text[part]?.color ?? null);
}

/** Gives `part` a colour, keeping how opaque it is, or takes it off (`null`). */
export function colorChange(text: TextView, part: StylePart, color: string | null): TextChanges {
  if (part === "text") {
    return color === null ? {} : { color: withOpacityPercent(color, opacityPercentOf(text.color)) };
  }
  if (color === null) {
    return { [part]: { enabled: false } };
  }
  const now = text[part];
  const opacity = now ? opacityPercentOf(now.color) : part === "shadow" ? NEW_SHADOW_OPACITY_PERCENT : 100;
  return { [part]: { color: withOpacityPercent(color, opacity) } };
}

// ----- Sliders -----

export interface StyleSlider {
  id: string;
  label: string;
  minimum: number;
  maximum: number;
  step: number;
  /** The value that changes nothing, when it is not the lowest. */
  neutral?: number;
  /** Shown after the number. */
  unit?: string;
  valueOf(text: TextView): number;
  changeOf(value: number, text: TextView): TextChanges;
}

/** A length from 0 to 100, `longest` font sizes at 100. */
function lengthSlider(
  id: string,
  label: string,
  longest: number,
  lengthOf: (text: TextView) => number,
  changeOf: (length: number, text: TextView) => TextChanges,
  minimum = 0,
): StyleSlider {
  return {
    id,
    label,
    minimum,
    maximum: 100,
    step: 1,
    valueOf: (text) => Math.round((lengthOf(text) / (longest * text.fontSize)) * 100),
    changeOf: (value, text) => changeOf((value / 100) * longest * text.fontSize, text),
  };
}

/** How opaque an effect's colour is, in percent. */
function opacitySlider(part: "shadow" | "background"): StyleSlider {
  return {
    id: `${part}Opacity`,
    label: translateDesktopText("titleStyle.opacity"),
    minimum: 5,
    maximum: 100,
    step: 1,
    unit: " %",
    valueOf: (text) => opacityPercentOf(text[part]?.color ?? "#000000"),
    changeOf: (value, text) => ({ [part]: { color: withOpacityPercent(text[part]?.color ?? "#000000", value) } }),
  };
}

/** The shadow moved to `distance` pixels, the way it already falls (down and right at first). */
function shadowAt(distance: number, text: TextView): TextChanges {
  const { offsetX = 0, offsetY = 0 } = text.shadow ?? {};
  const now = Math.hypot(offsetX, offsetY);
  const way = now > 0 ? { x: offsetX / now, y: offsetY / now } : { x: Math.SQRT1_2, y: Math.SQRT1_2 };
  return { shadow: { offsetX: way.x * distance, offsetY: way.y * distance } };
}

/** The sliders of each part, but the letters' size, which depends on the canvas. */
export const STYLE_SLIDERS: Record<StylePart, StyleSlider[]> = {
  text: [
    {
      id: "letterSpacing",
      label: translateDesktopText("titleStyle.letterSpacing"),
      minimum: -10,
      maximum: 60,
      step: 1,
      neutral: 0,
      valueOf: (text) => Math.round((text.letterSpacing / text.fontSize) * 100),
      changeOf: (value, text) => ({ letterSpacing: (value / 100) * text.fontSize }),
    },
    {
      id: "lineSpacing",
      label: translateDesktopText("titleStyle.lineSpacing"),
      minimum: 0.6,
      maximum: 2,
      step: 0.1,
      neutral: 1,
      valueOf: (text) => text.lineSpacing,
      changeOf: (value) => ({ lineSpacing: value }),
    },
  ],
  outline: [
    lengthSlider(
      "outlineWidth",
      translateDesktopText("titleStyle.outlineWidth"),
      0.25,
      (text) => text.outline?.width ?? 0,
      (width) => ({ outline: { width } }),
      1,
    ),
  ],
  glow: [
    lengthSlider(
      "glowRadius",
      translateDesktopText("titleStyle.glowRadius"),
      0.8,
      (text) => text.glow?.radius ?? 0,
      (radius) => ({ glow: { radius } }),
      1,
    ),
    {
      id: "glowStrength",
      label: translateDesktopText("titleStyle.glowStrength"),
      minimum: 5,
      maximum: 100,
      step: 1,
      unit: " %",
      valueOf: (text) => Math.round((text.glow?.strength ?? 0) * 100),
      changeOf: (value) => ({ glow: { strength: value / 100 } }),
    },
  ],
  shadow: [
    opacitySlider("shadow"),
    lengthSlider(
      "shadowSoftness",
      translateDesktopText("titleStyle.softness"),
      0.5,
      (text) => text.shadow?.softness ?? 0,
      (softness) => ({ shadow: { softness } }),
    ),
    lengthSlider(
      "shadowDistance",
      translate("title.distance"),
      0.4,
      (text) => Math.hypot(text.shadow?.offsetX ?? 0, text.shadow?.offsetY ?? 0),
      shadowAt,
    ),
  ],
  background: [
    opacitySlider("background"),
    lengthSlider(
      "backgroundPadding",
      translateDesktopText("titleStyle.padding"),
      1,
      (text) => text.background?.padding ?? 0,
      (padding) => ({ background: { padding } }),
    ),
    lengthSlider(
      "backgroundCorners",
      translateDesktopText("titleStyle.cornerRadius"),
      0.8,
      (text) => text.background?.cornerRadius ?? 0,
      (cornerRadius) => ({ background: { cornerRadius } }),
    ),
  ],
};

// ----- What is already so -----

/** The settings named otherwise in a title's view than in the changes. */
const VIEW_NAMES = { bold: "isBold", italic: "isItalic", underline: "isUnderlined" } as const;

/** Whether `text` already has everything `changes` asks: sending them would be an empty undo step. */
export function hasAlready(text: TextView, changes: TextChanges): boolean {
  return Object.entries(changes).every(([name, wanted]) => {
    const now = text[(VIEW_NAMES[name as keyof typeof VIEW_NAMES] ?? name) as keyof TextView] as unknown;
    if (typeof wanted !== "object" || wanted === null) {
      return isSame(now, wanted);
    }
    const effect = now as Record<string, unknown> | null;
    if ((wanted as { enabled?: boolean }).enabled === false) {
      return effect === null;
    }
    return effect !== null && Object.entries(wanted).every(([key, value]) => isSame(effect[key], value));
  });
}

function isSame(now: unknown, wanted: unknown): boolean {
  if (typeof now === "number" && typeof wanted === "number") {
    // The back end keeps 32-bit numbers.
    return Math.abs(now - wanted) <= 1e-3 * Math.max(1, Math.abs(wanted));
  }
  if (typeof now === "string" && typeof wanted === "string" && wanted.startsWith("#")) {
    return opaque(now) === opaque(wanted);
  }
  return now === wanted;
}

/** `#RRGGBB` as `#RRGGBBFF`. */
function opaque(color: string): string {
  return withOpacityPercent(color, opacityPercentOf(color));
}

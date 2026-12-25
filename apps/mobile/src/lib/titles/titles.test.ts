// The text sheet's pure parts (decision record 0155): the free colours, the
// style's sliders and looks.

import { describe, expect, it } from "vitest";

import type { TextView } from "$desktop/api/types";

import { hexOf, hueColorOf } from "./colors";
import { changesOfLook, colorChange, hasAlready, READY_LOOKS, STYLE_SLIDERS, SWATCHES } from "./titleStyle";

const TEXT: TextView = {
  text: "Hello",
  fontFamily: "Inter",
  fontSize: 100,
  color: "#FFFFFF80",
  alignment: "center",
  isBold: false,
  isItalic: false,
  isUnderlined: false,
  letterCase: "asTyped",
  letterSpacing: 0,
  lineSpacing: 1,
  outline: null,
  shadow: { color: "#000000B3", offsetX: 3, offsetY: 4, softness: 10 },
  glow: null,
  background: null,
};

describe("a free colour", () => {
  it("comes back the same from its hue", () => {
    for (const color of [...SWATCHES, "#000000", "#00FF80", "#8000FF"]) {
      expect(hexOf(hueColorOf(color))).toBe(color);
    }
  });
});

describe("a style's changes", () => {
  it("keep how opaque a colour is, and turn an effect on or off", () => {
    expect(colorChange(TEXT, "text", "#FF0000")).toEqual({ color: "#FF000080" });
    expect(colorChange(TEXT, "shadow", "#FF0000")).toEqual({ shadow: { color: "#FF0000B3" } });
    expect(colorChange(TEXT, "outline", "#FF0000")).toEqual({ outline: { color: "#FF0000FF" } });
    expect(colorChange(TEXT, "shadow", null)).toEqual({ shadow: { enabled: false } });
  });

  it("move a shadow away the way it falls", () => {
    const distance = STYLE_SLIDERS.shadow.find((slider) => slider.id === "shadowDistance");
    expect(distance?.valueOf(TEXT)).toBe(13);
    expect(distance?.changeOf(25, TEXT)).toEqual({ shadow: { offsetX: 6, offsetY: 8 } });
  });

  it("read back from each slider what it set", () => {
    const everything = { ...TEXT, ...changesOfLook({ ...READY_LOOKS[0], id: "plain", color: "#FFFFFF" }, 100) };
    expect(hasAlready({ ...TEXT, ...everything, shadow: null } as unknown as TextView, { shadow: { enabled: false } })).toBe(true);
    for (const slider of STYLE_SLIDERS.text) {
      const changes = slider.changeOf(slider.maximum, TEXT);
      expect(slider.valueOf({ ...TEXT, ...changes } as TextView)).toBeCloseTo(slider.maximum);
    }
  });

  it("know the look a title already has, and only that one", () => {
    for (const look of READY_LOOKS) {
      const { outline, glow, shadow, background, color } = changesOfLook(look, TEXT.fontSize);
      const shown = (effect: { enabled?: boolean } | undefined): unknown => (effect?.enabled === false ? null : effect);
      const text = {
        ...TEXT,
        color,
        outline: shown(outline),
        glow: shown(glow),
        shadow: shown(shadow),
        background: shown(background),
      } as TextView;
      const found = READY_LOOKS.filter((other) => hasAlready(text, changesOfLook(other, TEXT.fontSize)));
      expect(found).toEqual([look]);
    }
  });
});

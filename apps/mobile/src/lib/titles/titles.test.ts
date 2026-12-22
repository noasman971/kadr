// The text sheet's pure parts (decision record 0155): the tiles' words, the
// free colours, the style's sliders and looks, what plays after a choice.

import { describe, expect, it } from "vitest";

import type { ClipView, TextView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import { hexOf, hueColorOf } from "./colors";
import { tileWords } from "./tileWords";
import { motionOf, wholeWordsMoment } from "./titleMotion";
import { changesOfLook, colorChange, hasAlready, READY_LOOKS, STYLE_SLIDERS, SWATCHES } from "./titleStyle";

const SECOND = TICKS_PER_SECOND;
const RATE = { numerator: 30, denominator: 1 };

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

describe("a tile's words", () => {
  it("go on short lines", () => {
    expect(tileWords("Musée")).toBe("Musée");
    expect(tileWords("Mot écrit à la main")).toBe("Mot écrit\nà la main");
    expect(tileWords("Avant-première")).toBe("Avant-première");
  });
});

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

describe("what plays after a choice", () => {
  const title = (animations: Partial<ClipView["textAnimations"]>): ClipView =>
    ({
      startTicks: 10 * SECOND,
      durationTicks: 4 * SECOND,
      textAnimations: { entry: null, loop: null, exit: null, ...animations },
    }) as unknown as ClipView;
  const second = { kind: "fade" as const, direction: null, durationTicks: SECOND };

  it("is the part chosen, and nothing for a title that stands still", () => {
    expect(motionOf(title({}), "whole")).toBeNull();
    expect(motionOf(title({ entry: second }), "end")).toBeNull();
    expect(motionOf(title({ entry: second }), "start")).toEqual({ fromTicks: 10 * SECOND, untilTicks: 11.5 * SECOND });
    expect(motionOf(title({ exit: second }), "end")).toEqual({ fromTicks: 12.5 * SECOND, untilTicks: 14 * SECOND });
    expect(motionOf(title({ entry: second, loop: { kind: "pulse", periodTicks: SECOND } }), "loop")).toEqual({
      fromTicks: 11 * SECOND,
      untilTicks: 13 * SECOND,
    });
  });

  it("ends where all the words show", () => {
    const moving = title({ entry: second, exit: second });
    expect(wholeWordsMoment(moving, 10 * SECOND, RATE)).toBe(11 * SECOND);
    expect(wholeWordsMoment(moving, 12 * SECOND, RATE)).toBe(12 * SECOND);
    // Both animations share a title too short for them.
    const short = title({ entry: { ...second, durationTicks: 6 * SECOND }, exit: { ...second, durationTicks: 2 * SECOND } });
    expect(wholeWordsMoment(short, 10 * SECOND, RATE)).toBe(13 * SECOND);
    const still = title({ entry: { ...second, durationTicks: 4 * SECOND } });
    expect(wholeWordsMoment(still, 10 * SECOND, RATE)).toBe(14 * SECOND - ticksPerFrame(RATE));
  });
});

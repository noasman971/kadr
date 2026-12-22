// Colours as the free colour field sees them: a hue around the wheel, and how
// vivid and how bright it is. A pure module, tested on its own.

/** Hue 0 to 360, saturation and brightness 0 to 1. */
export interface HueColor {
  hue: number;
  saturation: number;
  brightness: number;
}

/** `#RRGGBB` (or `#RRGGBBAA`) as a hue colour. */
export function hueColorOf(color: string): HueColor {
  const [red = 0, green = 0, blue = 0] = [1, 3, 5].map((at) => Number.parseInt(color.slice(at, at + 2), 16) / 255);
  const brightness = Math.max(red, green, blue);
  const range = brightness - Math.min(red, green, blue);
  let hue = 0;
  if (range > 0) {
    if (brightness === red) {
      hue = ((green - blue) / range + 6) % 6;
    } else if (brightness === green) {
      hue = (blue - red) / range + 2;
    } else {
      hue = (red - green) / range + 4;
    }
  }
  return { hue: hue * 60, saturation: brightness > 0 ? range / brightness : 0, brightness };
}

/** A hue colour as `#RRGGBB`. */
export function hexOf({ hue, saturation, brightness }: HueColor): string {
  const channel = (offset: number): string => {
    const place = (offset + hue / 60) % 6;
    const value = brightness - brightness * saturation * Math.max(0, Math.min(place, 4 - place, 1));
    return Math.round(value * 255)
      .toString(16)
      .padStart(2, "0");
  };
  return `#${channel(5)}${channel(3)}${channel(1)}`.toUpperCase();
}

/** Whether two `#RRGGBB(AA)` colours are the same, their opacity left aside. */
export function isSameColor(one: string, other: string): boolean {
  return one.slice(0, 7).toUpperCase() === other.slice(0, 7).toUpperCase();
}

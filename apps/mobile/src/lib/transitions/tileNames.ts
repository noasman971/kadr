// A transition's name under its tile: the computer's, or a shorter one where
// that one is wider than a tile on a phone.

import type { TransitionKind } from "$desktop/api/types";

import type { MobileMessageKey } from "../i18n/messages.en";
import { translate, translateDesktopText } from "../i18n/translate";

const SHORT_NAMES: Partial<Record<TransitionKind, MobileMessageKey>> = {
  dipToBlack: "transition.short.dipToBlack",
  dipToWhite: "transition.short.dipToWhite",
  cover: "transition.short.cover",
  shrink: "transition.short.shrink",
  whipPan: "transition.short.whipPan",
  lightFade: "transition.short.lightFade",
  filmBurn: "transition.short.filmBurn",
  diagonalWipe: "transition.short.diagonalWipe",
  circleOpen: "transition.short.circleOpen",
  circleClose: "transition.short.circleClose",
  clockWipe: "transition.short.clockWipe",
  noiseDissolve: "transition.short.noiseDissolve",
};

/** The name of `kind` that fits under its tile. */
export function tileNameOf(kind: TransitionKind): string {
  const short = SHORT_NAMES[kind];
  return short ? translate(short) : translateDesktopText(`transitions.kind.${kind}`);
}

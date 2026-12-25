// Kadr's own looks in both apps (decision record 0158): their names, what tells
// one from a `.cube` file of the user's, and which clips *On every clip* changes.

import type { ClipView, ColorLutView, EditNotice, ProjectView } from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

/** The looks, in the order of the tiles and of the back end's pictures (`ReadyLook::ALL`; a Rust test compares them). */
export const READY_LOOKS = [
  "soft-film",
  "warm-evening",
  "cold-morning",
  "faded",
  "clear",
  "deep",
  "night",
  "golden-skin",
  "forest",
  "vivid",
  "black-and-white",
  "strong-black-and-white",
] as const;

export type ReadyLookId = (typeof READY_LOOKS)[number];

/** The first tile: the clip's picture without a look. */
export const NO_LOOK = "none";

export type LookTileId = ReadyLookId | typeof NO_LOOK;

/** The tiles, in the order of the back end's pictures. */
export const LOOK_TILES: readonly LookTileId[] = [NO_LOOK, ...READY_LOOKS];

/** What a tile is called. */
export function lookNameKey(tile: LookTileId): MessageKey {
  return `looks.${tile}`;
}

/** The look whose file `lut` names, wherever that is; `null` for a file of the user's. */
export function readyLookOf(lut: ColorLutView): ReadyLookId | null {
  // The end of the path alone: a Windows path read on a phone is one long name.
  const name = /(?:^|[\\/])kadr-look-([a-z-]+)\.cube$/.exec(lut.filePath)?.[1];
  return READY_LOOKS.find((look) => look === name) ?? null;
}

/** The tile of the clip's look; `null` when it comes from a file of the user's. */
export function chosenTileOf(lut: ColorLutView | null): LookTileId | null {
  return lut ? readyLookOf(lut) : NO_LOOK;
}

/** Whether the clip is shown without its look: Kadr draws its own ones without their file. */
export function isLookMissing(lut: ColorLutView): boolean {
  return lut.isMissing && readyLookOf(lut) === null;
}

/**
 * A tile's width over its height: that of the clip's picture without what its
 * crop removes, between a standing and a lying 4:3. Told by the project, not by the
 * pictures: the tiles do not move under the finger when they come.
 */
export function lookTileProportion(view: ProjectView | null, clip: ClipView): number {
  const media = view?.media.find(({ id }) => id === clip.mediaId);
  if (!media?.width || !media.height) {
    return 1;
  }
  const { left, top, right, bottom } = clip.crop;
  const proportion = (media.width * (1 - left - right)) / (media.height * (1 - top - bottom));
  return Math.min(4 / 3, Math.max(3 / 4, proportion));
}

function showsAPicture(clip: ClipView): boolean {
  return clip.kind === "video" || clip.kind === "image" || clip.kind === "freezeFrame";
}

/** Whether another clip of clip `clipId`'s track shows a video or a picture: *On every clip* has something to change. */
export function hasOtherClipsToChange(view: ProjectView | null, clipId: number): boolean {
  const track = view?.tracks.find(({ clips }) => clips.some((clip) => clip.id === clipId));
  return track?.clips.some((clip) => clip.id !== clipId && showsAPicture(clip)) ?? false;
}

/** Whether several tracks show videos or pictures: *every clip* is then only every clip of one. */
export function hasSeveralPictureTracks(view: ProjectView | null): boolean {
  return (view?.tracks.filter(({ clips }) => clips.some(showsAPicture)).length ?? 0) > 1;
}

/** The words saying what *On every clip* did, or that the other clips were like this one already. */
export function copiedMessageKey({ setting, clipCount, changedClipCount }: Extract<EditNotice, { type: "settingsCopied" }>): MessageKey {
  if (changedClipCount === 0) {
    return `looks.copied.${setting}.already`;
  }
  return `looks.copied.${setting}.${clipCount === 1 ? "one" : "many"}`;
}

// The text sheet's commands (`src-tauri/src/text_commands.rs`, decision record
// 0155), typed: what the sheet offers, the pictures of its tiles, and the looks
// saved on this phone. The lists are the desktop's (`$desktop/api/types`).

import { invoke } from "@tauri-apps/api/core";

import { decodeRgbaPictures, type RgbaPicture } from "$desktop/api/binaryMessages";
import type { EditResponse, SavedTitleStyleResponse, TextLibraryView, TextTileRequest, TitleStylesView } from "$desktop/api/types";

/** Everything the sheet offers: templates, letterings and saved looks, animations, fonts. */
export function getTextLibrary(): Promise<TextLibraryView> {
  return invoke("get_text_library");
}

/** The pictures of the tiles asked (64 at most), in the order asked, on a transparent ground. */
export async function getTextTiles(requests: TextTileRequest[]): Promise<RgbaPicture[]> {
  return decodeRgbaPictures(await invoke<ArrayBuffer>("get_text_tiles", { requests }), requests.length);
}

/**
 * Gives title `clipId` the look `name`, one of Kadr's letterings or a saved
 * one, as one undo step, in the project of `openingIdentity` only.
 */
export function applyTitleStyle(clipId: number, name: string, openingIdentity: number | null): Promise<EditResponse> {
  return invoke("apply_title_style", { clipId, name, openingIdentity });
}

/** Saves the look and the animations title `clipId` has under `name`, replacing the saved look of that name. */
export function saveTitleStyle(
  clipId: number,
  name: string,
  openingIdentity: number | null,
): Promise<SavedTitleStyleResponse> {
  return invoke("save_title_style", { clipId, name, openingIdentity });
}

/** Deletes the saved look `name`; answers the looks left. */
export function deleteTitleStyle(name: string): Promise<TitleStylesView> {
  return invoke("delete_title_style", { name });
}

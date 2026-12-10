// Which library files can replace a clip's media (decision record 0096): the
// back end refuses the others, this only spares the user a refused request.

import type { ClipView, MediaView } from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

/** Whether `clip` shows a file another one can replace: not a title, a subtitle or a freeze frame. */
export function canReplaceMediaOf(clip: ClipView): boolean {
  return clip.kind === "video" || clip.kind === "image" || clip.kind === "audio";
}

/**
 * Why `media` cannot replace `clip`'s media, as a message key, or `null` when
 * it can: a picture clip takes a file with pictures, a sound clip a file with
 * sound, and never the file it already shows or one that is missing.
 */
export function replacementRefusal(clip: ClipView, media: MediaView): MessageKey | null {
  if (!canReplaceMediaOf(clip)) {
    return "timeline.refused.noMediaToReplace";
  }
  if (media.id === clip.mediaId) {
    return "timeline.refused.sameMedia";
  }
  if (clip.kind === "audio" ? !media.hasSound : !media.hasPicture) {
    return clip.kind === "audio" ? "timeline.refused.needsAudioTrack" : "timeline.refused.needsVideoTrack";
  }
  return null;
}

/** The library files that can replace `clip`'s media, missing ones left out. */
export function replacementMediaFor(clip: ClipView, media: MediaView[]): MediaView[] {
  return media.filter((candidate) => !candidate.isMissing && replacementRefusal(clip, candidate) === null);
}

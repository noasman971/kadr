// "Mute all" (docs/ux.md, "Sound"): every track that plays sound at once, in
// one undo step (`setAllTracksMuted`).

import type { TrackView } from "../api/types";

/** Whether the project has tracks that play sound, and whether they are all muted. */
export function muteAllStateOf(tracks: TrackView[]): { hasSound: boolean; isAllMuted: boolean } {
  const soundTracks = tracks.filter((track) => track.hasSound);
  return {
    hasSound: soundTracks.length > 0,
    isAllMuted: soundTracks.length > 0 && soundTracks.every((track) => track.isMuted),
  };
}

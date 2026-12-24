// Keeping what an edit did not change. The back end answers every edit with a
// whole new view, in which most clips read as before: giving them back as the
// same objects tells the interface that nothing about them is to be drawn again
// (decision record 0076). Plain, without packages: the phone can import it.

import type { ProjectView, TrackView } from "../api/types";
import { clipsById } from "../timeline/clipIndex";

/** Whether two parts of views (plain data, as JSON gives it) hold the same values. */
export function holdsSameValues(first: unknown, second: unknown): boolean {
  if (first === second) {
    return true;
  }
  if (typeof first !== "object" || typeof second !== "object" || first === null || second === null) {
    return false;
  }
  if (Array.isArray(first)) {
    return (
      Array.isArray(second) &&
      first.length === second.length &&
      first.every((item, index) => holdsSameValues(item, second[index]))
    );
  }
  if (Array.isArray(second)) {
    return false;
  }
  const firstValues = first as Record<string, unknown>;
  const secondValues = second as Record<string, unknown>;
  const names = Object.keys(firstValues);
  return (
    names.length === Object.keys(secondValues).length &&
    names.every((name) => name in secondValues && holdsSameValues(firstValues[name], secondValues[name]))
  );
}

/** `next`, or `previous` itself when it holds the same items, one by one. */
function sameListIfUnchanged<Item>(previous: Item[] | undefined, next: Item[]): Item[] {
  const isUnchanged = previous?.length === next.length && next.every((item, index) => item === previous[index]);
  return previous && isUnchanged ? previous : next;
}

/** `next`, whose items that read as in `previous` are the objects of `previous`. */
function withKnownItems<Item extends { id: number }>(previous: Item[], next: Item[]): Item[] {
  const known = new Map(previous.map((item) => [item.id, item]));
  const items = next.map((item) => {
    const before = known.get(item.id);
    return before && holdsSameValues(before, item) ? before : item;
  });
  return sameListIfUnchanged(previous, items);
}

/**
 * The same project view as `next`, value for value, in which the media, clips
 * and tracks that read as in `previous` are the very objects of `previous`.
 * Neither view is changed. Two openings share nothing: the same id is another
 * clip.
 */
export function reusingUnchangedParts(previous: ProjectView | null, next: ProjectView): ProjectView {
  if (!previous || previous.openingIdentity !== next.openingIdentity) {
    return next;
  }
  const knownClips = clipsById(previous);
  const knownTracks = new Map(previous.tracks.map((track) => [track.id, track]));
  const tracks = next.tracks.map((track): TrackView => {
    const before = knownTracks.get(track.id);
    const clips = track.clips.map((clip) => {
      // By id in the whole project: a clip moved to another track names it.
      const known = knownClips.get(clip.id);
      return known && holdsSameValues(known, clip) ? known : clip;
    });
    const shared = { ...track, clips: sameListIfUnchanged(before?.clips, clips) };
    return before && holdsSameValues(before, shared) ? before : shared;
  });
  return {
    ...next,
    media: withKnownItems(previous.media, next.media),
    tracks: sameListIfUnchanged(previous.tracks, tracks),
  };
}

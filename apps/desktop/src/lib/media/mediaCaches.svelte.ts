// Thumbnails and waveforms already fetched, so scrolling the library or the
// timeline does not ask the back end again. Keys use the file path rather than
// the media number, which is only unique within one project.
//
// A file can only change while the user is in another program: coming back to the
// window forgets everything, and what is on screen is asked again. The back end
// keeps the pictures of the files that did not change (decision record 0077), so
// this costs next to nothing.

import { backend } from "../api/backend";
import type { RgbaPicture, Waveform } from "../api/binaryMessages";

/** Thumbnails kept in memory (each is at most 640 × 640 RGBA, usually 160 × 90). */
const MAXIMUM_CACHED_THUMBNAILS = 600;

/** Counts the times the user came back to the window. */
let returns = $state(0);

/**
 * Follow it in the effects that ask for thumbnails and waveforms: it changes when
 * they must be asked again.
 */
export function filesLookedAt(): number {
  return returns;
}

/** Forgets every thumbnail and waveform: the files may have changed. */
export function lookAtFilesAgain(): void {
  thumbnails.clear();
  waveforms.clear();
  returns += 1;
}

const thumbnails = new Map<string, Promise<RgbaPicture>>();
const waveforms = new Map<string, Promise<Waveform>>();

export interface ThumbnailRequest {
  mediaId: number;
  filePath: string;
  sourceTimeTicks: number;
  maxWidth: number;
  maxHeight: number;
}

export function thumbnailOf(request: ThumbnailRequest): Promise<RgbaPicture> {
  const key = `${request.filePath}|${request.sourceTimeTicks}|${request.maxWidth}x${request.maxHeight}`;
  const cached = thumbnails.get(key);
  if (cached) {
    // Most recently used last, so the oldest go first.
    thumbnails.delete(key);
    thumbnails.set(key, cached);
    return cached;
  }
  const pending = backend.getThumbnail(
    request.mediaId,
    request.sourceTimeTicks,
    request.maxWidth,
    request.maxHeight,
  );
  pending.catch(() => forgetIfStill(thumbnails, key, pending));
  thumbnails.set(key, pending);
  while (thumbnails.size > MAXIMUM_CACHED_THUMBNAILS) {
    const oldestKey = thumbnails.keys().next().value;
    if (oldestKey === undefined) {
      break;
    }
    thumbnails.delete(oldestKey);
  }
  return pending;
}

export function waveformOf(mediaId: number, filePath: string): Promise<Waveform> {
  const cached = waveforms.get(filePath);
  if (cached) {
    return cached;
  }
  const pending = backend.getWaveform(mediaId);
  pending.catch(() => forgetIfStill(waveforms, filePath, pending));
  waveforms.set(filePath, pending);
  return pending;
}

/** Forgets a request that failed, unless another one took its place. */
function forgetIfStill<Answer>(cache: Map<string, Promise<Answer>>, key: string, failed: Promise<Answer>): void {
  if (cache.get(key) === failed) {
    cache.delete(key);
  }
}

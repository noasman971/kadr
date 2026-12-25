// Thumbnails and waveforms already fetched, so scrolling the library or the
// timeline does not ask the back end again. Keys use the file path rather than
// the media number, which is only unique within one project.
//
// A file can only change while the user is in another program: coming back to the
// window forgets every answer, and what is on screen is asked again. The back end
// keeps the pictures of the files that did not change (decision record 0077), so
// this costs next to nothing. A request still waiting is left alone: its answer will
// show the file as it is when it comes, and asking for a slow strip again at each
// return would make the back end's line longer each time.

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

/** Forgets the thumbnails and waveforms fetched: the files may have changed. */
export function lookAtFilesAgain(): void {
  forgetAnswers(thumbnails);
  forgetAnswers(waveforms);
  returns += 1;
}

/** What the back end was asked for. */
interface Asked<Answer> {
  answer: Promise<Answer>;
  isAnswered: boolean;
}

const thumbnails = new Map<string, Asked<RgbaPicture>>();
const waveforms = new Map<string, Asked<Waveform>>();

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
    return cached.answer;
  }
  const answer = keep(
    thumbnails,
    key,
    backend.getThumbnail(request.mediaId, request.sourceTimeTicks, request.maxWidth, request.maxHeight),
  );
  while (thumbnails.size > MAXIMUM_CACHED_THUMBNAILS) {
    const oldestKey = thumbnails.keys().next().value;
    if (oldestKey === undefined) {
      break;
    }
    thumbnails.delete(oldestKey);
  }
  return answer;
}

export function waveformOf(mediaId: number, filePath: string): Promise<Waveform> {
  const cached = waveforms.get(filePath);
  return cached ? cached.answer : keep(waveforms, filePath, backend.getWaveform(mediaId));
}

/** Keeps a request under `key`, until it fails. */
function keep<Answer>(cache: Map<string, Asked<Answer>>, key: string, answer: Promise<Answer>): Promise<Answer> {
  const asked: Asked<Answer> = { answer, isAnswered: false };
  cache.set(key, asked);
  answer.then(
    () => (asked.isAnswered = true),
    () => {
      // Unless another one took its place.
      if (cache.get(key) === asked) {
        cache.delete(key);
      }
    },
  );
  return answer;
}

/** Forgets the requests that were answered. */
function forgetAnswers<Answer>(cache: Map<string, Asked<Answer>>): void {
  for (const [key, asked] of cache) {
    if (asked.isAnswered) {
      cache.delete(key);
    }
  }
}

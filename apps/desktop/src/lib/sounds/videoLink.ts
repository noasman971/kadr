// The link of a YouTube video, pasted to have its sound (decision record 0161):
// what tells a link from words, and how far the work on it is. No component, no
// store, no package here: the phone shares this folder.

import type { VideoSoundProgress } from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

const WEB_ADDRESS = /\bhttps?:\/\/\S|^\s*(?:[\w-]+\.)+[a-z]{2,}\/\S/i;
const YOUTUBE_ADDRESS = /(?:^|[\s/.<("'])(?:youtube(?:-nocookie)?\.com|youtu\.be)\/\S/i;

/** Whether `text` holds the address of a page: words to search have none. */
export function holdsWebAddress(text: string): boolean {
  return WEB_ADDRESS.test(text) || YOUTUBE_ADDRESS.test(text);
}

/** Whether `text` holds an address at YouTube. The back end says if it is a video's. */
export function holdsYouTubeAddress(text: string): boolean {
  return YOUTUBE_ADDRESS.test(text);
}

/** What is being done, in a few words. */
export function videoStepLabel(progress: VideoSoundProgress): MessageKey {
  switch (progress.type) {
    case "downloadingTool":
      return "sounds.video.downloadingTool";
    case "readingLink":
      return "sounds.video.readingLink";
    case "found":
    case "downloading":
      return "sounds.video.downloading";
    case "converting":
      return "sounds.video.converting";
  }
}

/** How much of this step is done, from 0 to 1; `null` when nobody knows. */
export function videoStepFraction(progress: VideoSoundProgress): number | null {
  switch (progress.type) {
    case "downloadingTool":
    case "downloading":
      return progress.totalBytes ? Math.min(1, progress.receivedBytes / progress.totalBytes) : null;
    case "converting":
      return progress.fraction;
    case "readingLink":
    case "found":
      return null;
  }
}

/**
 * On a button that may start a download: Enter held down in the field moves to
 * the button, then goes on repeating there, and would press it.
 */
export function ignoreHeldEnter(event: KeyboardEvent): void {
  if (event.key === "Enter" && event.repeat) {
    event.preventDefault();
  }
}

/** The name of the folder that holds a file, on Windows or elsewhere. */
export function folderNameOf(filePath: string): string {
  return filePath.split(/[\\/]/).at(-2) ?? "";
}

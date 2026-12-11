// The mobile app's own texts, in English. This file defines the keys:
// `messages.fr.ts` must translate every one of them (the type check fails
// otherwise). `{name}` placeholders are filled by `translate()`. Undo steps and
// errors reuse the desktop's texts (`undo.<label>`, `error.<code>`).

export const mobileEnglishMessages = {
  "home.title": "Projects",
  "home.newProject": "New project",
  "home.noProjects": "No project yet. Start one from a video.",
  "home.savedAt": "Saved {date}",
  "home.measure": "Measure",
  "home.chooseVideo": "Start from a video",
  "home.pickFromPhone": "Choose a video from the phone",
  "home.appFolderVideos": "Videos in the app's folder",
  "home.noAppFolderVideos": "No video in {folder}.",
  "home.working": "Preparing the project…",
  "editor.back": "Projects",
  "editor.undo": "Undo",
  "editor.redo": "Redo",
  "editor.export": "Export",
  "editor.play": "Play",
  "editor.pause": "Pause",
  "editor.split": "Split",
  "editor.delete": "Delete",
  "editor.undone": "Undone: {step}",
  "editor.redone": "Redone: {step}",
  "editor.noFrame": "Loading the frame…",
  "editor.preview": "Preview",
  "editor.timeline": "Timeline",
  "editor.trimStart": "Trim the start",
  "editor.trimEnd": "Trim the end",
  "editor.selectHint": "Tap a clip to trim or delete it.",
  "export.title": "Export",
  "export.running": "Exporting… {percent} %",
  "export.cancel": "Cancel",
  "export.finished": "Exported in {seconds} s",
  "export.where": "Saved in {path}",
  "export.saving": "Putting the video in your gallery…",
  "export.inGallery": "In your gallery: {place}",
  "export.galleryFailed": "It could not be put in your gallery and stays in the app's folder: {details}",
  "export.share": "Share",
  "export.shareTitle": "Share the video",
  "export.size": "{megabytes} MB, {encoder}",
  "export.failed": "The export failed.",
  "export.cancelled": "The export was cancelled.",
  "export.close": "Close",
  "measure.back": "Back",
  "failure.dismiss": "Dismiss",
} as const;

export type MobileMessageKey = keyof typeof mobileEnglishMessages;
export type MobileMessages = Record<MobileMessageKey, string>;

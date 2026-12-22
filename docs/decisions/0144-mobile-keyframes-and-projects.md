# 0144. Keyframes, projects and Android 9's gallery on the phone

- Status: Accepted
- Date: 2026-12-22

## Context

The last slice of the mobile catch-up (phase 9r) brings three things the
phone lacked:

- **Keyframes.** On the computer each value of the inspector has its own
  diamond, and lanes under the timeline show them. The shared editing layer
  already sets a keyframe at the playhead when a value that has some is
  changed (`setClipValues` with `timeTicks`), so the phone changed the
  keyframes of a project made on the computer, but could not start any.
- **Projects** could be opened and made, never renamed nor deleted.
- **Exports on Android 9** stayed in the app's folder: writing in the gallery
  there needs a storage permission the app did not ask for (decision 0049).

## Options considered

### Keyframes

1. **A diamond beside every slider**, as on the computer. The phone moves a
   picture with the fingers, on the preview: position, size and rotation have
   no slider to put a diamond beside.
2. **One diamond beside the play button for the selection**, keying the whole
   picture (position, size, rotation, opacity) at once, as phone editors do.
   A volume is not a picture: it gets its own diamond in the Sound sheet.

### The keyframe under the playhead

1. **The one at the very same tick**, as the computer's inspector does.
2. **The closest one less than a frame away.** The phone's playhead stands on
   frame starts only, while a clip can start between two frames (after a
   change of speed, or an edit made on the computer). With the first rule,
   jumping to such a keyframe would show an empty diamond, and changing a
   value there would add a second keyframe a fraction of a frame away.

### Android 9's gallery

1. **Leave exports in the app's folder**, where only sharing reaches them.
2. **Ask for the storage permission on Android 9 only**
   (`maxSdkVersion="28"`), at the first export.

## Decision

- **One diamond for the picture, one for the volume** (option 2). The
  selection's sits beside the play button with an arrow to the keyframe
  before and one to the keyframe after. A sound's keys its volume. Two shared
  requests make each tap one undo step: `addKeyframes` (several values at
  once, each holding the value it has there) and `setKeyframesCurve`.
- **The curve** is a tool of the selection, shown while the playhead is
  between two keyframes: steady, starting slowly, slowing down, smooth, or
  jumping at the end. A curve drawn by hand on the computer is kept and shown
  as no choice; drawing one stays on the computer.
- **The closest keyframe less than a frame away** is the one under the
  playhead (`keyframeTool.svelte.ts`). `editorSession.edit` moves every value
  changed at the playhead onto it (`movedOntoKeyframe`), so no tool has to
  remember to.
- **The touch timeline** marks the selected clip's keyframes with small
  diamonds. They are not dragged: the diamond and the arrows are enough to
  remove one and add it elsewhere, and a finger on a clip already moves the
  timeline, trims or reorders.
- **Projects** are renamed and deleted from a *More* button on the home
  screen. A name another project has is refused whatever its capitals, since
  the phone's storage does not tell them apart. Deleting is asked twice and is
  final. The back end refuses both for the project being edited, whose next
  save would bring the file back.
- **Deleting a project leaves the videos it uses**: they are the app's copies,
  which other projects may show. Freeing that space is a tool of its own, not
  made yet.
- **Android 9 asks for the storage permission** at the first export
  (option 2). The export is copied into `Movies/Kadr` (or `Music`,
  `Pictures`), indexed with `MediaScannerConnection`, then deleted from the
  app's folder. Refused, the export stays there as before. Later versions
  never see the question.

## Consequences

- A keyframe added on the phone always keys five values; the computer shows
  five diamonds, each removable there.
- The Android 9 path is compiled but has not run: the emulator here is API 36,
  and no Android 9 phone or system image was at hand.

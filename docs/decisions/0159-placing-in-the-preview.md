# 0159. Moving, resizing and turning with the mouse in the computer's preview

- Status: Accepted
- Date: 2026-12-25

## Context

On the computer, a title, an overlay or a video was placed with numbers in the
inspector: position X and Y, scale, rotation. The preview only showed the result. Every
editor lets one take the thing itself, and Kadr's phone app has done so since decisions
0150 and 0147: the finger moves it, guides show, the picture follows, and one edit is
sent at the end.

The geometry of the phone (where a picture is, what lines up, which values a move
gives) was already pure TypeScript, and the back end already knew how to draw a project
as an edit would leave it.

## Options considered

### What the mouse does and what the fingers do

1. **One gesture for both apps.** The phone's (`placeGesture.svelte.ts`) counts
   fingers, pinches and vibrates; the mouse has a button, handles, Ctrl and Shift. One
   file for both would be mostly conditions.
2. **Share the geometry, not the gesture.** Each app keeps its own rules over the same
   guides, boxes and values.

### Showing the change while the mouse moves

1. **The outline alone**: nothing to draw, placed blind.
2. **An edit per movement**: dozens of undo steps and saves for one gesture.
3. **A frame of the project as the edit would leave it**, the edit not being made
   (decision 0147).

### What a press takes when things lie on each other

1. **Always the chosen one** when the pointer is on it. The video that fills the canvas is
   often the chosen one: a title could then not be taken without letting the video go
   first.
2. **Always the top one.** A transparent frame laid over everything would then keep every
   title under it from being moved, even chosen on the timeline.
3. **The chosen one, unless something smaller lies on it there.**

## Decision

Option 2, then 3, then 3.

- **Shared files** are the desktop's (`lib/preview/`): `alignmentGuides.ts`,
  `pictureGestures.ts` and `canvasElements.ts`, plain TypeScript which the phone imports
  as `$desktop/preview/…`. The phone's gesture and its corner buttons, sized for fingers,
  stay the phone's and did not change.
- **The mouse's rules** are pure functions: `mousePlacing.ts` (move, resize, turn, what
  holds and what a press takes) and `placeHandles.ts` (where the handles stand).
- **`state/placeTool.svelte.ts`** holds the gesture. A press first waits for the edits
  asked before it: a field of the inspector sends its value as it loses the focus, and
  the press starts from the project that leaves. It keeps its clip, its project's opening
  and its revision; another edit, an undo, another project, or the playhead moving ends
  it and nothing is sent.
- **While it moves**, the tool gives the preview a `trial`, the very `setClipValues` that
  letting go will send. `render_preview_frame` draws `project_with_trial`: a copy of the
  project after that edit, or the project itself when the edit is refused. A trial frame
  is a still frame like another: one at a time, the newest wanted.
- **Letting go** sends one edit, with the playhead's moment, so that animated values get a
  keyframe there. The element stays drawn where it was left until the project's own box
  is known.
- **Limits** are the inspector's: 1 to 1000 %, −360 to 360°. The inspector and the mouse
  read the same constants.

## Consequences

- No change of the project's format, no new edit: undo, keyframes and Claude's view of
  the project know nothing of the mouse.
- After a click on the preview, the arrow keys move what is chosen instead of the
  playhead, until the timeline or another part of the window is clicked. Space, J, K, L
  and the other shortcuts are unchanged.
- The clip's menu does not open from the preview: its *Freeze frame* and *Replace media*
  dialogs belong to the timeline.
- Subtitles are not placed with the mouse: their place is their track's style.
- **To remove it**: the `PlaceOverlay` line, its import and the two `placeTool` readings
  of `PreviewPanel.svelte`, `PlaceOverlay.svelte`, `placeTool.svelte.ts`,
  `placeHandles.ts`, the `place.*` messages, the line of the shortcuts' list and
  `!placeTool.trial` in `BlurOverlay.svelte`. The
  shared files stay, for the phone; `mousePlacing.ts` keeps the inspector's limits.

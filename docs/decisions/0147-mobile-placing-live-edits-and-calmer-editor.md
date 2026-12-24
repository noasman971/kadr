# 0147. A calmer mobile editor, guides that tick and edits shown under the finger

- Status: Accepted; its vibrations are replaced by decision 0148
- Date: 2026-12-22

## Context

The owner tried the first APK of the mobile editor on their phone on 2026-12-22.
Choosing one video at a time and the slow opening are decision 0146. The rest was
about the editor itself:

- **It looked cheap.** Violet buttons, a line of hints that came and went and moved
  everything under it, a plate with a file name on every clip, a second row of
  arrows for the keyframes.
- **Nothing told when a title was centred**, or in line with another one.
- **The picture did not follow the finger.** The box moved and the title jumped to
  it once the finger lifted; a colour slider showed its effect only when let go.

The owner edits in CapCut and wants the same ease or better. Kadr takes the ideas
phone editors share, never another app's names, drawings or assets (decision 0145).

## Options considered

### Showing a change while the finger moves

1. **The box alone** (decision 0150). Nothing to render, but a title is placed
   blind, and a slider is moved by guess.
2. **An edit per movement.** The preview follows, at the cost of dozens of undo
   steps and saves for one gesture, which decision 0150 already ruled out.
3. **Drawing the change in the web view.** Quick, but a second renderer, which
   would not show what the export writes.
4. **A frame of the project as the edit would leave it**, the edit not being made.

### The phone's vibrations

1. **Through Rust and a Tauri plugin**, as the photo picker. The tick would come
   after the line it goes with.
2. **An object given to the page** (`addJavascriptInterface`), which asks Android
   for its own effects.

### Finding a tool

1. **One *Picture* tool** whose sheet has seven tabs (decision 0153): a short row,
   and two taps for the colour.
2. **A tool for each tab**, in a row the thumb scrolls, the ones used most first.

## Decision

- **Edits are tried out** (option 4). `editorSession.tryOut` runs a tool's change
  without sending it: the edit goes with the next frames asked, as the frame
  protocol's `trial` parameter, and the preview thread renders a copy of the
  project with it (`kadr_app_backend::trial_edit::project_after`). No undo step,
  nothing saved, and nothing to clean up in the back end, which keeps no trial from
  one frame to the next. The change is made once, when the finger lifts. A refused
  trial shows the project as it is. A title, its words while they are typed, a clip's
  picture, and the sliders of the picture, blur, title style and subtitle style sheets
  use it.
- **One overlay places titles and clips** (`PlaceOverlay.svelte`,
  `placeGesture.svelte.ts`), instead of one each. One finger moves, two pinch and
  turn; a title's box has a button at each corner: delete, change the words,
  duplicate, and a handle that turns and resizes with one finger. A tap on the
  preview selects what is under it.
- **Guides** (`alignmentGuides.ts`): what a finger moves lands on the middle of the
  picture, on its edges, and on the middle and edges of the other titles and clips
  shown at that moment, when less than 7 CSS pixels away. The closest line wins on
  each axis, a yellow line shows it, and the phone ticks once. Edges count only for
  a picture that is upright (or a quarter turn) and not being resized. Quarter
  turns (within 5°) and the picture's own size (within 3 %) tick too.
- **Vibrations are the system's own** (option 2, `HapticFeedback.kt`): no
  permission, and a phone set to give no touch feedback stays still. A light tick
  for what lands, for a cut or a keyframe reached on the timeline, for a new place
  while reordering, and for a slider: at each step when they are at least 16 CSS pixels
  apart, else only at the value that changes nothing. A firmer one when a long press
  lifts a clip.
- **A slider is moved, never brushed** (`gestures/sliderGesture.ts`). The browser's own
  takes the value under the finger as soon as it touches, so scrolling a sheet changed
  what the finger landed on. Kadr's moves after 6 CSS pixels, more sideways than up or
  down, or on a tap; a scroll that takes the touch over puts the value back.
- **The preview, the timeline and one row of tools take the whole screen.** Undo,
  redo and the keyframe's diamond join play in one row; what the editor has to say
  floats over the preview, so nothing moves; the hints are gone. The preview can
  take the whole screen.
- **A tool for each thing** (option 2, `ToolRow.svelte`). With nothing selected,
  *Blur*, *Colour* and *Look* act on the clip under the playhead, which they select.
- **White is the accent.** Decision 0145 kept the desktop's violet for main
  actions, transitions and keyframes; the timeline's lanes are now the only colours,
  one for each kind of clip.
- **The timeline** shows filmstrips without names, the selected clip's length, and
  the sounds' **waveforms**: the computer's (`waveforms.rs`, moved into
  `kadr-app-backend`), as bars counted from the clip's left edge, so they slide with
  it instead of shimmering. A plus adds videos and photos, and an empty lane offers
  a sound. A tap on a keyframe's mark goes there, which replaces the two arrows of
  decision 0144 for the selection.
- **The back button undoes the last step into the app** (`backSteps.ts`): the open
  sheet, the full screen, the selection, then the project. `MainActivity.kt` asks
  the page first, and leaves the app only when no step is left; the app stays ready
  to come back to.
- **The home screen** is a large *New project*, which opens the photo picker at
  once, over the projects as large covers. The app folder's videos and *Measure*
  are behind *More*.

## Left out

- **Trials for animations and transitions.** Their sliders (durations, a loop's
  period) are sent when the finger lifts, and the preview then plays the result: a
  still frame would say nothing about them. Their sheets, `TileGrid` and the sheets that
  grow (`BottomSheet`, `grows`) are those of decisions 0154 and 0155.
- **Sound and speed** sliders are sent when the finger lifts: a picture says
  nothing about them. A crop's outline follows the finger, not the picture.
- **Subtitles** are neither placed on the preview nor lined up with.
- **Waveforms on the main track**, whose clips show their pictures.
- **Dragging keyframes** on the timeline, as in decision 0144.

## Consequences

- Each frame of a trial copies and checks the whole project before drawing it. The
  cost was not measured, on a phone or elsewhere.
- `tryOut` catches only what reaches `editorSession.edit` before the tool first
  waits for something. A change sent another way (`sendChange`: a look, a title's
  built-in style) would be made for real at each movement.
- Whatever can be left has to add its step (`addBackStep`), or the back button
  leaves what is under it. `BottomSheet` does it for every sheet. Steps have levels
  (project, selection, full screen, panel, sheet) and the highest is left first,
  whatever the order they came in: Svelte may mount a sheet before the screen under it
  notes a new selection.
- A sound's waveform reads the whole file the first time, one file at a time; the
  lane shows its block alone meanwhile.
- Checked on the API 36 emulator on 2026-12-22, with real touches (docs/status.md,
  "Phase 9"): the back button, a title placed with the guides, one undo step per drag,
  every tool's sheet. Whether the ticks feel right can only be told on a phone, where
  nothing here has run yet.

# 0153. A clip's picture and the clip menu on the phone

- Status: Accepted
- Date: 2026-12-21

## Context

Slice 9n of the mobile catch-up (decision 0140) brings a clip's picture to
the phone. On the computer the clip inspector sets its colour (eleven
settings), a LUT from a `.cube` file, its position, size, turn, crop and
mirroring (typed or dragged on the preview), the background around it, a
chroma key with an eyedropper, a blend mode, and its stabilisation, measured
in the background (decision 0053). Its context menu duplicates a clip,
freezes a frame (decision 0097) and replaces its media.

A phone has no right-click and no room for the inspector. Its files are
reached through the system's pickers only: a `.cube` file through the file
picker (it has no media type of its own), a video through the photo picker.
The stabilisation's job and the code that adds its result lived in the
desktop app, not in the shared editing layer.

## Options considered

1. One sheet per setting group, each a tool in the row — seven more buttons
   for a clip, beside *Blur*, *Sound*, *Speed*, *Transition* and *Delete*.
2. **One *Picture* tool whose sheet has a chip per group** (colour, look,
   frame, background, key, blend, steady), the most used group first, and
   the gestures on the preview for what fingers do better than sliders
   (moving, pinching, turning, cropping, picking a colour).

## Decision

**The second.** With a clip selected, *Picture* (after *Blur*) opens a sheet
on its colour: exposure, contrast, saturation and temperature, the rest
(highlights, shadows, tint, hue, sharpening, vignette and its softness)
under *Advanced*, with the desktop's ranges. A slider sends its value when
the finger leaves it, as one undo step. *Look* opens the system's file
picker (`pickFile` in `MediaPickerPlugin.kt`, any file), copies the chosen
file into the app's `Looks` folder under its own name, refuses anything but
a `.cube` file, reads it (`load_color_lookup_table`) and gives it to the
clip (`setClipLut`), with a strength slider and *Remove*. *Frame* mirrors,
turns a quarter, resets, and *Crop on the picture* makes way for a handle in
the middle of each edge of the picture on the preview, which crops that
side (90 % at most, 5 % always shown). *Background* is none, a blurred copy
with its strength, or a colour; *Key* a green or blue screen, or a colour
picked by tapping the picture (`pick_clip_color`, the desktop's 5 × 5
pixels of the clip's own picture), with its similarity, softness and spill
removal; *Blend* the nine modes; *Steady* starts the stabilisation, shows
its progress and *Stop*, then its smoothing, *Turn off*, *Analyse again*
and *Delete*.

**With no sheet open, the selected clip is moved and pinched on the
preview** like a title (decision 0150, the same gestures and
`setClipValues`), its outline drawn from `get_clip_overlay` (the visible
part of its source, placed as the renderer places it).

**The stabilisation's job and results move into `kadr-app-backend`**
(`stabilization_job.rs`, `stabilization_results.rs`): `prepare_stabilization`
records the opening and the clip's footage, `add_stabilization_result`
adds the analysis as one undo step only to that opening and only while the
clip shows the same footage (a transition changed is accepted, a cut or a
trim refused, as on the computer). Both apps call them; the phone's slot is
`MobileState::stabilization`, stopped with the other analyses when a
project is left.

**A long press on a clip of the timeline, released without moving, opens a
menu**: *Duplicate* (`duplicateClips`, the copy selected), *Freeze frame*
(the picture at the playhead held three seconds, `freezeFrame`), *Replace*
and *Mirror*. *Replace* picks a video with the photo picker, probes it, and
imports it and makes the clip show it **in one transaction**
(`replace_clip_video`, `import_and_replace_clip_media`): one undo step
takes both back, and a video already in the project is not imported again.
What the clip lost (its blurs and stabilisation, measured on the old
pictures, or its length) is said in a notice. A long press that then drags
moves the clip (slice 9k): both are the same press, which lifts the clip
into a row of blocks after 450 ms, and the finger decides when it lifts,
where it pressed (the menu) or elsewhere (the clip's new place).

## Consequences

- The colour's keyframes, the crop typed by hand, opacity and the effects'
  on/off switches other than the stabilisation's stay on the computer.
- A LUT chosen on the phone is a copy in the app's folder: the project
  keeps working when the original moves, and a second copy of the same
  name is numbered.
- Moving a full-screen clip is a finger away whenever a clip is selected;
  undo takes it back.

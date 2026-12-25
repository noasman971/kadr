# 0141. Adding media and music on the phone, and reordering its main track

- Status: Accepted
- Date: 2026-12-21

## Context

The mobile editor (decisions 0047, 0049, 0140) edited the one video a project
was started from: it could cut it, trim it, blur it and subtitle it, but not
add another video, a photo or music, nor change the order of its pieces. A
phone video editor is used mostly for that: a few clips and photos one after
the other, with a song under them.

On the computer, a file is dropped at a place on any track, and clips are
moved freely; the timeline is not magnetic. The phone shows only its main
track (the bottom video track), whose clips touch one another: a finger
cannot place a clip at a time to the frame, and a gap between two clips would
show black.

The pickers give a `content://` address (decision 0048): the engine names
media by path, so the chosen file is copied into the app's folder first, as a
new project's video already is.

## Options considered

1. **Add the file at the end, then move it with the existing commands**
   (`AddMediaAt`, then a loop of `MoveClip`). Two or more undo steps for one
   gesture, and every later clip moved one by one: refused by the rule that
   one gesture is one undo step (decision 0051).
2. **Two commands in the core that keep a track magnetic**, used by one edit
   each. `InsertTimeInTrack` opens a gap at a cut (refused inside a clip),
   moving the later clips and the subtitles; `MoveClipInTrackOrder` takes a
   clip out and puts it back at another place, the clips between them laid end
   to end again and the cues on the moved clip following it. Both are
   ordinary commands (checked before any change, reverted exactly), so the
   desktop and Claude can use them later.

## Decision

Option 2.

- **Add** (nothing selected) opens the photo picker for a video or a photo.
  The file is inserted at the main track's cut nearest the playhead (before
  the clip under it when the playhead is in its first half, after it
  otherwise), or at the end; its import, the time inserted and the clip are
  one undo step (`import_and_place_media` with `MediaPlacement::InsertedBefore`).
  The new clip is selected.
- **Music** opens the system's document picker for a sound (`audio/*`, no
  permission). The sound starts at the playhead's frame, on the first sound
  lane with nothing after that moment, or on a new audio track
  (`MediaPlacement::At`).
- **Sound lanes**: each audio track is a lane under the main track. A tap
  selects a sound; the selected sound follows a finger along its lane
  (`MoveClip`, stopping at its neighbours), its handles trim it (`TrimClip`,
  within its file), *Split* cuts it at the playhead and *Delete* removes it
  without moving the rest of its lane.
- **Reordering**: a finger that stays still for 450 ms on a main-track clip
  lifts it. The track turns into a row of blocks of one size, one per clip
  in time order (a clip of a fifth of a second is as easy to catch as a long
  one), the lifted clip follows the finger and the others make room; letting
  go sends one `moveClipInTrackOrder`. A release without moving only selects
  the clip (the clip menu of phase 9n will open there). With more clips than
  fit at the smallest block (16 px), the row is placed so that the lifted
  clip starts under the finger: the slots past the screen's edges are reached
  in another drag.
- **Mute all**: a speaker at the left of the main track, over the clips that
  slide under it, mutes every track that plays sound (`SetAllTracksMuted`), or
  lets them all play again. *Since 2026-12-25 (decision 0156, music found on the
  internet)*, it silences only the main track's videos (`SetTrackMuted`), so that
  music can replace their sound. In a project where another sound was silenced so, the
  first tap turns them all back on.
- **Photos the engine would read wrong are rewritten when copied.** Android's
  engine reads PNG, JPEG and WebP with the `image` crate and draws their
  pixels as stored. A HEIC photo (some phones' default) or one stored on its
  side with an EXIF orientation (most cameras' portrait photos) is decoded
  upright by Android's `ImageDecoder`, at most 4320 pixels on its longer side,
  and written as a JPEG at quality 95; other files are copied as they are.

## Consequences

- One gesture is one undo step: adding a clip, reordering, adding music.
- The main track stays magnetic on the phone: nothing the phone does leaves a
  gap in it.
- The subtitles follow what changes the main track's times: inserted time
  moves the later cues, and a cue starting on a moved clip moves with it (cut
  at that clip's old end; a cue overlapping the next one after a move is
  shortened, so the engine never sees two cues at once).
- Android's engine still draws a photo as its file stores it
  (`still_image.rs`): only the phone's picker straightens photos, and a photo
  put into the app's folder another way shows as stored.
- The sounds have no waveforms on the phone yet; their volume and fades come
  with phase 9m.

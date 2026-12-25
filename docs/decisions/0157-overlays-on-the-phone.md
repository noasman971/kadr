# 0157. Overlays on the phone

- Status: Accepted
- Date: 2026-12-25

## Context

On the computer, a video or a photo is laid over another one by dropping it on a track
above. The phone's editor had no such tracks: a file was added to the main track, one
after the other, and a clip the computer had put above was a block on a title lane that
could not even be selected. Yet a picture in a picture is what phone editors are most
used for.

The project already holds all that is needed: a video track above the main one, clips
with a size, a place and a turn, drawn, played and exported the same way everywhere.
What was missing is where to put an overlay, a lane to handle it, and a way back.

## Options considered

### What an overlay is

1. **A new kind of clip or track**, marked as an overlay in the file. A new file
   version, a migration, and a computer that would have to learn it too.
2. **An ordinary clip on a video track above the main one.** Nothing new is stored; which
   tracks are overlay lanes is read from what they hold.

### Which track a new overlay goes on

1. **A new track each time.** Simple, but ten photos following each other make ten lanes.
2. **The first free track above the main one.** An overlay added later could land *under*
   the one shown at that moment, hidden by it.
3. **The lowest track that is free and above every overlay shown meanwhile**, under the
   titles.

### Taking a clip out of the main track

1. **Leave its place empty**, the clip staying over black.
2. **Close the main track up**, as when the clip is deleted.

## Decision

- **Ordinary clips** (option 2). The file format does not change: a project with
  overlays opens in any Kadr that reads its version, and the computer edits them on
  their track as before.
- **What a track is comes from what is on it.** The main track is the bottom video track.
  Above it, a track holding at least one video, photo or freeze frame is an **overlay
  lane**; the others are title lanes. A track where the computer mixed titles and
  pictures is an overlay lane, whose titles can still be selected and changed.
- **The lowest free track above what is shown** (option 3), made when there is none.
  Overlays that follow each other share a lane. Titles stay over overlays: a new track
  goes under the lowest titles track, and the *Titles* track never takes one, even
  empty. Neither does a hidden track, where nothing would show.
- **At half its size, in the middle, from the playhead**, files chosen together one after
  the other, the first one selected. An overlay stops with the main video, which would
  otherwise get longer by surprise, unless less than a second of it would be left. A
  project whose format is still to be chosen does not take an overlay's.
- **Nothing to go over, nothing added**: with no video or photo on the main track, the
  phone says to add one first, before opening the photo picker.
- **Move on top** takes a clip out of the main track, which closes up (option 2):
  - the later clips come earlier, and the subtitles lose the same moments, exactly as
    when the clip is deleted. Subtitles belong to what the main video says;
  - the transitions beside it go, and their borrowed pictures are given back;
  - it keeps the moment it was shown at, half as big (keyframes of its size stay as they
    are), and loses the background that filled the picture around it, which would hide
    the video under it;
  - the last clip of the track would be left over nothing: it comes back to end with what
    is left of the main video;
  - a clip alone on the main track stays there: the tool is not shown, and the engine
    refuses (`EditError::ClipStaysOnItsTrack`).
- **Move to the video** is the way back: into the main track at the cut nearest the
  playhead, as an added file, filling the picture again, in the middle and straight.
  Later clips and subtitles make room for it.
- **A lane goes with its last clip**, in the same undo step, whether the overlay was
  deleted or moved to the video: the phone has no way to remove an empty lane.
- **Each is one undo step** (`MoveClipToOverlay`, `MoveOverlayToMain`, `RemoveOverlay`,
  and `MediaPlacement::Overlay` for files), shared by both apps
  (`kadr_app_backend::editing::overlays`).
- **On the lane, an overlay moves as a title does**, freely between its neighbours, with
  the same edges that hold (decision 0148). Its handles stop where its file does, at its
  speed: the engine refuses more, and an edge that jumps back once let go is worse than
  one that stops.
- **On the preview, nothing new**: the box of decision 0147 already moves, pinches and
  turns any clip that has a picture.

## Consequences

- *Freeze frame* and *Cut the silences* are not offered for an overlay: both move the
  subtitles, which belong to the main video.
- A speed change makes an overlay longer or shorter and moves nothing else. The engine
  refuses one that would run into the next overlay of the lane.
- An overlay's sound plays with the main video's; *Sound* turns it down.
- An overlay cannot be moved to another lane with a finger, nor blurred by tracking, on
  the phone. The computer does both.
- A photo's start handle goes back only to where its picture began: the engine counts a
  photo's time from its file's start, as a video's.
- Front end: `editing/overlayLanes.ts` (which tracks, where they are drawn, how far an
  edge goes, the requests). Its functions are pure and tested without a screen.

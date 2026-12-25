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

### An overlay longer than the main video

1. **Leave it whole.** The project gets longer by itself: files chosen together, or one
   added once the video was watched to its end, played on over black for as long as they
   last.
2. **Keep it over the main video**: cut where it ends, or brought back to end with it.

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
  the other, the first one selected. A project whose format is still to be chosen does not
  take an overlay's.
- **No tool puts an overlay past the end of the main video** (option 2). A file added is
  cut there; its other pictures are still in it, for its edge to be pulled out again. When
  less than a second would be left of it, it comes back to end with the main video, as
  long as the video at most. The next of several files then starts where the first one
  did, on a lane above. A clip moved on top and the copy of an overlay follow the same
  rule. Only the user's own hand goes past the end: an edge pulled, an overlay moved
  along its lane, a slower speed.
- **Nothing to go over, nothing added**: with no video or photo on the main track, the
  phone says to add one first, before opening the photo picker.
- **Move on top** takes a clip out of the main track, which closes up (option 2):
  - the later clips come earlier, and the subtitles lose the same moments, exactly as
    when the clip is deleted: those of the later clips take their place on the track. As
    the clip is still heard, the phone says that its subtitles went
    (`EditNotice::SubtitlesRemoved`);
  - the transitions beside it go, and their borrowed pictures are given back;
  - it keeps the moment it was shown at, half as big (at each keyframe when its size has
    some: a zoom stays the same zoom), and loses the background that filled the picture
    around it, which would hide the video under it;
  - one that would go on after what is left of the main video comes back to end with it,
    and one longer than that is cut there;
  - a clip alone on the main track stays there: the tool is not shown, and the engine
    refuses (`EditError::ClipStaysOnItsTrack`).
- **Move to the video** is the way back: into the main track at the cut nearest the
  playhead, as an added file, filling the picture again, in the middle, straight, and
  blended normally: nothing is under it any more, and multiplied by black it would be
  black. Later clips and subtitles make room for it.
- **A lane goes with its last clip**, in the same undo step, whether the overlay was
  deleted or moved to the video: the phone has no way to remove an empty lane.
- **A tool that would hide the main video, or be refused, does something else for an
  overlay.** *Reset* in the picture sheet goes back to half its size; the *Background*
  tab is not there, unless the computer gave it one, to take it away. An overlay made
  slower that would run into the next one goes to a lane above. Its copy goes right after
  it, on a lane above when something is there; where it can only be shown with the
  original, it is moved a little so that both are seen. The computer keeps its own
  requests, which do what they did.
- **Each is one undo step** (`MoveClipToOverlay`, `MoveOverlayToMain`, `RemoveOverlay`,
  `DuplicateOverlay`, `ResetOverlayPicture`, `SetOverlaySpeed`, `SetOverlaySpeedCurve`,
  and `MediaPlacement::Overlay` for files), shared by both apps
  (`kadr_app_backend::editing::overlays`).
- **On the lane, an overlay moves as a title does**, freely between its neighbours, with
  the same edges that hold (decision 0148). Its handles stop where its file does, at its
  speed: the engine refuses more, and an edge that jumps back once let go is worse than
  one that stops.
- **The lanes never take more room than three do**, up to ten of them: beyond three, they
  get thinner instead of taking 40 pixels each from the preview, where pictures are
  placed. A lane is at least 10 pixels high; a tap on the preview selects an overlay too.
- **On the preview, nothing new**: the box of decision 0147 already moves, pinches and
  turns any clip that has a picture.

## Consequences

- *Freeze frame* and *Cut the silences* are not offered for an overlay: both move the
  subtitles, which belong to the main video.
- A speed change makes an overlay longer or shorter and moves nothing else; a slower one
  can go on after the main video, as an edge pulled by hand does.
- Overlays stay in place when the main video gets shorter under them (a clip deleted or
  trimmed), as titles do.
- An overlay's sound plays with the main video's; *Sound* turns it down.
- An overlay cannot be moved to another lane with a finger, nor blurred by tracking, on
  the phone. The computer does both.
- A photo's start handle goes back only to where its picture began: the engine counts a
  photo's time from its file's start, as a video's.
- Front end: `editing/overlayLanes.ts` (which tracks, where they are drawn, how far an
  edge goes, the requests). Its functions are pure and tested without a screen.

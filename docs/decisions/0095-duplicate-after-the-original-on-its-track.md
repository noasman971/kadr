# 0095. Duplicating a clip: everything copied, on its own track after itself, nothing moves

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8m adds the clip operations every editor has. The first is duplicating a
clip (Ctrl+D in the app, `duplicate_clip` for Claude). Two questions: what the copy
takes from the original, and where it goes, since a timeline track cannot hold two
clips at the same moment.

## Options considered

1. **The copy on top of the original, on a new track** (some editors' "duplicate
   layer"). Always possible, but every duplicate adds a track, and the copy hides the
   original.
2. **Right after the original, pushing the later clips of the track** (an insert).
   The copy plays next, but every clip after it moves, and the subtitles, music and
   titles placed on other tracks no longer line up with them.
3. **Right after the original when that place is free, otherwise at the first moment
   after it where the copy fits on the same track**; nothing moves.

For the content: copy the settings only (a fresh clip of the same file), or copy
everything the clip has.

## Decision

- Option 3: the copy goes on the **same track**, at the original's end when the
  place is free, otherwise after the first clip in the way that leaves room for it,
  possibly after the track's last clip (`first_free_start_on_track`). **Nothing
  else moves**, so a duplicate never shifts the rest of the edit.
- The copy takes **everything**: content, speed, volume, opacity, transform (crop,
  flips, keyframes), colour, LUT, effects with their analyses (tracked blur samples,
  camera path) and its transitions. The clip and each effect get **new
  identifiers**. It is one undo step (`DuplicateClip`); in the app, duplicating a
  selection copies each clip in timeline order (one step) and selects the copies.
- Claude's answer says where the copy went and why ("right after the original" or
  "at the first free place after it").

## Consequences

- Copies of neighbouring clips land one after the other at the end of the run of
  clips, in their order.
- A copied tracked blur still matches its pictures: the copy shows the same source
  times. If the user then trims or cuts the copy, the usual footage checks apply.
- A user who wants the copy to play next, pushing the rest, moves the clips after it
  first, or asks Claude to; an "insert duplicate" can be added later without
  changing this one.

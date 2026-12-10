# 0096. Replacing a clip's media: same place and settings, shorter if the file is, analyses removed

- Status: Accepted
- Date: 2026-12-10

## Context

Replacing what a clip shows (a better take, a re-exported file) while keeping
everything done to it is a common edit: Premiere's "Replace with clip", CapCut's
"Replace". Three questions: which part of the new file the clip shows, what happens
when the new file is shorter than the clip, and what becomes of the analyses tied to
the old pictures (a tracked blur's samples, a stabilisation's camera path).

## Options considered

For the part shown:

1. **The same source times as before.** Right for a re-export of the same footage,
   wrong for another take.
2. **From the new file's beginning**, with an optional start (Claude's
   `source_start_in_seconds`).

For a shorter file:

1. **Refuse.** The user has to trim first, without knowing by how much.
2. **Loop or freeze the last picture** to keep the length: invents pictures.
3. **Shorten the clip**: its end moves earlier, nothing else moves.

For the analyses:

1. **Keep them.** A blur's boxes would follow a face that is not there, and leave
   the real one visible; a camera path would shake a steady file.
2. **Analyse again automatically.** A long background task nobody asked for, whose
   result may be wrong on another subject.
3. **Remove them and say so.**

## Decision

- The clip keeps its **place, its settings** (position, scale, rotation, crop,
  flips, opacity, volume, keyframes, colour, LUT, speed) and its **transitions**, and
  shows the new file **from its beginning**, or from a start Claude gives.
- When the new file ends sooner, the clip **gets shorter**: its end moves earlier,
  nothing else moves. A picture file takes the clip's whole length.
- **Tracked blurs and stabilisations are removed**, and the app's notice and
  Claude's answer say how many (`MediaReplacement::plan` works this out before the
  change, so both can tell). A file without pictures (sound on an audio track) also
  drops the picture-only effects, the transitions and the flips; a file without
  sound (a picture) drops the sound fades.
- The new file must fit the clip's track: pictures on a video track, sound on an
  audio track. Titles, subtitles and freeze frames have nothing to replace; the same
  file is refused. One undo step (`ReplaceClipMedia`).
- App: the clip's menu (*Replace media…*, listing the library files that fit), or a
  library file dropped on a clip with **Ctrl** held. Claude: `replace_clip_media`.

## Consequences

- A background analysis running on the clip refuses to land after the change: the
  clip's footage (`ClipFootage`) names another file.
- A user who wanted the face blurred again runs the blur again on the new file; the
  notice says why it is gone.
- Replacing with a longer file never makes the clip longer: the user trims it out if
  wanted.

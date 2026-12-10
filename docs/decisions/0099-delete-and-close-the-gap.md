# 0099. Delete and close the gap: one command, each track closes up, subtitles follow

- Status: Accepted
- Date: 2026-12-10

## Context

Deleting a clip in the app left its gap; closing it meant moving every later clip
by hand. Claude's `remove_clip` already had `close_gap`, made of a remove and moves.
Editors call the gap-closing delete "ripple delete" (Shift+Delete in most). It must
be one undo step, for any selection, and keep the subtitles on the voice as silence
removal does (decision 0051).

## Options considered

1. **A loop of `RemoveClip` and `MoveClip`** in one transaction: many history
   entries, quadratic moves for a large selection, and subtitle cues left behind.
2. **Close the gaps on every track** (a whole-timeline ripple): music and titles
   on other tracks would move by the length of clips they have nothing to do with.
3. **One command, `RemoveClipsAndCloseGaps`**: on each track holding removed clips,
   every later clip moves earlier by the length of the removed clips before it;
   other tracks stay, except subtitle tracks.

## Decision

- Option 3. Gaps that were already there stay; only the removed clips' time goes.
- **Subtitle tracks lose the same moments** (the removed videos, sounds and texts),
  through the same helper as `RemoveClipParts`, so their words stay on the voice. A
  subtitle track whose own cues are removed closes up around those instead.
- One undo step, label *delete clips and close the gaps*. App: **Shift+Delete**
  (and Shift+Backspace), and *Delete and close the gap* in the clip's menu; the
  notice offers Undo. Claude: `remove_clip` with `close_gap` uses the same command.

## Consequences

- Removing a freeze frame this way gives the edit its timing back (decision 0097).
- Titles and music on other tracks keep their times, as with silence removal: after
  a ripple delete they may need moving by hand.

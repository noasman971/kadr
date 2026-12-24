# 0148. Edges that hold on the timeline, and clicks that are felt

- Status: Accepted
- Date: 2026-12-24

## Context

The owner accepted the APK of 2026-12-23, with two things missing:

- **No vibration was ever felt**, neither with the guides of the preview nor anywhere
  else, though decision 0147 added them.
- **Nothing told, on the timeline, that a title ends with the video.** They want both
  to stop on the same second, a vibration when they do, and the edge to be held there,
  as phone editors do.

The first one was not a missing call. The phone's own journal of vibrations showed
Kadr's requests, played to the end: `SEGMENT_TICK`, the effect Android has for a slider
that passes a step, is one of the faintest that phone has. Its vibrations were on, at a
medium strength.

## Options considered

### Vibrations

1. **Another effect of the view** (`performHapticFeedback` with `CONFIRM`,
   `LONG_PRESS`…). No permission, but each maker chooses what it plays, and how
   strongly.
2. **The vibrator itself**, with Android's predefined clicks
   (`VibrationEffect.createPredefined`). It needs the `VIBRATE` permission, which
   Android grants without asking anything. The makers tune these clicks to be felt.
3. **The vibrator with our own durations and strengths.** The same on every phone in
   theory; in practice a buzz on the phones with a slow motor.

### Where an edge may land

1. **On the video's end only**, which is what the owner described.
2. **On every edge of the other clips, whatever their lane**, on the playhead and on
   the beats.

### How it holds

1. **Within one distance**: an edge is on a moment, or not. A finger that trembles at
   that distance makes it come and go, with a click each time.
2. **Two distances**: a short one to land, a longer one to leave.

## Decision

- **The vibrator's own clicks** (option 2, `HapticFeedback.kt`): `EFFECT_CLICK` for a
  step passed (a slider, a cut, a keyframe, a place while reordering),
  `EFFECT_HEAVY_CLICK` for what lands and holds, and for a long press that takes hold.
  They are marked as touch feedback, so a phone set to give none stays still. Android 9,
  which has no predefined effects, gets a short vibration of its default strength.
- **Every edge that means something** (option 2, `gestures/edgeMagnet.ts`): the start of
  the timeline, both edges of the clips of every lane, the playhead, and the beats when
  they are at least 28 CSS pixels apart. A title or a sound moved whole lands by its
  start or by its end, the closer one. On the main track, the end of a clip does not
  land on the clips after it, which move with it, and its start lands on the playhead
  only: what is cut before it closes up once let go.
- **Two distances** (option 2): an edge lands 9 CSS pixels away, and leaves 16 away. The
  preview's guides hold too: 7 to land, 13 to leave, on each axis by itself.
- **It lands exactly.** Everything a finger places is put on the start of a frame, but a
  clip whose speed was changed may end between two. A title that lands on that end takes
  that moment itself: rounded, it would end a frame before the video, or after it.
- **A line shows the moment**, across every lane, in the colour of the preview's guides.
- **An edge does not hold where it already was.** The finger first has to leave: a title
  that already ends with the video would otherwise resist, and click, as soon as touched.
- **What cannot be reached does not hold**: a moment past the end of a sound's file, or
  behind another title of the lane.

## Consequences

- Of two moments less than a frame apart, the first in the order above is kept: with the
  playhead on the video's last frame, a title still ends with the video.
- The time functions of the lanes take `isExact`, which keeps a moment as it is. Their
  limits (neighbours, the file, one frame at least) still apply.
- `retimeCue` keeps its move exactly: the timeline already rounded it, or landed it.
- A new thing a finger moves on the timeline goes through `pullEdges`
  (`EditorTimeline.svelte`), or it neither lands nor clicks.
- Whether the clicks are felt can only be told on a phone. `adb shell dumpsys
  vibrator_manager` lists the vibrations played last, with the app that asked for them.
- Checked on the API 36 emulator on 2026-12-24, with real touches: a title's end dragged
  near the end of the video ends with it to the tick, with one `HEAVY_CLICK`, and stays
  there 12 CSS pixels further; a clear pull lets it go; one undo step each time.

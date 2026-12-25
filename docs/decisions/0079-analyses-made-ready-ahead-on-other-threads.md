# 0079. Analyses prepare their frames ahead, on a few threads of their own

- Status: Accepted
- Date: 2026-12-25

## Context

The two analyses that read a whole clip, the blur's tracking and the stabilisation,
were the longest waits in Kadr. On the owner's desktop PC (Intel i5-12400, 6 cores and
12 threads), a minute of 1080p took 33 to 43 s to stabilise and 6 to 13 s to track
while other programs were busy:

- **The stabilisation did everything in turn on one thread**: decode a picture, shrink
  it, make its smaller sizes, look for points, follow them.
- **The tracker's thread made the smaller sizes of each frame itself**, half of its work
  while the region is visible.
- **The backward pass read 30 frames at a time.** Before each group, the decoder jumps
  back to a keyframe and decodes again what lies between. With a keyframe every 250
  frames, most of what it decoded was thrown away.
- Two loops were slow for what they compute: the optical flow read the picture point by
  point, and a lost region was looked for twice, once per known appearance, over the
  same area.

Whatever changes, the tracks and the camera paths must stay **the same to the bit**: an
accuracy measured on the benchmark is not to be measured again, and a project analysed
twice must not change.

## Options considered

1. **Rayon's global pool for the points and the rows.** Little code, but a frame's work
   is too small to share out (0.3 to 2 ms), and loops of the preview, the export and an
   analysis then wait for one another's pieces (decision record 0131).
2. **Prepare the frames ahead, on a few threads of the analysis's own.** Only the
   comparison of a frame with the one before has to be in order: decoding, shrinking,
   the smaller sizes and the search for points do not.
3. **Cut the video into parts analysed at the same time.** The tracker learns from each
   frame, so its answer would change.

## Decision

Option 2.

- **Stabilisation**: one thread decodes, two make the pictures ready (each every other
  one), one follows a part of the points for the calling thread, which compares the
  frames in order. Under four hardware threads: one to prepare, none to follow.
- **Tracking**: each pass has one thread that decodes, one that makes the frames ready,
  one that tracks.
- **The backward pass reads chunks bounded by their memory**: 64 MiB, 32 on a phone, and
  300 frames at most (145 frames of a 16:9 video on a computer), the next one while this
  one is tracked. Two are in memory at most. Their images are kept as 16-bit sums of
  blocks (`CompactGreyImage`), half the memory, which give the same values back.
- **The frames in flight are counted and used again.** Every channel between two threads
  is bounded, and the frame that is no longer needed goes back to be filled again. Making
  the smaller sizes of a frame took 700 µs in new memory and 100 µs in memory already
  there: the rest was the system handing it out, page by page.
- **Every sum keeps its order.** Points followed by two threads go back in their order
  into the fit; loops were rewritten so that the compiler uses vector instructions across
  points or offsets, never by adding one sum's terms in another order.
- **The two known appearances of a lost region are compared in one pass** over the area
  when they have the same shape. The rows are not shared between threads: the search
  costs 0.6 ms on the few frames that need it, and decoding is the limit then.
- **A tracking's progress counts the frames decoded**, not those tracked: a chunk is
  decoded whole before its first frame is tracked, and the bar stood still for up to
  7.8 s on a 4K video.

## Measurements

Release builds on that PC, the old and the new program in turn (three rounds for the
stabilisation, four for the tracking), while other sessions compiled: only the ratios
count.
The tracks and paths of the twelve cases are the same to the bit.

| Analysis | Before | After | Times faster (lowest to highest) |
|---|---|---|---|
| Stabilise 60 s of 1080p at 0.8 Mbit/s | 33.0 s | 5.3 s | 6.7 (5.7 to 7.8) |
| Stabilise 60 s of 1080p at 20 Mbit/s | 42.6 s | 7.9 s | 5.6 (5.1 to 5.9) |
| Stabilise 50 s of 1080p at 58 Mbit/s | 40.7 s | 13.8 s | 3.0 (2.4 to 3.4) |
| Stabilise 20 s of 4K H.264 | 20.0 s | 9.5 s | 2.1 (2.1 to 2.3) |
| Stabilise 20 s of 4K HEVC in 10 bits | 30.4 s | 18.1 s | 1.8 (1.4 to 1.9) |
| Track 60 s of 1080p at 0.8 Mbit/s, selected at 2.5 s | 5.7 s | 3.8 s | 1.5 (1.1 to 1.6) |
| The same, selected at 55 s | 13.4 s | 6.3 s | 2.1 (2.1 to 2.3) |
| The same, a region that gets lost, selected at 30 s | 7.5 s | 3.8 s | 2.0 (1.7 to 2.0) |
| Track 60 s of 1080p at 20 Mbit/s, selected at 30 s | 8.1 s | 5.7 s | 1.4 (0.9 to 1.5) |
| Track 20 s of 4K H.264, selected at 10 s | 15.0 s | 10.3 s | 1.5 (1.3 to 2.2) |
| The same, a region that gets lost, selected at 19 s | 26.2 s | 12.8 s | 2.1 (1.4 to 2.4) |
| Track 20 s of 4K HEVC in 10 bits, selected at 19 s | 29.3 s | 22.2 s | 1.4 (1.1 to 1.6) |

Length of the backward chunks, two rounds, times faster than the original program:

| Video, selected near its end | 30 frames | 72 | 145 | 290 |
|---|---|---|---|---|
| 1080p, a keyframe every 250 frames | 1.1 | 1.3 | 1.5 | 1.7 |
| 1080p, about every 60 frames | 1.2 | 1.4 | 1.4 | 1.4 |
| 4K H.264 | 1.1 | 1.3 | 1.4 | 1.6 |

**The preview meanwhile**, 30 frames a second asked of the preview's renderer on the GPU,
its loops on one thread as the app does (decision record 0131), while an analysis runs
again and again. Milliseconds per frame, in the middle and at 95 %, on that busy
computer:

| While | Nothing runs | The analysis of before | The analysis now |
|---|---|---|---|
| 1080p is stabilised (6 rounds) | 35 / 85 | 40 / 79 | 47 / 93 |
| 1080p is tracked (12 rounds) | 37 / 85 | 62 / 150 | 63 / 199 |
| 4K is tracked (5 rounds) | 39 / 69 | 51 / 121 | 56 / 130 |

The frame in the middle hardly changes; the slowest ones are slower while a tracking
runs, up to a third in 1080p, for an analysis that ends 1.4 to 2.1 times sooner.

## Consequences

- What is left is mostly the decoding: FFmpeg alone needs 9.0 of the 13.8 s of the 58
  Mbit/s video.
- An analysis uses every core, for a shorter time: FFmpeg's own threads (one per
  processor thread, for each decoder) decode as fast as the frames are taken, and they
  compete with the preview's as equals. If playing during an analysis is found jerky, the
  lever is there: fewer decoding threads, or a lower priority, for the sources an
  analysis opens (`kadr-media`), at the cost of its speed.
- A tracking takes up to 122 MB more memory on a computer (417 instead of 295 MB for
  1080p, 880 instead of 866 in 4K, where the decoder's own pictures are the most of it).
- A stop is answered as fast as before: each thread looks for it before every frame, and
  waits at most for the frame it is decoding, jump included. Over twelve stops of a 1080p
  tracking, 0.20 s in the middle and 0.52 at worst (0.21 and 0.65 before).
- The phone runs the same threads, with half the memory per chunk. Its speed was not
  measured.

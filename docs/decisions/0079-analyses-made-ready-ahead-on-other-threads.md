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

Whatever changes, the tracks and the camera paths must stay **the same to the bit** when
the same pictures are read (see "The same to the bit" below for the exception): an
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

An analysis runs while the user goes on editing, so the preview must keep its share of
the processor. Two ways were looked at:

- **A lower priority for the analysis's threads.** Most of the work is done by FFmpeg's
  own threads, which Windows starts at the normal priority whatever the priority of the
  thread that opens the decoder.
- **Fewer decoding threads**, which is simple and could be measured: chosen.

## Decision

Option 2, with fewer decoding threads.

- **Stabilisation**: one thread decodes, two make the pictures ready (each every other
  one), one follows a part of the points for the calling thread, which compares the
  frames in order. Under twelve hardware threads: one to prepare, none to follow.
- **Tracking**: each pass has one thread that decodes, one that makes the frames ready,
  one that tracks.
- **The decoders share the processor** (`MediaBackend::open_video_source_for_analysis`).
  Left to itself, FFmpeg starts one thread per hardware thread, for each decoder, and now
  that frames are taken as fast as they come, all of them work at once. A stabilisation's
  decoder gets half of the hardware threads. The two of a tracking share all of them, by
  how many frames each one reads, half at least for each: a pass with few frames ends
  soon, but a stop waits while its decoder jumps.
- **The backward pass reads chunks bounded by their memory**: 64 MiB, 32 on a phone, and
  300 frames at most, the next one while this one is tracked. Two are in memory at most.
  A chunk is 145 frames of a 16:9 video on a computer and 72 on a phone, but 64 and 32 of
  a **portrait** one: only the width of the shrunk pictures is bounded, so that theirs are
  2.25 times larger. The images are kept as 16-bit sums of blocks (`CompactGreyImage`),
  half the memory, which give the same values back.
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
- **A tracking's progress counts a frame for half once it is decoded**, and whole once it
  is tracked. A chunk is decoded whole before its first frame is tracked: counting
  tracked frames only, the bar stood still for up to 7.8 s on a 4K video; counting
  decoded ones only, it showed 100 % for 2.3 s while the last two chunks were tracked.

## Measurements

Release builds on that PC, the old and the new program in turn (three rounds for the
stabilisation, four for the tracking), while other sessions compiled and kept every
core busy: only the ratios count, and they are low ones. On a full processor, a program
gets its share by the threads it starts, and an analysis now starts fewer than before.
The tracks and paths of the twelve cases are the same to the bit.

| Analysis | Before | After | Times faster (lowest to highest) |
|---|---|---|---|
| Stabilise 60 s of 1080p at 0.8 Mbit/s | 56.1 s | 8.9 s | 6.9 (5.1 to 7.2) |
| Stabilise 60 s of 1080p at 20 Mbit/s | 64.6 s | 22.8 s | 2.8 (2.5 to 2.9) |
| Stabilise 50 s of 1080p at 58 Mbit/s | 52.5 s | 41.0 s | 1.3 (1.2 to 2.1) |
| Stabilise 20 s of 4K H.264 | 38.6 s | 30.3 s | 1.1 (1.1 to 1.3) |
| Stabilise 20 s of 4K HEVC in 10 bits | 35.1 s | 30.2 s | 1.2 (1.1 to 1.5) |
| Track 60 s of 1080p at 0.8 Mbit/s, selected at 2.5 s | 15.4 s | 10.6 s | 1.5 (1.2 to 1.8) |
| The same, selected at 55 s | 20.4 s | 11.8 s | 1.7 (1.6 to 2.0) |
| The same, a region that gets lost, selected at 30 s | 10.8 s | 6.7 s | 1.6 (1.5 to 1.8) |
| Track 60 s of 1080p at 20 Mbit/s, selected at 30 s | 14.1 s | 13.8 s | 1.0 (1.0 to 1.2) |
| Track 20 s of 4K H.264, selected at 10 s | 26.7 s | 19.8 s | 1.4 (1.3 to 1.4) |
| The same, a region that gets lost, selected at 19 s | 57.3 s | 37.0 s | 1.8 (0.8 to 2.1) |
| Track 20 s of 4K HEVC in 10 bits, selected at 19 s | 58.6 s | 48.8 s | 1.1 (1.1 to 1.4) |

The tracking of the 1080p video at 20 Mbit/s, selected in its middle, is the one that
gained nothing sure: both decoders work from start to end, and now share the cores that
each one had. In another sitting, its best run of five took 7.9 s against 11.6 before.

Length of the backward chunks, two rounds, times faster than the original program (with
every core for each decoder):

| Video, selected near its end | 30 frames | 72 | 145 | 290 |
|---|---|---|---|---|
| 1080p, a keyframe every 250 frames | 1.1 | 1.3 | 1.5 | 1.7 |
| 1080p, about every 60 frames | 1.2 | 1.4 | 1.4 | 1.4 |
| 4K H.264 | 1.1 | 1.3 | 1.4 | 1.6 |

**The preview meanwhile**, 30 frames a second asked of the preview's renderer on the GPU,
its loops on one thread as the app does (decision record 0131), while an analysis of the
1080p video at 20 Mbit/s runs again and again. Milliseconds per frame, in the middle and
at 95 %. "Every core" is the first version of this work, which left each decoder as many
threads as the processor runs, and took its extra threads from 4 on. For the smaller
processors, the preview and the analysis were kept on 8 or 4 of the 12 threads:

| While | Nothing runs | Before | Every core | Now |
|---|---|---|---|---|
| It is stabilised, 12 threads (3 rounds) | 36 / 72 | 44 / 95 | 64 / 134 | 42 / 90 |
| The same, 8 threads (5 rounds) | 41 / 81 | 48 / 86 | 57 / 106 | 46 / 69 |
| The same, 4 threads (5 rounds) | 37 / 50 | 48 / 77 | 92 / 138 | 57 / 87 |
| It is tracked, 12 threads (5 rounds) | 37 / 85 | 47 / 86 | 68 / 157 | 43 / 83 |
| The same, 4 threads (5 rounds) | 41 / 61 | 79 / 118 | 85 / 155 | 71 / 113 |

The preview is about as quick as beside the analyses of before, which ended later or, for
that tracking, about when it does now. On 4 threads a stabilisation still slows it a
little more (57 instead of 48 ms), for an analysis 2.3 times faster (one run). When other
programs already keep every core busy, all of this disappears in the noise: in such a
sitting the preview's slowest frames took as long with nothing beside it as during any
analysis.

## The same to the bit, wherever a jump gives the frame asked for

The tracks and paths are compared with those of the program of before: `track_video`'s
and `stabilize_video`'s tables byte for byte, and the exact bits of every number, on
twelve cases (1080p and 4K, H.264 and 10-bit HEVC, regions that get lost).

One kind of file was an exception, because of a fault that was there before, in the
FFmpeg source; it is corrected since (last lines of this section). In a video with **open groups of pictures** (pictures shown before a
keyframe but stored after it: some cameras and x265's default settings), a jump to the
frame shown just before a keyframe gives the keyframe itself. A stabilisation reads in
order and never meets it. The backward pass of a tracking jumps at the start of each
chunk, so other chunk lengths meet it at other frames. On 14 s test videos (H.264 and
HEVC, a keyframe every 60 frames), one frame of a backward pass was wrong with chunks of
145 frames, where none was with 30; with another selected frame, none was, where six were
with 30. The tracker then sees the frame after the one it asked for: the tracks of before
and of now were up to 0.3 px apart on those videos, and up to 1.8 px on another, where one
frame became uncertain. The fault belonged to `kadr-media`'s jump and is corrected there
(decision record [0078](0078-reading-and-writing-files-faster.md)): with that correction,
no frame was wrong with chunks of 30, 64, 145 or 300 frames.

## Consequences

- What is left is mostly the decoding: FFmpeg alone needs 9.0 of the 13.8 s that the 58
  Mbit/s video took with every core for its decoder.
- **Speed was given back for the preview**, most of all where decoding is what takes the
  time. In earlier sittings, with every core for each decoder, the 1080p
  video at 20 Mbit/s was tracked in 9.7 s where it now takes 13.1 (13.6 before), and
  stabilised in 13.0 s instead of 15.6 (56.1 before); the 4K stabilisations were 1.8 to
  2.1 times faster than before. When nothing plays, that is lost for nothing: an analysis
  that knew it could take every core then.
- A tracking takes about 70 MB more memory in 1080p (343 instead of 272 MB) and 230 MB
  less in 4K (628 instead of 859), where the decoders' own pictures, some for each of
  their threads, are the most of it. A stabilisation takes less: 104 MB instead of 146 in
  1080p, 307 instead of 435 in 4K.
- A stop is answered as fast as before: each thread looks for it before every frame, and
  waits at most for the frame it is decoding, jump included. On that full processor, over
  twelve stops of a 1080p tracking, 0.34 s in the middle and 1.0 at worst (0.30 and 0.88
  before); over eight of a 4K HEVC one, 0.36 and 1.5 (0.67 and 1.3 before).
- The phone runs the same threads, with half the memory per chunk: a portrait video's
  chunks hold 32 frames there, where the program of before read 30, so it jumps nearly as
  often as it did. Its speed was not measured. Its decoder is a chip, which the limit of
  threads does not concern.

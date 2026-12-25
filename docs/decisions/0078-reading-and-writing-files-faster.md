# 0078. Reading and writing files faster, with the same frames and samples

- Status: Accepted
- Date: 2026-12-25

## Context

The owner asked for the fastest Kadr possible. On the computer, FFmpeg reads and writes
every file. Measured on the desktop PC, with a 1080p and a 4K video that have a keyframe
every two seconds:

- A jump in the preview took 104 ms in 1080p and 399 ms in 4K, where the proxy takes 12
  to 17. A step back is a jump: the frames since the keyframe are decoded again each time.
- Two seconds of a clip's sound took over a second while other programs kept the
  processors busy. Reading them is a few milliseconds of work: the rest was FFmpeg
  examining the file, which it does each time one is opened, and starting then ending one
  thread per processor for filters that use none.
- A video's whole sound read the whole file, 1.5 GB for ten minutes of 1080p.
- A proxy was decoded, shrunk and encoded in turn by one thread.
- **A jump asked just before a keyframe showed that keyframe's frame, too late.** FFmpeg
  looks for keyframes by the time they are decoded at, a frame or two before they are
  shown when frames are out of order, and rounds the target to the stream's time unit. In
  a 4K HEVC video, the frame before each keyframe was never shown when stepping back.

An export must still write the same bytes, and the preview show the same frame for the
same moment.

## Decision

1. **Reading says what it is for.** `ReadingPurpose` (`ffmpeg/video_source.rs`) is an
   export or an analysis, the preview of an original, or a proxy. Only the preview's
   ways change; an export jumps where it always has.
2. **The preview jumps sooner.** Two seconds of decoding was the limit for going on
   forwards. It is now 200 ms in a proxy, whose keyframes are 5 frames apart, and in an
   original the longest distance seen between two of its keyframes, half a second at
   least: further, a keyframe is on the way.
3. **A jump that lands late is made again from earlier**, by 0.6, 3, 12 then 60 seconds,
   as far as a little before the stream's start, where its first frames are decoded.
   MPEG-TS files, which FFmpeg cannot enter at keyframes, now give the right frame too.
   A file that refuses to jump that far back (AVI) is read from its first keyframe: a
   refused jump is an error only when it is the first one. The file's first frame is
   never late, even when it starts after zero, as in an AVI file whose frames are out
   of order.
4. **What a file holds is remembered** (`ffmpeg/known_files.rs`): the stream's place, time
   unit, start, codec parameters, rate and rotation, for the last 128 streams opened,
   under the file's path, length and date. The next opening reads the header alone. Only
   for MP4 and MOV files whose header lists the frames: what is read of them does not
   depend on the examination. **No file is kept open**, which would have been simpler: on
   Windows, the owner could no longer move or delete it.
5. **A video's sound passes over its pictures** (`ffmpeg/stream_choice.rs`), once the
   first packet of sound has come, so that a jump lands exactly where it did. Its filters
   start no thread (`ffmpeg/sound_filters.rs`).
6. **Stepping back keeps the frames passed** (`ffmpeg/passed_frames.rs`): after a first
   step back of two seconds at most, those decoded on the way to it, and shows the next
   ones at once. 192 MB at most (15 frames of 4K, 60 of 1080p), as the decoder gave them,
   shared equally between the videos stepped back in together. They are let go at the next
   jump, and as soon as the reading goes on more than 0.2 seconds past where it was before
   the step back: playing from there keeps none. That memory belongs to FFmpeg's decoder,
   which uses it again for its next frames: **the system only gets it back when the video
   is closed**, which the preview does once the playhead has left the clip. Thumbnails,
   which a timeline asks for from right to left, and clips played backwards, which are
   read in windows, say that nobody steps back in them (`expect_no_step_back`).
7. **The preview of a large original is made smaller first**: pictures of more pixels than
   Full HD are averaged down to the size asked for (that of the proxy) straight from the
   decoder's memory, then converted. That is what a phone does (decision record 0073).
   Once the user turns proxies off, all the pixels are asked for: that setting shows the
   originals, as decision record 0055 says.
8. **`quick_frame_near` decodes one keyframe** and nothing else. The computer's thumbnails
   still ask for the exact frame; the preview may use it under a moving playhead.
9. **A proxy is made by three threads**, with queues of 2 decoded and 4 shrunk pictures.
   Making it with the graphics card was left out: its pixels would differ.
10. **An export fills the same picture again** for its encoder, once the encoder has let it
    go, and writes NV12 straight into it. Looking for the encoders that work with a thread
    per make was tried, and left out: it took longer where only one make is there.
11. **The shrinking of pictures** (`picture_shrinking.rs`) adds up rows, then columns, in
    loops the compiler turns into vectors: same sums, same rounding. A 4K picture, exactly
    twice its proxy's size, has a shorter way still.

## Measures

The old and the new programs, in turn, on the desktop PC **while other programs kept every
processor busy**: the times are several times those of a quiet computer, and vary by two
from one run to the next. The ratios are what counts, and a quiet computer gains less
where threads are concerned. `crates/kadr-media/examples/reading_speed.rs` measures
all but the proxies and prints a fingerprint of what it read; those of the old and new
programs are the same wherever the size of the pictures is.

| What | Before | After | |
|---|---|---|---|
| 2 s of a 1080p video's sound | 1 640 to 2 090 ms | 94 to 145 ms | about 15 times |
| of which: filters without threads | 1 830 to 2 250 ms | 111 to 145 ms | |
| of which: a known file not examined | 305 to 385 ms | 94 to 117 ms | 3 to 3.6 times |
| the same, 4K video | 670 to 1 500 ms | 111 to 130 ms | 5 to 13 times |
| The whole sound of a 10-minute video | 1 764 MB read | 676 MB for the same runs | 1.2 to 1.8 times; 19 times when the file is not in memory |
| Steps back, 4K original, median | 750 to 1 080 ms | 4.6 to 4.8 ms | about 200 times; 14 to 23 on average, jumps included |
| Steps back, 4K video's 720p proxy, median | 4.1 to 5.5 ms | 0.6 ms | 7 to 9 times |
| Moves of 0.5 to 2 s forwards in that proxy | 18 to 25 ms | 5.3 to 5.9 ms | 3 to 4 times |
| Quick picture, 1080p original | 371 to 561 ms | 33 to 46 ms | about 11 times |
| Quick picture, 4K original | 717 to 1 236 ms | 191 to 225 ms | 3.7 to 6.5 times |
| A video opened again, up to its first picture, 1080p | 907 ms | 755 ms | 1.2 times |
| the same, 4K HEVC and 4K H.264 | 2 865 and 6 312 ms | 1 483 and 1 375 ms | 1.9 and 4.6 times |
| A 4K original's frames in order, median | 9.1 to 9.6 ms | 4.7 to 5.6 ms | 1.7 to 1.9 times; no clear change on average, where decoding takes the time |
| Jumps in a 4K original | 957 to 990 ms | 628 to 833 ms | 1.1 to 1.6 times |
| Handing 1080p pictures to NVENC, 600 of them | 2.5 to 3.2 s | 2.1 to 2.5 s | 1 to 1.5 times |
| Handing 4K pictures to NVENC, 200 of them | 3.9 to 4.0 s | 2.4 to 3.5 s | 1.1 to 1.7 times |
| A 1080p video's proxy, 60 s | 33 to 60 s | 15 to 22 s | 1.5 to 4 times |
| A 4K video's proxy, 20 s | 18 to 51 s | 14 to 51 s | 0.7 to 1.7 times, 1.1 in the middle: little, on a busy computer |

The proxies, and exports of three videos with libx264 and NVENC, are the same files to
the byte as those of the old code. Seventy steps back in each video show the frames that
reading in order shows; the old code showed the keyframe after it for two of them in the
HEVC one. Moves forwards in an original gained nothing clear: a keyframe every two
seconds, as these videos have, is as far as the old limit.

Making pictures smaller must stay on the preview's own thread, as its other loops do
(decision record 0131). The example `proxy_speed` leaves it to every core, where it takes
processors from the decoder: on this busy computer, reading 5 seconds of 4K in order took
0.7 to 4.8 times as long as with the old code (14 pairs, 1.9 in the middle), and 0.6 to
1.2 times as long with one thread (`RAYON_NUM_THREADS=1`, 6 pairs).

What it costs in memory, for a program that does nothing else:

| What | Before | After |
|---|---|---|
| The timeline's thumbnails of 1, 2, 3 and 4 1080p videos | 133, 244, 355 and 465 MB | 129, 227, 326 and 425 MB |
| A 1080p video played, stepped back in once, then played on | 128 to 133 MB throughout | 138, 243, then 264 MB until it is closed |
| The same in 4K | 426 to 434 MB throughout | 426, 592, then 597 MB until it is closed |

## Consequences

- The preview of a video larger than Full HD without its proxy (not made yet, stopped or
  failed) is as sharp as with it, no more. Turning proxies off shows every pixel, at the
  old speed. Exports, analyses and Claude's pictures are read whole.
- A jump that landed late no longer does. An export of a clip that starts just before a
  keyframe therefore shows the frame before it first, as it should: it may differ there
  from an export of an older Kadr. Checked in MP4 (B-frames, open groups of pictures,
  fragments, edit lists), MKV, FLV, WMV, AVI, MPEG-TS and MPEG-PS files. One limit
  remains: a jump still late from a minute earlier is left there, in a file with more than
  a minute between two keyframes.
- The last frames of AVI and MPEG-PS files come out of the decoder without a time. Kadr
  took them for the first ones: once such a file had been read to its end, every moment
  showed its last frame. They now follow the frames before them, so the end of an export
  of such a file no longer skips to the last frame.
- A file changed without changing its length or its date would be read with the
  parameters of the one before. Kadr's proxies already rely on the same rule (decision
  record 0055).
- Five small modules hold the `unsafe` code of `ffmpeg/`, one question or one field each
  that `ffmpeg-next` does not offer.

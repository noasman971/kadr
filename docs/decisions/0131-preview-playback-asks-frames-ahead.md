# 0131. The desktop preview asks playback frames ahead

- Status: Accepted
- Date: 2026-12-17

## Context

The owner found the preview jerky while playing a 1080 × 1920 phone video at
30 fps on the laptop (2026-12-17), and asked whether the computer or Kadr was at
fault.

The desktop preview asked **one frame at a time**: the frame under the playhead,
then, once it had come, the frame under the playhead by then (decision 0022 and
`docs/desktop-app.md`, "Preview"). The preview thread rendered only the newest
waiting request. That is right for scrubbing (the preview never falls behind),
but while playing it means that each frame costs a whole round trip (render,
IPC, drawing) and that nothing is ready ahead of time:

- With `preview_frame_times` on that video, a preview frame took 8 to 15 ms in
  the middle on a quiet laptop, but 12 to 20 % of them took more than the
  33 ms a 30 fps frame lasts, and some 100 to 360 ms when other programs were
  busy. Each of those is a frame skipped or shown late: a jerk.
- Frames were drawn whenever their answer came, not when the playhead reached
  them, so even fast frames came at an irregular pace.

Reading the file in order was not the cause: playback decoded frame after frame
with no jump (checked by tracing the source's jumps).

**Other programs made each frame much slower**, and not in the decoder. With
ten of the laptop's 22 cores kept busy by a test program (`preview_frame_times`,
2026-12-18), decoding in order still took 1.1 to 1.7 ms a frame, but a whole
preview frame went from 8 ms in the middle (95 %: 17 ms) to 64 to 68 ms (95 %:
390 to 655 ms). That video is shown as it is and shrunk to the panel's size, a
loop that rayon spreads over one thread per core: such a loop ends with its
slowest piece, and with the cores shared, some piece often waited for its
turn. With rayon on one thread, the same frame took 21 to 30 ms under that load
(14 ms with every core free); on four threads, 59 ms.

The mobile editor already plays frames ahead (decision 0049,
`apps/mobile/src/lib/playback/framePlayer.ts`), with its own preview thread.

## Options considered

1. **Keep one frame at a time, make each frame cheaper** (smaller composition,
   proxies). Helps the median, not the stalls: a frame delayed by another
   program still shows as a jerk.
2. **Ask a few frames ahead and draw each one when the playhead reaches it.**
   The engine works on the next frames while one travels to the web view, and
   a slow frame is covered by the frames already waiting.
3. **Render a stretch of frames in one request** and stream them. Fewer round
   trips, but a new protocol, and a seek or an edit must cancel a stretch in
   progress.

## Decision

Option 2.

- **Two kinds of preview frames** (`kadr_app_backend::media_workers::PreviewFrameKind`).
  A **still** frame (the playhead stands or is moved by hand, an edit, a
  pause) replaces every frame still waiting, which is answered "superseded",
  as before. **Playback** frames wait in the order asked. The thread keeps its
  waiting jobs in a line: a pause or a seek, which ask a still frame, drop the
  playback frames at once, so they never delay the picture the user waits for.
  `render_preview_frame` takes `for_playback`.
- **The front end asks about 200 ms of the edit ahead** (`framesAheadFor`: 6
  frames at 30 fps, 12 at 60, between 3 and 12) from the frame under the
  playhead, every `|speed|`-th frame at 2× and 4×, downwards when playing
  backwards (`apps/desktop/src/lib/preview/playbackFrames.ts`).
- **The playhead decides what is drawn.** At every playhead move, the latest
  frame that is due (the playhead has reached its start) and has come is drawn;
  earlier ones are dropped. The playhead follows the sound, so pictures stay
  with it.
- **Frames that would come too late are not asked.** When answers take longer
  than the edit plays (median of the last five round trips), the next frame
  asked is the one after the frame expected under the playhead when its answer
  comes back, as the mobile player does.
- **A computer that cannot keep up gets evenly spaced frames.** The back end
  renders playback frames in order, so the time it spends on each is the time
  from when it could start on it (asked, and the frame before answered) to its
  answer. When the median of the last five is more than 1.25 frames of the
  edit, only every second (third…) frame is asked (`frameStepFor`): 15 regular
  frames a second rather than runs of frames broken by frames made too late and
  dropped.
- A new start of playback (play, a seek or an edit while playing, a shuttle
  speed), another revision or another size asks its frames afresh: answers for
  the old ones are ignored.
- **The preview thread runs its parallel loops on itself alone**
  (`run_parallel_loops_on_this_thread`: a rayon pool of one thread, the preview
  thread itself, as `use_current_thread` allows; the renderer's decoders cannot
  move to another thread). Its loops (shrinking, converting, composing on the
  CPU) no longer wait for pieces stuck behind other programs, nor for exports
  and analyses, which keep rayon's global pool.

## Consequences

- A stall shorter than the frames waiting (about 200 ms) no longer shows, and
  frames are drawn at the edit's pace instead of when their answer comes.
- Each playback frame starts on its frame's first tick (as the export reads
  it), where the still frames use the playhead's exact position.
- The engine renders up to a few frames that are never shown when playback
  stops or the computer is too slow: a few milliseconds each, on the preview
  thread only.
- Memory: the frames waiting are small (about 1 MB each in a laptop's panel,
  12 MB at most for a 4K full screen).
- The picture is drawn when the audio clock reaches it, not when the sound
  leaves the speakers: the output latency (a few tens of milliseconds) is not
  taken into account, as before.
- On a quiet computer a preview frame costs more on one thread (14 ms instead
  of 8 for that video), still well within a 30 fps frame. A 4K video at its
  canvas's size would cost about four times as much to shrink, but such heavy
  videos are shown from their 1080p proxy (decision 0055). On a computer
  without a usable GPU, composing on the CPU on one thread is slower too.
- Rayon leaves a small record allocated for the preview thread (its pool's
  worker state, once per preview thread): nothing else is left behind, and no
  thread is started.

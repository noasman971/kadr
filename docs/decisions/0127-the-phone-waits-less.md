# 0127. The phone waits less: Play, the touch timeline, writing pictures

- Status: Accepted
- Date: 2026-12-25

## Context

The owner asked for both apps to be as fast as possible. Reading the phone's side, five
places seemed to wait, or to do again what was done:

- A **pause** put the phone's audio to rest, and the next Play waited for it to run again.
- The **touch timeline** went over all its cues, gave its canvas new memory and asked the
  page for the theme's colours, at each frame of a slide.
- Pictures were written into the encoder's memory **one byte at a time**.
- The **sound decoder** is given one compressed frame, then waited for, for every 21 ms of
  sound.
- An **encoder** whose input is full is waited for through its outputs, up to 10 ms for the
  pictures', then up to 10 ms for the sound's, even when room comes meanwhile.

And nobody could say what an export costs on the owner's phone: nothing measured it. A
change was kept only if a measure showed its gain.

## Options considered

1. **The output after a pause.** Always awake (the battery), at rest at once (as before), or
   **awake for a moment**, 15 s, unless the page is hidden.
2. **Finding the cues on screen.** An index by time kept beside the view, or **a binary
   search** in the track's own list: `kadr-core` keeps a track's clips in order and apart.
3. **Knowing what an export costs.** A screen in the app, or **a line in the log**, beside
   those of the videos read.

## Decision

### Play after a pause (`playback/soundPlayer.ts`)

`stop()` leaves the output running, and `rest()`, 15 s later, suspends it. The 15 s count from
the pause: every touch of the timeline pauses again, and changes nothing to them. `rest()`
comes at once when the page is hidden or the project closed. An output kept awake has shown
that its clock moves: Play then waits only for the sound itself. A context just created, or
one that rested, is still waited for (a new context's clock stands still, then jumps, decision
record 0049).

Only an output that works is kept awake. One whose clock has stopped, or that did not start,
rests at once, and one whose clock stood still during the pause, or that the phone put to
rest itself, is rested and opened again by the next Play: awake as it was, it would play
nothing.

### The touch timeline (`EditorTimeline.svelte`, `editing/visibleClips.ts`)

The project's view is `$state.raw`, as on the computer: it is always replaced whole. The cues
on screen are found by a binary search, except while one is under a finger (it may be shown
where it was not). The canvas is given a size only when it changes, and is otherwise cleared
with its settings put back as they were. The theme's values are read once: the app is always
dark (decision record 0145).

### Pictures and the codecs' memory (`mediacodec/picture_layout.rs`)

Rows of plain bytes are written whole, and colours stored side by side (NV12, NV21) are
written and read in pairs. The former code stays in the tests, which compare every byte of
both, in every layout.

### What an export costs (`mediacodec/writing_report.rs`)

One line in the phone's log for each export and proxy: its size, encoder and pictures, and
the seconds until each picture came, encoding them, until the sound came, encoding it, and
finishing (docs/android.md, "How long an export takes"). It is timed by what writes the file,
which sees every step whoever does the others, and names no file.

### Not kept

- **Giving the sound decoder 16 frames ahead.** The samples were the same, and the time too:
  see below.
- **Waiting for the encoder's free buffer rather than its next output.** The files were the
  same; the emulator, busy with other builds, showed no gain. It could matter with a phone's
  encoder. The line above will tell: at 360p on the emulator, *encoding the sound* takes as
  long as encoding the pictures, which is probably waiting for room. If a phone's export
  says so too, this is the first thing to try again.

## Measurements

**Nothing was measured on a phone**: none was connected. The computer is the owner's desktop
PC, busy with other builds, old and new in turns: only the ratios mean something. "Emulator" is
the API 36 one, whose codecs are Android's own, on the computer's processor.

| What | Before | After | Times quicker |
|---|---|---|---|
| Play after 6 s of pause, the output alone (emulator's Chrome, 8 of each) | 59 to 236 ms (93 in the middle) | 0.8 to 1.8 ms | the wait is gone |
| Play after about 2 s of pause, the output alone (Edge on the computer, 10 of each) | 83 to 257 ms (126 in the middle) | 0.7 to 1.1 ms | the wait is gone |
| One movement of the timeline, 3 clips (Edge on the computer, 4 runs of 240) | 0.5 to 0.7 ms | 0.3 to 0.4 ms | 1.3 to 2 |
| The same, 40 clips and 100 cues | 0.9 to 1.1 ms | 0.3 to 0.4 ms | 2.5 to 3 |
| The same, 40 clips and 800 cues | 1.4 to 1.5 ms | 0.4 ms | 3.5 to 3.8 |
| The same, 300 clips and 800 cues | 11.6 to 11.7 ms | 0.4 to 0.5 ms | 23 to 29 |
| Writing a 1080p picture for an encoder (computer, 72 turns) | 2.5 to 3.1 ms in the middle | 0.35 to 0.37 ms | about 7 (2 to 33), always quicker |
| Reading its colours, side by side (computer, 48 turns) | 0.74 to 1.01 ms in the middle | 0.63 to 0.72 ms | 1.15 to 1.5, slower in 9 turns |
| *Not kept:* 30 s of AAC, 16 frames ahead (emulator, 9 turns) | 6.0 s | 5.7 s | 1.1 (0.7 to 1.4) |
| *Not kept:* 30 s of MP3, 16 frames ahead | 4.6 s | 4.6 s | 0.9 (0.8 to 1.2) |
| *Not kept:* 20 s of 360p video written, waiting for the free buffer (emulator, 3 turns) | 8.6 to 15.2 s | 9.0 to 15.5 s | none seen |

**No gain was seen on a whole file.** Writing a 4 s 1080p video on the emulator took 2.4 to
10.7 s with the old program and 3.5 to 22.5 s with new ones, on a computer at 100 % load. Most
of the new turns also held the wait for the free buffer that was not kept; the program as it
is ran once, 3.6 s against 2.4 s for the old one beside it. Only the copy itself is proved
quicker, by about 2.5 ms a picture on the computer: encoding covers it there. The log line of
an export on the owner's phone is what will tell.

The timeline's canvas is the same to the pixel in nine states (slides, selections, other
sizes, other projects), and so are the pictures and sound of the videos and proxies written
on the emulator by the old and the new program, at 1080p and at 360p.

## Consequences

- The line of each export is the first thing to look at on the owner's phone: it says
  whether drawing or encoding is the limit there.
- Code that changes the project's view on the phone must give a new one, never change the
  one shown: `$state.raw` would not see it.
- A colour of the timeline read through `themeValue` never changes while the app runs. A
  light look would have to forget them.
- The phone's audio stays awake for 15 s after a pause, whatever is touched meanwhile, unless
  Play comes first.
- Every pause goes through `SoundPlayer.stop()`, many times in a row: what it plans must not
  depend on being the last call.

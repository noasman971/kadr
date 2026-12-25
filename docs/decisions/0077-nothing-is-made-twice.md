# 0077. Nothing is made twice: thumbnails, waveforms, sound levels, proxies, Play

- Status: Accepted
- Date: 2026-12-25

## Context

The owner asked for both apps to be as fast as possible. Reading the desktop app, five
places did again work already done, or made the user wait for work that could have been
done before:

- **Thumbnails and waveforms** lived in memory only: a project opened again read all its
  files again. A clip's strip was also read **backwards**, the last thumbnail asked being
  made first (decision record 0049), so each one decoded again what the one before it had
  just decoded.
- **The silence dialog** read the clip's whole sound again each time a setting moved.
- **Proxies**: one thread looked for them in the cache and made them. A project opened
  while a proxy was being made waited minutes for the proxies it already had.
- **Play** opened the audio output, then asked for the first second of sound, which was
  only then decoded.
- **Dragging the playhead** over a video without a proxy waited for the exact picture of
  each place passed, although nobody looks at it closely.

A thousandth of the time is only possible where work is not done at all: these are such
places.

## Options considered

1. **Where to keep thumbnails and waveforms.** In the project's folder (copied and shared
   with it, and dirty in a synced folder); in one database file (a new dependency, and a
   damaged file loses everything); or **one small file each in the app's cache folder**,
   beside the proxies.
2. **What to keep of a searched sound.** Its samples (hundreds of megabytes); the silences
   for a few thresholds (only right for those); or **the mean square of each 10 ms**, which
   is all the detection looks at, whatever the settings: 0.5 MB for ten minutes.
3. **A drag over an original.** Keep only exact pictures; a second decoder running ahead;
   or **the phone's rule** (decision record 0074): the keyframe a little before, then the
   exact picture.

## Decision

### Sound levels

`SoundLevelMeter` (`kadr-vision`) turns samples into one mean square per 10 ms, and
`WindowLevels::silent_ranges` finds the silences of any settings in them. It is the former
detection cut in two: same sums, in the same order. `SoundLevelCache` (`kadr-engine`) keeps
the levels of the last four sounds searched, by file, version of the file and range. A
search stopped by a newer one leaves what it measured, and the next one goes on from
there. The dialog searches as soon as a setting moves, and shows its progress only when a
search lasts.

### Thumbnails and waveforms on disk

`OverviewCache` (`kadr-engine/src/overview_cache.rs`), in `overviews` beside the proxies on
the computer, in the app's own `Overviews` folder on a phone:

- **A name says exactly what the file shows**: a hash of a format version, the media file's
  full path, length and modification time (`SourceFingerprint`, the proxies' own rule), and
  the moment and size of a thumbnail, or the precision of a waveform and how much of the
  file it reads (two projects may know a file by the lengths it had when each imported
  it). The same words are in the file and compared when it is read. A media file changed,
  replaced or moved is another one: nothing of the old one is found. One that changes
  while it is read is read again, once.
- **Nothing is lost**: pictures are PNG, exact to the pixel. Only exact pictures are kept:
  on a phone, a thumbnail read from an original is the keyframe before its moment, and is
  not.
- **Damage is harmless**: a file is written under another name, then renamed, and holds a
  checksum. One that is wrong is deleted, and made again.
- **500 MB at most** (100 MB on a phone), the least recently used deleted first (a file
  used is marked so, at most once an hour).
- **Nobody waits for a write**: a thread of its own compresses and writes. When more than
  256 overviews wait for it, the next ones are not kept.
- **The last 16 MB made are in memory too**: found before they are written, and even where
  they cannot be (a full disk).

The thumbnail thread answers what it finds there as soon as it is asked, before making any
other, and looks again when a thumbnail's turn comes: one asked several times is made
once. It makes the thumbnails of one file asked within 100 ms of each other in the order
of their times; the strip asked last still goes first. A decoder kept open on a file that
changed is closed and opened again.

The page kept its own copies by path alone. It now forgets them when the window gets the
focus back, and asks again for what is on screen: a file can only change while the user is
in another program, and the back end answers from what it kept. It leaves alone what it
still waits for: a slow strip asked again at each return took a thread for each request,
and the answer shows the file as it is when it comes anyway.

### Proxies

Two threads instead of one (`proxy_jobs.rs`): one looks for proxies in the cache, for every
video first, then reads the other videos' descriptions to know which need one; the other
makes them. Both take the videos under the playhead first, then the open project's in the
order of its timeline, then the others. The proxy being made is never stopped for another.
Dropping `ProxyJobs` stops it, and waits for both threads. What a change of the shared board
records is told to the page in the same order, or a proxy stopped just as it is queued
would be made all the same.

### Play

- After each answer, the back end decodes the five seconds that follow
  (`PlaybackSound::prepare_after`), as it already did on the phone.
- Once the playhead has rested 200 ms, the back end makes the second Play would ask first and
  keeps it (`PlaybackSound::prepare_where_playhead_rests`). A first version simply asked for
  that second as Play does: a clip played faster is then decoded whole with the mixer held,
  and Play elsewhere waited for it. After a rest on an hour of sound at 1.5 times its speed,
  Play on another clip took 14 to 16 s, and takes 0.4 to 0.7 s now, as without any rest
  (0.4 to 0.8 s; three runs). No request waits for a sound it does not need, a new rest or
  Play stops what was being prepared after the sound being made, and one made from more
  than a minute of its file is left for Play itself, which waits for it as it always did.
- Each project has its own sound on the computer too (`OpenProjectSound`): what is still
  being decoded for the one left neither fills the next one's memory nor takes its turn.
- Play asks for the first sound while the audio output starts, instead of after.

### A quick picture while the playhead is dragged

`PreviewFrameKind::QuickStill` is a still frame which may show, for a video read from its
original, the keyframe a little before (`VideoFrameSource::quick_frame_near`). The panel
asks for one a second or more away from the last frame, when a video there has no ready
proxy, then for the exact frame as soon as it is drawn (`preview/stillFrames.ts`). The rule
of decision record 0074 holds: never for a clip with a tracked blur or a stabilisation
(`frame_composer.rs` sees to it). Playback, exports and Claude's pictures never ask for
one.

## Measurements

On the owner's desktop PC, in release, while other programs built and measured: each
pair one after the other, several times, and only the ratios mean something. The program is
`repeated_work_times` (`kadr-app-backend/examples`), which also checks that both sides give
the same cuts, pictures, waveform and sound. "60 s" is a 1080p H.264 video with a keyframe
every 2 s; "4K" is 21 s of H.264 at 60 Mbit/s.

| What | Before | After | Times quicker (middle) |
|---|---|---|---|
| Each silence search after the first, 10 min of speech | 30 s | 0.7 ms | 43,000 (one run) |
| The same, 60 s video and 4K | 1.7 to 5.2 s | 0.6 to 21 ms | 80 to 5,900 (2,000) |
| Waveform at the second opening, 10 min of speech | 3.6 s | 1.1 ms | 3,400 (one run) |
| The same, 60 s video and 4K | 1.2 to 11 s | 0.6 to 29 ms | 80 to 17,000 (1,800) |
| Strip of 60 thumbnails at the second opening | 17 to 107 s | 47 to 650 ms | 26 to 1,200 (260) |
| Play's first second of sound, once prepared | 0.8 to 1.9 s | 0.3 ms | 2,900 to 7,300 (5,400) |
| A proxy in the cache, while the 4K video's is being made | 15 and 33 s | 2 and 33 ms | 1,000 and 7,000 |

Play was measured once its sound was prepared as described above, in four runs on the last
two videos. The same runs gave 2,200 to 7,600 for the silence searches, 850 to 2,800 for
the waveforms and 74 to 1,100 for the strips opened again.

What does **not** get a thousand times quicker:

- **The first time** is still the first time: the first silence search and the first
  waveform read the sound as before.
- **A strip made for the first time**: with five thumbnails a second (zoomed in), its order
  makes it 1.4 to 12 times quicker (4.7 in the middle). With one a second and a keyframe
  every two, the order gains nothing (0.6 to 2.0 times, 0.95 in the middle): the source
  decodes on past a keyframe rather than jump to it. With the reading package's jumps (the
  branch of the same day, tried in a throwaway copy), 0.8 to 1.9 times (1.25).
- **The quick picture**, with that package's `quick_frame_near`: in the middle, 68 to
  82 ms instead of 315 to 347 (60 s video), 0.33 s instead of 1.3 to 1.6 (4K), 0.61 to
  0.63 s instead of 1.3 to 1.4 (4K HEVC in 10 bits), so 2 to 5 times quicker. Without it, the
  computer's quick picture is the exact one, and nothing is gained.

The cuts were also compared with the program from before this work (`kadr-cli
remove-silences --save-project`): the same timelines for three files and three
thresholds.

## Consequences

- The app's cache folder holds up to 500 MB more. *Delete the proxies* leaves it: the
  overviews are small, and go by themselves.
- A new way of making thumbnails or waveforms (another shrinking, other colours) must
  change `OVERVIEW_VERSION`, or the old ones are still shown.
- A thumbnail kept from an original is shown even once the video has a proxy, and the
  other way round: they differ by the proxy's compression only.
- The phone gets the sound levels kept, the order of a strip and the overviews kept on
  disk, through the shared crates. It keeps a thumbnail only once its video has a proxy:
  before, it shows the keyframe before its moment. It already had the rest: the sound made
  ahead (decision record 0049), its proxies in line (0146), the quick picture (0074).

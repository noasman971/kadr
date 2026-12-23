# 0049. The mobile editor's second slice: sound in sync, exports in the gallery, thumbnails

- Status: Accepted
- Date: 2026-12-11

## Context

The mobile editor's first slice (decision 0047) opens a phone video, cuts it on
a touch timeline and exports an MP4 into the app's own folder. It left out, among
others, what makes it usable as a phone editor rather than a demonstration:

- **playback is silent**: the frame player (`apps/mobile/src/lib/playback/framePlayer.ts`)
  keeps its own clock, started by the first frame drawn;
- **the export stays in the app's folder** (`Android/data/org.kadr.mobile/files/Exports`),
  which the gallery does not show, Android 11 and later hide from file managers,
  and which goes away with the app;
- **the timeline shows grey boxes** with the clip's name, so finding a moment
  means scrubbing.

The desktop app does all three (decision 0022: the engine mixes the timeline's
sound, which the web view plays with Web Audio as the clock; a thumbnail thread
reading proxies, decision 0055). Its code is split between the shared editing
layer (`kadr-app-backend`, decision 0047) and the desktop crate, where the sound
command, the picture threads (`media_workers.rs`) and the byte layouts
(`binary_messages.rs`) still are.

Questions:

- how the phone plays sound in sync with pictures that arrive late or not at all;
- where an export goes, with which permissions, and how it is shared;
- where thumbnails are made and how they reach the timeline;
- what the slice leaves out (the suggested music track and titles).

## Options considered

1. **Sound.**
   1. **Web Audio in the web view, the sound as the clock**, as on the desktop:
      the engine mixes a second at a time with `TimelineSoundMixer` (the
      export's recipe per clip, `clip_gain`), Web Audio plays each chunk at an
      exact time, and the frame player shows each frame in the slot the sound's
      clock gives it, skipping frames that come too late. No new dependency;
      the same mix as the export and the desktop.
   2. **Native audio from Rust** (AAudio through `oboe` or `cpal`): lower
      latency and no bytes through the web view, but a second clock that the
      page must ask over the IPC to place its frames, Android-only code, a C++
      dependency (`oboe`), and nothing shared with the desktop.
   3. A muxed sound file played by an `<audio>` element: needs a sound export
      after every edit.
2. **Where the export goes.**
   1. **Export into the app's folder as now, then move the file into the
      gallery** through Android's `MediaStore` (`Movies/Kadr`, the app's own
      entry: no permission from Android 10 on), and share the gallery's entry
      with the system's share sheet (`ACTION_SEND`). One copy; the export's
      engine path does not change.
   2. **Export straight into `MediaStore`** through a file descriptor: no copy,
      but the engine names its output by path everywhere (`export_file`, the
      FFmpeg sink, the tests, the export job's "replace" rules), and the
      MediaCodec sink would need a second way to open its file. A copy takes
      about a second per 100 MB.
   3. **Keep exports in the app's folder and only share them**: the user would
      not find the video in the gallery.

   On **Android 9** (API 28) an app writes into the shared `Movies` folder only
   with the `WRITE_EXTERNAL_STORAGE` permission, asked at run time; no Android 9
   device or emulator image is available to test that path.
3. **Thumbnails.**
   1. **The desktop's thumbnail thread** (`ThumbnailWorker`, reading proxies,
      one decoder kept per file) moved into `kadr-app-backend`, thumbnails
      answered as RGBA bytes; the front end keeps them and draws them in the
      timeline's canvas, at times rounded to a step that depends on the zoom so
      sliding and zooming reuse them (as the desktop's filmstrip does).
   2. **Small frames from the preview thread**: no new thread, but every
      thumbnail would delay the next scrubbing frame.
   3. **A strip of thumbnails made once per video** when its proxy is made:
      fewer requests, but a fixed spacing that zooming outgrows, and more
      engine work. Possible later, if requests prove costly on a phone.
4. **Music and titles** (suggested "if there is room"). Each needs its own touch
   interface (a second lane on the timeline and moving clips between lanes for
   music; text entry with the phone's keyboard, placement on the preview and a
   style sheet for titles). The back end has their gestures already.

## Decision

- **Sound: option 1.1.** The mixing command's body moves into
  `kadr-app-backend` (`playback_sound`, with the byte layouts,
  `binary_messages`), and both apps answer `get_timeline_sound` with it. The
  mobile front end plays the chunks with Web Audio (`soundPlayer.ts`, the
  desktop's scheduling rules: a second at a time, two seconds ahead, a late
  chunk started part-way). The frame player takes an **outside clock**: when
  the sound is playing, the moment a frame's slot starts is the moment its
  sound is *heard*, read from Web Audio's output timestamp (which counts the
  output's latency, Bluetooth included), so a late frame is skipped and the
  sound never waits. The editor's player also skips a frame whose answer is
  expected after its slot has begun (the median of the last five round
  trips): on a device too slow for every frame, the frames it shows then come
  with their sound instead of a round trip after it (on the emulator, before
  this, every frame asked while behind came 100 to 400 ms late). When the web
  view cannot play sound (no audio output), playback goes on silently on the
  frame clock, as in the first slice. The measurement screen's player is
  unchanged (no outside clock, no prediction), so its figures stay comparable.
- **Exports: option 2.1.** A Kotlin plugin of the app (`GalleryPlugin`, beside
  the photo picker's, decision 0048) copies the finished export into
  `MediaStore` as a pending entry of `Movies/Kadr`, publishes it, then deletes
  the app's copy, and opens the share sheet on the gallery's entry. The front
  end does it as soon as the export finishes and shows where it went. **On
  Android 9**, the export stays in the app's folder and the share sheet offers
  it through the app's `FileProvider` (to Photos, Files or a messenger, which
  save it): no permission prompt for a path that cannot be tested yet. On the
  computer, nothing is published (the export stays in `Exports`).
- **Thumbnails: option 3.1.** The desktop's `media_workers` (its preview and
  thumbnail threads) move into `kadr-app-backend`; the mobile app starts a
  thumbnail thread reading the proxies (decision 0046) and answers
  `get_thumbnail` like the desktop. The touch timeline tiles each clip with
  thumbnails of the moment of the file at each tile, through the desktop's
  `sourceTicksAt` (speed, curves, direction).
- **Music and titles are the next slice** (option 4), with more than one
  track on the timeline: the three pieces above are each needed every time the
  app is used, and each is checked on the emulator before the next starts.
- The slice ships in small pull requests: this record with the sound, then the
  gallery and sharing, then the thumbnails.

## Consequences

- Both apps play the same sound as the export, from one implementation; a
  change to the mix changes both. The desktop's sound, thumbnail and preview
  threads now live in `kadr-app-backend`, re-exported by `kadr-desktop` under
  their old names.
- Sound costs the web view about 384 KB per second of playback (stereo 32-bit
  float at 48 kHz), fetched once a second, two seconds ahead.
- **To watch on a phone:** the first play of a clip decoded its whole sound. Since
  phase 9t, `TimelineSoundMixer` decodes a clip played at normal speed without sound
  effects in parts of ten seconds, prepares the next one ahead, and keeps three
  minutes of sound on a phone (ten on the computer). To measure with long videos on
  a mid-range phone.
- Exports appear in the phone's gallery (Photos, the photo picker) under
  `Movies/Kadr` and are deleted from the app's folder once there; deleting them
  from the gallery deletes them. Uninstalling Kadr keeps them.
- Android 9 users share their export instead of finding it in the gallery,
  until the permission path is written and tested on an Android 9 device.
- Thumbnails come from the proxy once it is made, from the video before (slower
  jumps, so the first thumbnails of a new project take longer).
- **Not in this slice** (next ones): music and titles with more tracks on the
  timeline, deleting and renaming projects, a release signing key, Android 9's
  gallery, and the owner's phone and a mid-range phone measured (decision
  0044).

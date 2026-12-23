# 0046. Proxies on Android: every opaque video, 1280 × 720, every frame a keyframe, made with MediaCodec

- Status: Accepted; since decision record
  [0074](0074-a-phones-gpu-reads-large-videos.md), a keyframe every 8 frames instead of
  every frame, and the GPU shrinks the pictures where it can
- Date: 2026-12-11

## Context

Decision 0044 kept the mobile interface in Tauri after the trial on the owner's
phone (Samsung Galaxy S26 Ultra): playback played every frame on time, but a jump
while scrubbing took 370 to 390 ms at p95, against the 150 ms limit. Tauri added
only 12 to 15 ms; the engine's own jump took 191 to 214 ms (median) and 355 to
374 ms (p95). The MediaCodec backend jumps to the keyframe before the frame asked
for and decodes every frame from there, and the trial's videos have a keyframe every
2 s, like phone and camera recordings: up to 60 frames decoded for one picture.

On the computer, decision 0055 answers the same problem with proxies: a 1080p
H.264 copy with a keyframe every 5 frames, made with FFmpeg for heavy videos, read
by the preview only. The MediaCodec backend made none (`MediaBackend`'s default),
so Android previewed from the originals, and `proxies.rs` was a desktop test
(decision 0045).

Questions:

- which videos get a proxy on a phone;
- its size and keyframe spacing, given how MediaCodec decodes;
- how to make one without FFmpeg (no swscale, no libx264);
- how a proxy made on a phone and one made on a computer stay apart;
- what else could make jumps quick, if proxies are not enough.

## Options considered

1. **Which videos.**
   1. 0055's rule (large, slow to decode or high bit rate): a 1080p30 H.264 phone
      video gets no proxy, yet it is exactly the trial's slow case. The jump's cost
      on a phone comes from the keyframe spacing, not from the decoding work.
   2. **Every opaque video**: every recorded video has keyframes far apart.
2. **Keyframe spacing.**
   1. Every 5 frames, as on the computer: up to 4 extra frames decoded per jump.
      On the computer slice threads make those cheap; MediaCodec decodes one frame
      at a time through a hardware pipeline, so each extra frame costs a whole
      decode, and the decoder holds frames back until its pipeline fills.
   2. **Every frame a keyframe**: a jump decodes the frame asked for (and a frame
      or two after it, until the decoder gives its first output). Files are about
      twice as large per frame.
3. **Size.** 1920 × 1080, as on the computer, or **1280 × 720**: a phone's preview
   shows a landscape video about 1080 device pixels wide, a vertical one about 1236
   high (the trial on a 1080 × 2400 screen), and a smaller picture is quicker to
   decode, shrink and compose.
4. **Shrinking.** MediaCodec does not scale. Kadr's GPU renderer could, but needs a
   device and differs between phones; **the CPU box filter** the engine already used
   for the preview (moved from `kadr-engine` to `kadr-media`, shared with the
   engine) is exact, parallel (rayon) and cheap at these sizes.
5. **Telling formats apart.** One proxy format for both platforms (the computer's
   proxies would change), or **a format per platform**, recorded in each proxy's
   description.
6. **Other ways to quicker jumps.** Keeping decoders open between jumps (they are:
   the preview's composer keeps each clip's source open, and a jump flushes the
   decoder instead of creating one); showing the nearest keyframe first while the
   playhead is dragged (needs no proxy, but shows the wrong frame first, and with
   all-keyframe proxies every frame is a keyframe); MediaCodec's low-latency
   decoding (`KEY_LOW_LATENCY`, Android 11 and later, honoured by some decoders
   only, not by the emulator's).

## Decision

- **Every opaque video gets a proxy on a phone (option 1.2), 1280 × 720 at most
  (option 3), every frame a keyframe (option 2.2).** `kadr_engine::proxies::ProxyFormat`
  holds a platform's format: `COMPUTER` (0055: 1920 × 1080, a keyframe every 5
  frames, `ProxyRule::HeavyVideos`) and `PHONE` (1280 × 720, every frame,
  `ProxyRule::EveryVideo`, reason `ProxyReason::SlowToJump`).
  `ProxyFormat::for_this_platform()` gives `PHONE` on Android, and `ProxyCache::new`
  uses it. A video that may be transparent still gets none (0055).
- **The MediaCodec backend makes them** (`kadr-media/src/mediacodec/video_proxy.rs`):
  the original read in order by its MediaCodec source (frames upright, at their
  exact times), each picture shrunk on the CPU by `kadr_media::picture_shrinking`
  (option 4), encoded by the phone's H.264 encoder (Baseline profile, an
  `i-frame-interval` of 0: every frame a keyframe; 0.3 bits per pixel and frame,
  about 8 Mbit/s at 720p30; then Android's software encoders, with and without the
  profile), and written by Android's MP4 writer. Frame times and the colour matrix
  and range are the original's; no sound, as on the computer.
- **Proxies are read with `open_video_proxy`**, a MediaCodec source that jumps to
  the frame asked for unless it is at most 100 ms ahead (originals: 2 s), since a
  keyframe is never far.
- **Each proxy's description says the format it was made in** (`madeAs`: largest
  size and keyframe spacing; option 5). A cache never uses a proxy made in another
  format, so a phone never reads a computer's proxy, nor the other way round.
  Descriptions written before have no `madeAs` and read as the computer's: the
  computer's proxies are unchanged and still used.
- **0055's rules hold**: only the preview's frame composer and the thumbnail maker
  read proxies (never the export, Claude's pictures or the blur analysis), blur
  regions stay in the original's pixels, and nothing about proxies goes in `.kadr`
  files.
- **The trial app makes and uses them** (`apps/mobile/src-tauri/src/proxy_maker.rs`):
  opening a video finds or makes its proxy on a thread of its own, in the trial
  folder's `proxies` folder; the preview reads it once ready. A measurement waits
  for the proxy and can turn proxies off (`"proxies": "off"`) to compare.
- **Option 6 waits for the phone's numbers.** Decoders already stay open between
  jumps, and an all-keyframe proxy has no keyframe to show first. If jumps from a
  proxy still miss 150 ms on a phone, low-latency decoding and dropping
  frames asked for while the decoder works come next, measured with the trial.

## Measurements

On the Android 16 emulator (x86_64, desktop PC, MediaCodec through the emulator's
`c2.goldfish.h264.decoder`, which decodes on the PC; the CPU renderer, since the
emulator runs without Vulkan), 2026-12-11. The emulator's absolute numbers say
little about a phone (docs/android.md, "Measurements"); its ratios between variants
measured in one sitting do.

**The engine alone** (`preview_frame_times`, docs/android.md, "Proxies"), the
trial's 20 s 1080p30 H.264 video (a keyframe every 2 s, B-frames, 15 Mbit/s),
preview frames fitting 1080 × 1236 (the trial's preview area), medians (p95):

| 1080p canvas | Decoding in order | A jump | Playback | Scrubbing |
|---|---|---|---|---|
| Original | 16.3 ms (29.0) | 554 ms (884) | 26.6 ms (40.1) | 627 ms (1 288) |
| Proxy, 1280 × 720 | 7.6 ms (9.7) | **21.1 ms (24.9)** | 56.6 ms (73.9) | **72.0 ms (92.1)** |

- Making the proxy took 21.3 s for 20 s of video, with the emulator's H.264
  encoder; it weighs 20.7 MB (8.3 Mbit/s).
- *Playback* got slower from the proxy: on a 1080p canvas the preview composes at
  1920 × 1080 (its half does not cover the preview), where the original is copied
  one to one but the 720p proxy is enlarged, and the CPU renderer pays about 30 ms
  for that. On a 1280 × 720 canvas the roles swap (`--canvas 1280x720`): original
  50.4 ms, proxy 21.3 ms per frame in playback. A phone with Vulkan (the owner's)
  enlarges on the GPU, where it costs little; phones on the CPU renderer pay it.
- A 1920 × 1080 all-keyframe copy would keep the one-to-one copy on a 1080p canvas,
  but jumps cost twice as much: copies made with x264 (Baseline, every frame a
  keyframe, 7.5 and 10.9 Mbit/s) jumped in 33–36 ms (p95 61–64) at 720p and
  68–71 ms (p95 107) at 1080p through the proxy reader.

**Through the trial app** (`run-android-trial.ps1 -Serial emulator-5560
-SkipBuild -CoolDownSeconds 0 -Runs 2`: both videos, two frames ahead, with and
without proxies, interleaved, in one sitting; the first run warms the emulator up
and is left out here, as docs/android.md advises). Scrubbing p95, from request to
frame displayed, with the number of jumps over 150 ms in brackets, and the engine's
own time per jump (median):

| Video, frame size | Original | Proxy | Engine per jump, original / proxy |
|---|---|---|---|
| 1080p, preview area (1080 × 1475) | 1 148 ms (99/100) | **176 ms (36/100)** | 564 / 89 ms |
| 1080p, half (540 × 738) | 1 181 ms (96/100) | **115 ms (0/100)** | 603 / 57 ms |
| Vertical, preview area (1080 × 1485) | 1 031 ms (100/100) | **232 ms (57/100)** | 509 / 83 ms |
| Vertical, half (540 × 743) | 1 130 ms (96/100) | **114 ms (0/100)** | 537 / 53 ms |

- Proxies cut scrubbing's p95 by 4 to 10 times, and the engine's jump by 6 to 11.
  At half the preview area both videos pass the 150 ms limit on the emulator.
- At the preview area's size the emulator still misses, from what comes after the
  engine: moving a frame through its web view took 30 to 46 ms (median), and
  Tauri's cost reached 51 and 77 ms at p95, where the owner's phone moved frames
  ten times faster and added 12 to 15 ms (docs/android.md, "On a phone"). Whether
  a phone fits is for its own measurement.
- Playback failed on the emulator with and without proxies (9 to 17 frames per
  second; its WebGL draws on the PC's processor). At the preview area's size the
  proxy played slower (9.7 against 13.2 fps for the 1080p video, 9.2 against 12.7
  for the vertical one), at half faster (17.0 against 15.7, 17.4 against 11.2),
  as the CPU renderer's enlarging predicts (above).
- Option 6 was not needed to pass on the emulator, and its two parts would not
  help these numbers: the composer already keeps decoders open, and every frame
  of a proxy is a keyframe.

## Consequences

- Scrubbing on Android reads one keyframe per jump once a video's proxy is made;
  until then, the preview reads the original, as before.
- Making a proxy decodes the whole original once, in the background, and takes
  about 60 MB per minute of 720p30 (twice a predicted-frame proxy's size per frame).
- Phone proxies are softer than the original at full size; at the preview's size
  on a phone the difference is small.
- `proxies.rs` runs on Android too: the engine's proxy tests check the phone's
  format there and the computer's on the computer.
- The desktop app keeps `proxy_need_of` (the computer's rule); a mobile editor
  takes `ProxyFormat::for_this_platform()`, as the trial does.
- **To watch:** on the CPU renderer (phones without a usable Vulkan driver, and the
  emulator), playback from a 720p proxy on a 1080p canvas is slower than from the
  original, since the preview composes at 1920 × 1080 and enlarges the proxy
  ("Measurements"). If a phone shows it, compose the preview at the proxy's own
  scale when that still covers the preview (1280 × 720 for 1080 × 608 shown),
  and measure it before keeping it.

# 0074. A phone's GPU reads large videos, and proxies are no longer all keyframes

- Status: Accepted
- Date: 2026-12-23

## Context

With decision record 0073, the owner's project (22 videos in 4K, HEVC with 10 bits, HDR,
60 frames per second, about 4 minutes) no longer failed on their phone. Two complaints
were left:

- **The wait.** Everything was smooth once every proxy was made, but making them took far
  too long, and other editors on the same phone have no such wait.
- **The grain.** The preview showed something like grain on the videos.

Measured on that phone, with one of those videos:

- Reading a picture meant copying it from the decoder's memory and working on it on the
  processor: 37 pictures per second for a video that has 60, and 35 proxy frames per
  second. A jump took 123 ms to the keyframe before the moment, then 409 ms more to the
  exact frame.
- The grain is the proxy's compression. A keyframe on every frame (decision record 0046)
  at 0.3 bits per pixel leaves visible blocks: 32 to 38 dB beside the original.

## Decision

1. **The GPU reads the decoder's pictures where they are.** When pictures are asked
   smaller than the video (preview, thumbnails, proxies), the decoder shows them on an
   `ImageReader`'s window instead of giving their bytes. Each one is a `HardwareBuffer`,
   seen by OpenGL ES as an external texture, read as raw YUV (`GL_EXT_YUV_target`). A
   shader shrinks it, turns it upright and converts HDR to SDR with the maths of decision
   record 0072, and only the small result (about 1.4 MB) is copied back
   (`kadr-media/src/mediacodec/gpu_reading/`).
2. **The processor's path stays**, for a GPU without that extension and for one that
   fails: the reason is remembered and logged, and the video is read as before.
   `KADR_GPU_READING=off` forces it, to compare. The export and the blur analysis read
   whole pictures and never use the GPU's path.
3. **A phone's proxies have a keyframe every 8 frames**, at the same 0.3 bits per pixel.
4. **Nobody waits for proxies where the GPU reads the videos.** They are still made, in
   the background: jumps in them are quicker. The editor says *Preparing 42%*, and keeps
   the screen on for it, only where the preview is slower until then
   (`MediaBackend::preview_waits_for_proxies`).
5. **A finger that slides fast gets the keyframe before the moment first**, then the exact
   frame when no newer moment is wanted (`PreviewRenderer::render_quick_frame`). It is
   for videos without a proxy yet, and never for a clip with a tracked blur or a
   stabilisation, which belong to one exact frame.
6. In a video, going forward by more than a second is a jump (it was two).

## Measurements

The same 4K HDR video at 60 frames per second, on the owner's phone:

| | Processor | GPU |
|---|---|---|
| Pictures read in order, per second | 37 | 106 to 130 |
| Proxy frames made, per second | 35 | 101 to 115 |
| Jump to the keyframe before (median) | 123 ms | 41 ms |
| From there to the exact frame (median) | 409 ms | 85 to 95 ms |

The GPU's pictures differ from the processor's by 0.6 to 0.8 of 255 on average, 99 % of
the values by 4 at most.

Proxy settings, for 3 seconds of that video (brightness PSNR beside the original at 0, 1
and 2.5 s):

| Bits per pixel, keyframes | Size | PSNR | Jump in the proxy |
|---|---|---|---|
| 0.3, every frame (before) | 6.3 MB | 33.9 / 31.7 / 38.0 dB | |
| 0.6, every frame | 12.5 MB | 37.2 / 37.3 / 42.9 dB | |
| 1.0, every frame | 20.6 MB | 38.6 / 41.7 / 46.5 dB | |
| **0.3, every 8 frames** | 6.4 MB | 41.5 / 40.4 / 45.5 dB | about 15 ms |
| 0.2, every 8 frames | 4.4 MB | 37.8 / 38.7 / 44.6 dB | |

## Consequences

- Proxies made before are made again by themselves: a proxy's description says its
  keyframe spacing (`madeAs`). The computer's are unchanged.
- **The GPU's path runs on a real phone only.** The emulator's GPU lacks the extension:
  there, the tests cover the way back to the processor, and the comparison test
  (`the_gpu_gives_the_pictures_the_processor_does`) says that it was skipped.
- A recent phone's codecs answer over Android's binder threads, which an app has and a
  program started from `adb shell` has not: `system_messages` starts them wherever a
  codec starts.
- Android 17's software H.264 encoder, asked for "any layout" of YUV, says one layout and
  reads another. Android's own encoders are now told the layout
  (`input_color_format_for`); the phone's hardware encoder was right both ways.

# 0073. A phone reads large videos small, and few at once

- Status: Accepted; since decision record
  [0074](0074-a-phones-gpu-reads-large-videos.md), the GPU reads the pictures where it can,
  and *Preparing 42%* shows only where it cannot
- Date: 2026-12-23

## Context

The owner's first project on their phone with the redesigned editor (decision record
0147) held 22 videos in 4K, HEVC with 10 bits, HDR, at 60 frames per second, about 4
minutes in all. The app was very slow, and playback ended on a red notice with a raw
message in English: "could not decode … giving a sample to the decoder: ErrorUnknown".

What was found, on the phone and in the code:

- **One proxy of 22 had been made.** Until a video has its proxy (decision records 0046
  and 0146), the preview and the thumbnails read the original.
- **Each picture of an original was copied whole**, 25 MB for a 4K picture of 10 bits,
  then converted, to be shown a third of its size. At 60 frames per second a frame has
  16.7 ms.
- A jump copied every picture since the keyframe, to keep only the last.
- The decoder was given one sample per wait, so it worked on one picture at a time.
- Proxies were made in one line (decode, shrink, encode), and waited 60 ms after each
  frame while the preview was in use: fifteen minutes for a project of 15 000 frames.
  One that failed was not tried again.
- **Kadr kept three 4K decoders open while in the background.** A phone has few, and
  Android takes them back when another app needs them. `ErrorUnknown` is what a decoder
  answers once it was lost; its true error had left the phone's log.
- Nothing in the editor said that videos were being prepared.

## Decision

1. **Pictures are read small where small is enough.** A new method of `MediaBackend`,
   `open_video_source_for_preview`, says how many pixels the longer side needs. The
   preview asks for the size of the proxy, thumbnails for 960. MediaCodec's sources
   average each row straight from the decoder's memory, before the conversion from HDR,
   and never copy the whole picture. The default gives pictures at their own size: the
   computer is unchanged. **The export, the blur analysis and Claude's pictures never
   use it.** Blur regions are scaled to the picture shown, as they are on a proxy.
2. **Pictures passed on the way to a jump's target are not read.** Which frame is on
   screen is known only once the next one came, so those of the last two and a half
   frames are kept. If the one wanted was passed over (a video with uneven times), it is
   decoded once more.
3. **The decoder gets up to 8 samples ahead**, and works on several pictures at once.
4. **Proxies are encoded on a thread of their own**, while the next pictures are decoded
   and shrunk. They wait 10 ms per frame while the preview is in use, and one that fails
   is tried twice more, after half a second and three seconds.
5. **A decoder lost in the middle of a video is replaced**: closed, then started again at
   the same place after 50, 200 and 500 ms. A codec taken back by Android made the `ndk`
   crate panic when its memory was asked for; that is now an ordinary failure
   (`codec_memory`). A phone's decoder that has read a kind of video is never given up
   for Android's software one because it was once busy.
6. **Few decoders stay open.** Thumbnails use one file at a time and close it after a
   second; the preview closes its files after five seconds without a frame asked for,
   which covers an app sent to the background.
7. **The editor says what goes on.** The top bar shows *Preparing 42%* until every proxy
   is made, and the screen stays on meanwhile. A frame lost among others during playback
   says nothing; at the end of playback it is asked again, and a failure is told in plain
   words, without the file's path.

## Consequences

- The preview of an original is as sharp as its proxy's, no more. Exports are unchanged.
- A preview's pictures may be smaller than the media's description says: code that places
  something on them asks the picture its size.
- The preview's first frame after a pause of five seconds opens its file again.
- `crates/kadr-engine/examples/preview_frame_times.rs` measures the preview on a phone.
  **The gain has not been measured on the owner's phone yet**, and the emulator says
  nothing about it (docs/android.md, "Measurements").

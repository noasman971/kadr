# 0146. Several videos at once, and a project that opens at once

- Status: Accepted
- Date: 2026-12-22

## Context

The owner tried the mobile editor on their phone and reported two things about its
start: only one video could be chosen at a time, and the app was slow and jerky
when a project opened.

The second had four causes, found in the code:

1. The proxy maker made one proxy at a time, and each new video asked for
   **cancelled the one being made**. Opening a project of twenty videos asked for
   twenty proxies in a row: only the last one was made, and the others were
   decoded from their originals from then on.
2. The preview, the timeline's thumbnails and the proxy maker decoded originals at
   the same time, on a phone with few hardware decoders.
3. Each thumbnail decoded its **exact** frame: on a phone video, a jump to the
   keyframe before it and then up to a second of pictures, for a tile a few
   millimetres wide.
4. The home screen stayed, with a line of text, while files were copied: nothing
   told the app was working.

## Options considered

**Choosing files.** Android's photo picker, with several files and its numbers for
the order (`PickMultipleVisualMedia`), or a gallery of our own. A gallery needs
access to every photo and video of the phone, and a screen to maintain. The system's
needs no permission and is the one people know.

**Making proxies while the user edits.** Wait until nothing is played or scrubbed
(a project opened and played at once would never get its proxies), or go on more
slowly while the preview is in use.

**Thumbnails.** Fewer of them, or cheaper ones.

## Decision

- **The system's photo picker, several videos and photos at once**, for a new
  project and for *Add*. They go one after the other in the order they were tapped,
  as one undo step (`import_and_place_media_files`), and the first *video* gives a
  new project its format. A file that cannot be copied or read is left out, and the
  editor says how many were: one bad file never costs the twenty others.
- **The editor is shown as soon as the picker closes**, empty, with a line that
  fills up as the files are copied ("Import 5 / 21").
- **Proxies are made one after the other from a queue** (`ProxyQueue`), in timeline
  order; the video under the playhead goes first. The maker waits 60 ms after each
  frame while the preview was asked for a frame in the last 400 ms.
- **On a phone, a thumbnail read from an original is the keyframe before its
  moment** (`VideoFrameSource::quick_frame_near`): one picture decoded instead of
  up to thirty. From a proxy it stays exact. The thumbnail asked last is made
  first, and two files at most stay open for thumbnails on a phone.

## Consequences

- Until a video's proxy is ready, two neighbouring thumbnails can show the same
  picture when the timeline is zoomed in.
- A project's proxies take longer to make while it is played or scrubbed.
- On the computer, thumbnails stay exact (`quick_frame_near` is `frame_at` there).

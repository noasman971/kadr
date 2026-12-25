# 0160. Exports that copy the unchanged parts of the videos

- Status: Accepted
- Date: 2026-12-25

## Context

Most edits show long stretches of their videos as they are: a few cuts, a title, some
music. The export still decoded every picture, drew it and compressed it again. That is
nearly all of an export's time, and it loses a little quality each time.

A compressed video cannot be cut anywhere, though. A picture mostly describes what changed
since the ones before it, so a copy can only start at a picture that stands alone (one
every second or two), and copied and encoded pictures then have to share one track that
every player reads right.

## Options considered

### What is copied

1. **Only whole videos, cut at keyframes** (what "lossless" cutters do). Simple, but the
   cuts move by up to two seconds, and a single title stops everything.
2. **Every part that nothing changes, the rest being encoded** (*smart rendering*). The
   cuts stay where they are, the edit stays free.

### How both kinds of pictures share a track

1. **Two descriptions of the track** (two sample entries in the MP4). It is allowed, and
   badly supported: several players keep the first one and show the rest wrong.
2. **The settings inside the stream** (`avc3`, `hev1`). Apple's players refuse them.
3. **One description listing the settings of every stream**, each under numbers of its
   own, the pictures being given the new numbers. Ordinary files already hold several
   settings; it asks for the number to be changed in each picture's header, which is a few
   bits, but moves all those after them.

### When something fails

1. **An error**: the ordinary export would have worked.
2. **The ordinary export instead**, with a warning in the report.

### Who decides

1. **Always copy.** The files are as heavy as the videos: a phone's 1080p is about three
   times what Kadr's *Recommended* writes.
2. **A choice, off until it is turned on**, then remembered.

## Decision

The second option for what is copied, the third for the track, then the second twice.

- **`kadr-engine/src/export/copying/`** plans the export. A frame can be copied when it
  shows one video, at its own size, upright or turned as the video says, at its own speed,
  with nothing over it and no effect. The project's frame rate must be the video's within
  1 %. Copies shorter than a second are not worth starting the encoder again. A clip with
  a blur that is on is never copied, even on the frames where the blur is off: a hidden
  face must not depend on this plan being right.
- **`kadr-media/src/compressed_video/`** holds what the backends share, in Rust: finding
  where a copy may start and stop, reading the settings, giving them other numbers. A copy
  stops only where every picture decoded so far is shown before those that follow.
- A picture is copied only when it would look the same: H.264 or HEVC in an MP4 or MOV
  file, 8 bits, BT.709, progressive, square pixels. HDR videos are converted when they are
  read (decision 0072), so they are encoded.
- **The file takes the compression format of the videos copied**, the one that copies the
  most when there are both. The format chosen serves when nothing can be copied.
- **The numbers of the settings** are chosen to keep the pictures' data in place: first
  those written on as many bits as the picture's own, then those 8 bits longer or shorter.
  Seventeen videos with different settings fit in one file; with more, the export is made
  without copies.
- **A copy keeps H.264's recovery points**, the only notes of the file that a player needs
  to start in the middle, and the flag by which an HEVC keyframe tells the player to drop
  the pictures not shown yet is cleared: the ones before it are now another video's. A
  file made with copies can be copied again.
- **The encoder's bit rate** beside copies is at least the average one of the videos
  copied: the encoded parts must not look worse than what surrounds them.
- **The sound** is mixed and encoded as before, whole: volumes, fades and music change it
  nearly everywhere, and it is a small part of the time.
- **The interface** says before the export what will be copied, or the main reason why
  nothing will (`survey_copyable_parts`, `copy_estimate.rs`), and how heavy the file gets.
- Kadr's own exports are now written with *closed* groups of pictures: those of the
  software encoder could not be copied, their keyframes letting later pictures refer to
  earlier ones.

## Consequences

- What is copied is identical to the original, to the bit of each picture's data.
- The export takes about as long as the parts that are encoded, plus the sound, which is
  now most of the time when everything is copied. See
  [media-and-export.md](../media-and-export.md#copying-what-is-not-edited) for measures:
  the gain is far from what "nothing to encode" suggests, because the ordinary export
  already encodes on the graphics card.
- A video whose keyframes let pictures refer across them (HEVC's *CRA*, H.264's
  *recovery points*) can only be copied from a keyframe that does not. Some cameras never
  write one after the first: such a video is encoded, except from its beginning.
- The question "is this frame a video's picture as it is?" is put to the frame composer
  itself, with pictures that stand in for the videos (`unchanged_frames.rs`): a new effect
  the composer draws is taken into account without another word. One applied after it, by
  the renderer alone or by the encoder, would be lost where a video is copied.
- The files were read right by FFmpeg (in software, and with NVIDIA's and Windows'
  hardware decoders), Edge, with seeks, and Windows' own reader. They were not tried on an
  iPhone or in QuickTime.
- H.264 has the same flag as HEVC to drop pictures not shown yet, and it is left as it is:
  no encoder we know sets it, and most players ignore it.
- A disk that fills up during a copy still leads to a second try without copies: that file
  is usually smaller, and the warning gives the cause.

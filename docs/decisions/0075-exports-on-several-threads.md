# 0075. Exports on several threads

- Status: Accepted
- Date: 2026-12-24

## Context

The owner asked for exports as fast as possible (December 2026), with the same files.
An export did one thing at a time: the whole timeline's sound first, clip after clip,
then for each frame decoding, hiding the tracked regions, drawing, compressing. A frame
took the sum of these steps, and most of the computer waited. Besides:

- a decoder was closed with its clip: an edit cut into many pieces of one file opened it
  again at every cut, and decoded every frame since the last keyframe;
- a blur took longer than all the rest of its frame (23 ms for a face on a 1080p
  picture, 92 ms on a 4K one, on the desktop PC);
- a lone video that needs no drawing was still copied for the encoder, and a title that
  does not move was sent to the GPU again for every frame.

Exports must stay **identical**, frame for frame and sample for sample: the tests, and
the comparisons Kadr is measured with, rest on it.

## Options considered

1. **One thread per step**, a few frames apart. Simple to reason about (each step still
   sees the frames in order), but no faster than its slowest step.
2. **Several frames at once through every step.** Decoders and encoders read and write
   frames in order: only the steps in between can do it.
3. **Every loop shared among the cores** (rayon), one frame at a time. Tried for the
   blur: on a computer kept busy by other programs, 21 loops per frame that each wait
   for their slowest core took two to four times longer than one core alone, the trap
   of decision record [0131](0131-preview-playback-asks-frames-ahead.md).
4. **Drawing and compressing without leaving the GPU.** The largest gain possible, but
   another encoder path for each platform and vendor, and other files. Left for later.

## Decision

Option 1, with option 2 for what takes longest between the decoder and the encoder: the
blurs and the clips' sounds.

- **Three threads and their channels** (`export/video_pipeline.rs`). One prepares the
  frames (decoders, letters), the calling thread draws them and reports the progress,
  one compresses them. The channels hold four frames (two on a phone). When a step
  fails, or panics, its ends of the channels close and the others stop at their next
  frame; every thread has ended before the unfinished file is deleted.
- **Blurs on a few more threads, a frame each.** A prepared frame lists the regions
  still to hide; the drawing thread takes the frames in order all the same, since the
  channel carries where each will come from. `PreparedFrame::draw` hides what nobody hid:
  a face is never drawn by accident. A clip with a background fill, made from its
  picture, has its regions hidden at once.
- **One blur on one core, eight lines at a time** (`region_effects/box_blur.rs`). A box
  blur's running sum cannot be split along a line, but neighbouring lines can be computed
  together. Same sums, same order, same rounding: the bytes are the same, checked on
  hundreds of random pictures and regions against the old loop.
- **The clips' sounds made ahead by up to four threads** (two on a phone), and added in
  the order of the tracks, second by second, as the encoder takes them
  (`export/audio_mixer.rs`). The loudness measure takes several clips at once too. Whoever
  receives a sound can stop its decoding (`MediaBackend::stream_audio_segment_while`), so
  a cancellation does not wait for a long clip.
- **A clip longer than a minute is decoded on a thread of its own, a minute ahead of the
  mix** (on a computer), and waits there. In one of the four threads, waiting for the mix
  while the mix waits for another clip's sound would block the export for good. On a
  phone it is decoded whole: a decoder left waiting there is taken for one that stopped
  answering.
- **Decoders handed over** (`export/open_sources.rs`). A clip that is over gives its
  decoder to the next clip of its file. A computer also keeps idle the last one of a
  picture above 1080p and four smaller ones, while a clip still to come shows their file;
  a phone, short of decoders, keeps none. Two clips shown together never share one. A file
  written again gets a new decoder, and so does a clip that starts at the beginning of its
  file: a new decoder needs no jump there, and in some files (MPEG-TS, MPEG-PS) a jump
  lands after the moment asked for. The preview closes its idle files two seconds after
  the last frame asked, and at once when the project no longer shows them: the user may
  want to move or delete them.
- **Two frames on the GPU at once** (`FrameRenderer::start_frame`,
  `gpu/read_back.rs`). Each frame is read from buffers of its own, so the drawing thread
  sends the pictures of the next one while the GPU draws this one, instead of waiting for
  it. A frame the GPU drops, because the system takes it away, is drawn again in its
  place.
- **Nothing copied that does not change.** A picture that needs no drawing goes to the
  encoder as the decoder gave it, without a copy; one that is the same as on the frame
  before (a title, a still image) stays on the GPU.
- **One device for the renderers alive together** (`gpu/device.rs`), with its programs:
  an export started while the preview is open opens nothing. It closes with the last
  renderer, on the thread that used it, never when the program ends: closing it then
  crashed programs. Only the driver stays loaded. OpenGL lets one thread at a time work:
  its devices are not shared.
- **The graphics card searched through one interface at a time**: Vulkan, Metal, DirectX
  12, and all of them with OpenGL only if none has a card. The result is the card found
  before; the search of every interface was most of a renderer's start.

## Consequences

- Measured on the owner's desktop PC (Core i5-12400, six cores; RTX 4060, NVENC)
  **while other programs kept it busy**: the times are long and move a lot, so the
  programs of before and after ran in turn, and the ratio is what counts. Whole exports:

  | Edit | Before (best) | After (best) | Median ratio (lowest to highest) |
  |---|---|---|---|
  | 1080p video alone, 60 s | 48.6 s | 20.2 s | 2.0 (1.8 to 4.3) |
  | 4K H.264 drawn at 1080p, 10 s | 60.4 s | 30.0 s | 2.0 (1.7 to 3.0) |
  | 4K HEVC in 10 bits drawn at 1080p, 5 s | 56.0 s | 15.8 s | 3.8 (3.6 to 5.7) |
  | 4K alone on a 4K canvas, 6 s | 23.3 s | 22.8 s | 1.9 (1.0 to 2.4) |
  | Titles on a video, 10 s | 13.0 s | 4.5 s | 2.9 (2.0 to 25) |
  | Four videos together, 8 s | 16.0 s | 7.5 s | 2.0 (2.0 to 3.0) |
  | Transitions, 8 s | 33.4 s | 10.2 s | 3.3 (3.1 to 3.6) |
  | Gaussian blur on a 1080p video, 10 s | 22.1 s | 8.5 s | 1.9 (1.3 to 4.1) |
  | Gaussian blur on a 4K video, 6 s | 54.3 s | 14.6 s | 3.0 (3.0 to 5.4) |
  | A speed curve and reversed clips, 15 s | 11.5 s | 6.9 s | 1.7 (1.7 to 2.3) |
  | Many short sounds, 30 s | 187 s | 45.9 s | 6.9 (3.3 to 9.1) |
  | 100 cuts in one video, 20 s | 422 s | 12.8 s | 12.9 (12.3 to 32.9) |

  The last two ran while the computer was at its busiest, where many short steps suffer
  most. Measured again with the final program, the 100 cuts gave 5.4 (4.8 to 6.7) and the
  many sounds 6.7 (4.8 to 11.4); on a calmer computer, the first change alone had made the
  cuts 2.5 times faster, and the third the sounds 3.1 times.
- What each part brings, measured apart (medians too): decoders handed over, 2.5 on 100
  cuts and 2.0 on 300; the three threads alone, 1.2 on a lone video, on a 4K one and on
  four videos, but 0.8 on transitions, where no gain could be shown; sounds made ahead,
  3.1 on an edit of many sounds and nothing on a single long one;
  the blur of one picture, 23.2 to 6.4 ms at 1080p and 92 to 30 ms at 4K on one core
  (`cargo bench -p kadr-render --bench hide_regions`), 2.3 on whole exports; the shared
  device, 0.03 ms instead of a second or more for a renderer opened beside another, and
  0.2 to 0.4 s for the first one; nothing copied twice, 1.4 with titles; two frames on the
  GPU, 2.1 with four videos (1.6 to 2.2) and 1.25 for a 4K video, nothing with titles.
- **The files are the same, byte for byte, wherever a decoder jumps to the frame asked
  for**: 18 edits (cuts, titles, blurs, transitions, speeds, a reversed clip, 4K, sounds)
  exported by both programs with the software encoder give the same pictures, the same
  samples and the same file. So do the preview's pictures, on the GPU and on the CPU, and
  they are the same whether its files stay open or are opened anew for each picture.
- **In files whose jumps land late** (MPEG-TS, MPEG-PS), a cut in the middle of the file
  may show another picture than before, and a right one: the decoder handed over goes on
  from the clip before, where the one opened again had jumped past the moment asked for.
  In an edit of 15 pieces of a `.ts` file, 171 of the 294 pictures were wrong before, 87
  are now, and none that was right has become wrong. What is shown there depends on the
  clip before until jumps themselves are exact, which is the work of the package that
  makes reading faster.
- An export takes up to 7 % more memory, and less with long sounds (peak working set, one
  run each):

  | Edit | Before | After |
  |---|---|---|
  | 1080p video alone | 557 MB | 584 MB |
  | 4K alone on a 4K canvas | 1,348 MB | 1,441 MB |
  | Six 1080p files, one after the other | 539 MB | 569 MB |
  | Three 4K files, one after the other | 920 MB | 965 MB |
  | Four sounds of ten minutes together | 568 MB | 422 MB |
- NVIDIA's drivers crashed the GPU tests of the desktop PC now and then when a renderer
  opened as another closed, before these changes too. Keeping the driver loaded ended it:
  26 runs in a row, and 40 short exports, end well.
- A sound file that cannot be decoded is reported as the export starts: the start of
  every clip's sound is read by a thread that has nothing better to do. Damage further in
  a file is reported once the clip's sound is made, where the whole sound used to be made
  before the first frame. A file that is not there is reported at once, as before.
- A cancellation waits for the frame each thread works on, and for the second of sound
  each one decodes. One step of a clip's sound processing (a speed curve, an effect) goes
  to its end, which only shows on a clip of many minutes. No time is given here: the
  computer was so busy that both programs took from 1 to 50 s to end, most of it waiting
  for the processor. Counted in processor time, ending an export with a 40-minute sound
  took 1.1 s in the middle of six runs, against 2.9 s for the program of before. In the
  first moments a cancellation also waits for the GPU and the encoder being opened, which
  cannot be interrupted and used to come after the sound.
- An export uses more of the computer while it lasts, and a few more frames of memory
  (12 MB for each 4K one).
- The preview keeps its one thread (decision record 0131) and gains the faster blur.

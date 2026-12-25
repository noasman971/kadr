# Media and export

How Kadr reads media files, keeps sound and pictures in sync, and writes the final
video. Code: `kadr-media`, `kadr-render`, `kadr-engine`.

## The backend traits

The engine never calls FFmpeg directly. It uses a `MediaBackend`:

| Method | Returns |
|---|---|
| `probe(path)` | A `MediaAssetDescription`: kind, duration, picture size, frame rate, sound format |
| `open_video_source(path)` | A `VideoFrameSource`: `frame_at(source_time)` gives the exact picture on screen at that time |
| `open_video_source_for_preview(path, …)` | The same frames, for the preview and thumbnails alone: pictures larger than Full HD made smaller, quick steps back |
| `decode_audio_segment(request)` | An `AudioBuffer`: a range of sound, at a speed, stereo, at the exact requested length |
| `create_export_sink(settings)` | An `ExportSink`: write video frames and sound in order, then `finish()` |
| `create_sound_export_sink(settings)` | A `SoundExportSink`: the sound alone, in order, then `finish()` (M4A, WAV, MP3) |
| `export_capabilities()` | What can be written here: the encoders of each video codec that start, the sound formats (measured once) |
| `describe_video_stream(path)` | A `VideoStreamDetails`: codec, bits per sample, colour subsampling, bit rate (to judge decoding cost) |
| `make_video_proxy(settings, on_progress)` | Writes a proxy of a video's pictures (below), stoppable from `on_progress` |
| `open_video_proxy(path)` | Like `open_video_source`, decoding for quick jumps (a proxy's slices in parallel) |

The desktop implementation is `FfmpegBackend`; Android's is `MediaCodecBackend`
([android.md](android.md)).

Internally, pictures are `VideoFrame`s — YUV 4:2:0 planes as videos store them, or
RGBA for transparent images (see [rendering.md](rendering.md)) — and sound is
interleaved stereo 32-bit float (`AudioBuffer`), whatever the source file uses.

## Frame-accurate pictures

Compressed video can only be entered at keyframes. To show the frame at time *t*:

1. If *t* is behind the current frame or too far ahead, jump to the keyframe before *t*
   and flush the decoder. Too far is more than 2 s for an export. For the preview it is
   the longest distance seen between two keyframes of the file (at least half a second):
   further, there is a keyframe on the way, and jumping to it decodes less. In a proxy,
   whose keyframes are 5 frames apart, it is 200 ms.
2. Decode forward. The source keeps **one frame ahead**: the current frame is right
   as long as the next one has not started.
3. Convert only the frame actually shown (once, then shared through `Arc`): 8-bit
   YUV 4:2:0 is copied as is, other layouts are converted, and HDR videos become
   SDR (below).

Requests in increasing order (export, playback) never jump. Still images decode once.

A jump that lands after *t* is made again from earlier: FFmpeg goes by the time frames
are decoded at, so just before a keyframe it lands on that keyframe, and MPEG-TS files do
not jump to keyframes at all. AVI files refuse to jump before their first keyframe: they
are then read from it. Frames that come without a time (the last ones of AVI and MPEG-PS
files) follow the one before them.

What the FFmpeg backend does for speed, without changing any frame or sample (decision
record [0078](decisions/0078-reading-and-writing-files-faster.md)):

- **A file opened again is not examined again.** Opening a file decodes the first frames
  of its streams; what was found about MP4 and MOV streams is kept (`known_files.rs`), and
  the next opening only reads the header. No file is kept open.
- **Stepping back** in the preview jumps once, then keeps the frames decoded on the way,
  192 MB of them at most for all the videos open (`passed_frames.rs`): the next steps back
  need no jump. They are let go at the next jump, or once the preview plays on past where
  it was. The memory is the decoder's, given back when the video is closed. A source told
  that nobody steps back in it (`expect_no_step_back`: thumbnails, reversed clips) keeps
  none.
- **`quick_frame_near`** decodes the keyframe before *t* alone. Exports, analyses and the
  computer's thumbnails never ask for it.
- **Large pictures are made smaller first** for the preview: a 4K picture is averaged down
  to its proxy's size, then converted. The preview of a 4K video without its proxy yet is
  as sharp as with it. With proxies turned off, it is read whole.

## HDR videos

Phones film in HDR: 10 bits, BT.2020 colours, and an HLG or PQ curve instead of an
ordinary screen's gamma. Read as BT.709, such a video looks pale and flat. The media
backend converts it to SDR right after decoding (decision record
[0072](decisions/0072-hdr-videos-become-sdr-at-the-decoder.md)): **every video picture
above `kadr-media` is BT.709, limited range, 8 bits when its source is HDR or
BT.2020**, and nothing else in Kadr knows HDR exists.

- **Which videos**: those tagged HLG or PQ, or with BT.2020 colours or matrix. The
  others take the same path as before, to the byte.
- **How** (`kadr-media/src/dynamic_range/`, plain Rust, both backends): the signal
  becomes light, in *reference whites* (1.0 = 203 cd/m², the white of a page); BT.2020
  light becomes BT.709 light; light above half the reference white is compressed so
  that 1000 cd/m² is white; then an ordinary screen's signal. Middle greys and faces
  keep the light the file asks for.
- **FFmpeg**: `yuv420p10le` pictures are read from their 16-bit planes, other layouts
  go through swscale to `yuv420p10le` first.
- **MediaCodec**: the decoder is asked for 10 bits (P010), and for 8 when it refuses;
  the colours are those its output format announces, or else the track's. A video the
  phone's decoder gives no picture of is read with Android's software decoder. The phone's
  log has a line for each video opened ([android.md](android.md), "Colours, and the log
  line of each video").
- **Proxies** are shrunk with their 10 bits, then converted: they are ordinary
  BT.709 videos.
- Nothing special is done for still pictures (HDR photos).

## Sound at the right place and length

For each clip with sound, the engine asks for its source range at its speed and at
**exactly** the clip's length in samples. The FFmpeg backend runs one filter graph:

```text
decoder → atrim (range) → asetpts (restart at 0) → atempo (speed, pitch kept)
        → aresample (project rate) → aformat (float, stereo) → padded / cut to length
```

Decoding starts 500 ms before the range (`DECODING_MARGIN_BEFORE_RANGE`), and `atrim`
leaves that out: an AAC decoder gives nothing for the first frame after a jump and an
MP3 decoder a damaged one, and `asetpts` would close the gap, bringing the sound early.
A gap of more than 10 ms in the file's own sound gets silence for the same reason; less
is left alone, because containers round their times and phones' clocks are irregular.

Once the first packet of sound has come, FFmpeg's demuxer passes over the packets of the
other streams without reading them (`stream_choice.rs`), and the filters start no thread
(`sound_filters.rs`): FFmpeg otherwise starts one per processor for each range read.

Clip positions in samples are computed with the same rounding for every clip, so
clips placed end to end leave no gap. Volumes (constant or keyframed) are applied
while mixing.

Measured precision: beeps stay within 1–2 ms at normal speed; `atempo` moves them by
up to about 15 ms when the speed changes, **without drifting**. Both are well under
one frame (33 ms at 30 fps).

### Sound effects and speeds that let the pitch follow (phase 8p)

A clip's sound before its volume is described by one recipe
(`kadr-engine/src/clip_sound.rs`), which the export's mixer, the preview's
`TimelineSoundMixer` and the loudness measure all use (decision records 0110 and
0111):

```text
backend: the clip's range at its speed, pitch kept   (one speed, keeps_pitch: true)
      or the clip's range at normal speed            (otherwise)
   → reversed, stretched along a speed curve, or
     resample_to_length (the clip's length, pitch following the speed)
   → pitch shift → equaliser → echo → reverb          (enabled effects only)
   → volume and fades (clip_gain)
```

Everything after the backend is plain Rust (`kadr-media/src/sound_processing/`:
windowed-sinc resampling, WSOLA, RBJ biquads, a delay line, Freeverb), the same
on every platform; the MediaCodec backend uses the same resampler and WSOLA to
decode at a speed. A clip that goes through any of it is made whole, from its
start (an echo needs the sound before it), and the preview keeps it by recipe.
The effects stop at the clip's end. Tests: `sound_effects_export.rs` checks
exported files (a tone's echo, the telephone's cut lows, a tape speed-up's
higher pitch), and `timeline_sound.rs` that the preview mixes what the export
writes.

### Clips played backwards or along a speed curve (phase 8q)

The same recipe (`clip_sound_recipe`) says what to ask the backend and how to
retime what it decodes, before the effects:

| Clip | Asked of the backend | Then |
|---|---|---|
| Forwards, one speed, pitch kept | its range at its speed (above) | nothing |
| One speed, pitch following it | its range at **normal** speed | reversed if backwards, then resampled to the clip's length |
| Backwards, one speed, pitch kept | its range at its speed | the samples reversed |
| Along a speed curve | its range at **normal** speed | reversed if backwards, then stretched along the curve, keeping the pitch whatever `keeps_pitch` says |
| Backwards without sound | nothing | silence |

The stretch is the WSOLA of `kadr_media::sound_processing::time_stretch` (shared by both platforms;
Android uses it for constant speeds too): `stretch_stereo_along` takes, for each
output sample, the input position the curve's exact integral gives, and keeps the
pitch (decision record 0115). Each piece of sound is centred where the integral
puts the middle of its place: placed by its start, a piece's content played late by
`d × (1 − 1/speed)` at `d` into it, and beeps came up to 20 ms late at 2× to 3×.
Centred, they land within about 11 ms (the tests allow 20 ms, as for `atempo`).

Pictures of a reversed clip come through `ReversedFrameSource` (decision record
0116): windows of frames read forwards with one seek, kept within a 384 MB budget and
handed out backwards, around the original file or a proxy, with FFmpeg or MediaCodec.

## Export, step by step

```mermaid
flowchart LR
    project[Project] --> mixer[Sound threads: make the clips' sounds ahead]
    project --> composer[Preparing thread: for each frame, clips under the playhead]
    composer --> sources[Video sources, handed from clip to clip]
    sources --> blur[Blur threads: hide the tracked regions, several frames at once]
    blur --> compositor[Calling thread: renderer, GPU or CPU: fit, move, scale, rotate, crop, opacity]
    compositor --> sink[Encoding thread, MP4 sink: YUV planes, H.264]
    mixer --> sink2[AAC, mixed and written alongside each frame]
    sink --> file[file.mp4.exporting → file.mp4]
    sink2 --> file
```

- The number of frames covers the whole timeline (a partial last frame counts).
- The steps go on at the same time, each on its own thread, a few frames apart
  (`export/video_pipeline.rs`, decision record
  [0075](decisions/0075-exports-on-several-threads.md)). The encoder still gets the
  same calls in the same order: the file does not depend on the threads.
- A clip that ends hands its decoder over to the next clip of the same file
  (`export/open_sources.rs`): an edit cut into many pieces does not open its file, nor
  decode from a keyframe, at each cut. A computer keeps a few decoders open while a clip
  still to come shows their file, one of them at most above 1080p; a phone keeps none.
  A clip that starts at the beginning of its file, or plays backwards, gets a new one.
- Sound is written alongside each frame so the two streams advance together. The
  clips' sounds are made ahead by a few threads and added in the order of the tracks
  (`export/audio_mixer.rs`), so the sums are the same to the bit whatever the threads
  do. Each clip's sound is decoded in one go, from its start: an AAC file read in parts
  does not give exactly the same samples. It goes to the mix a second at a time, and on
  a computer the decoding of a clip longer than a minute waits once it is a minute ahead.
- The file is written as `<name>.exporting` and renamed only on success: a cancelled
  or failed export never leaves a broken file nor replaces a good one.
- Progress is reported after each frame, on the thread that asked for the export;
  every thread checks the cancellation before each frame, and all of them have ended
  before the unfinished file is deleted. A clip's sound stops being decoded at the next
  second of it; only a step of its processing (a speed curve, a sound effect) goes to
  its end.
- A file that is not there stops the export before its first frame. One that cannot be
  decoded is reported as the export starts too, or once its clip's sound is made if it is
  damaged further than the clip's start.
- The report's warnings list what was not rendered as asked:
  - a tracked blur without any region;
  - a tracked blur on a clip showing frames it never analysed (a transition set
    or made longer beside it afterwards, or the clip made longer), with where they
    are on the timeline: the blur holds its first or last box there, with the wider
    margin of a lost frame ([tracking-and-blur.md](tracking-and-blur.md));
  - colour adjustments beyond the four a layer takes;
  - a colour LUT whose file cannot be read (the clip is drawn without its look);
  - a second LUT on a clip;
  - a stabilised clip with frames outside the analysed part of its file (drawn
    unsteadied, with the enlargement only), or frames only partly steadied
    ([stabilization.md](stabilization.md)).
- A stabilised clip's frames are decoded at the time of its camera path's samples,
  not at the time the timeline maps to (decision 0053).

### Copying what is not edited

With `ExportRequest::copies_unchanged_parts`, the parts of the videos nothing changes are
copied into the file, still compressed, and only the rest is encoded (decision record
[0160](decisions/0160-copying-what-is-not-edited.md)).

```mermaid
flowchart LR
    timeline[Each frame of the timeline] --> question{"A video's picture, as it is?<br/>unchanged_frames.rs"}
    question -- no --> encoded[Encoded, as above]
    question -- yes --> plan["What a copy can start and stop at<br/>plan.rs, copyable_stretch.rs"]
    plan -- the pictures around a cut --> encoded
    plan -- the others, a second at least --> copied["Copied, their settings renumbered<br/>joined_streams.rs"]
    encoded --> file[One video track, one description]
    copied --> file
```

- **A frame can be copied** when it shows one video and nothing else, at the size of the
  export and its own speed, and the export has the video's frame rate within 1 %. The
  question is put to the frame composer itself, with pictures that stand in for the videos:
  what it would draw over or on the picture counts, whatever it is. A clip with a blur that
  is on is never copied.
- **A video can be copied** when it is H.264 or HEVC in an MP4 or MOV file, in 8 bits and
  BT.709, progressive, with square pixels. The others are converted when they are read (HDR
  among them), so they are encoded.
- **A copy starts** at a picture that stands alone, up to a second or two after the cut,
  and **stops** where every picture decoded so far is shown before those that follow. What
  is left around the cuts is encoded, at the bit rate of the videos at least.
- **The file** is H.264 or HEVC as the videos copied are; when a project has both, the
  format that copies the most. Its track lists the settings of every stream, each under a
  number of its own, and the headers of the copied pictures are given the new numbers.
- **The sound** is mixed and encoded whole, as in any export.
- **When a copy fails**, the whole export is made again without copies, and the report says
  so in a warning.
- `survey_copyable_parts` says without writing anything what would be copied and why the
  rest would not: the apps show it before the export.

Measured on the desktop PC (6 cores, RTX 4060, ordinary exports encoded by NVENC) while a
build kept part of the processor busy, the two ways in turn; times are the engine's, from
the start of the plan to the finished file:

| Project | Encoded | Copied | Gain | File |
|---|---|---|---|---|
| A whole 1080p video, 60 s | 7.9 s | 1.7 s | 4.5 times | 49 MB → 157 MB |
| A whole 4K video, 20 s | 9.3 s | 1.7 s | 5.5 times (one run) | 64 MB → 154 MB |
| Five clips of the first one, a title, a colour change: 76 % copied | 7.1 s | 5.1 s | 1.4 times | 46 MB → 149 MB |

What is left when everything is copied is nearly all the sound's encoding. In an edited
project, the graphics card has to be opened all the same and the encoder starts again for
each stretch. Planning takes 0.1 s for a minute, 1.5 s for half an hour cut into 300 clips.

## Export formats

Every export goes through `kadr_engine::export_file` with a `FileExport`, checked
first by `check_file_export` (the app and Claude's tool refuse bad settings before
anything starts), and written as `<name>.exporting` then renamed:

| `FileExport` | What | Written by |
|---|---|---|
| `Video` | MP4: H.264 (default) or HEVC, AAC 192 kbit/s | the backend's `ExportSink` |
| `AnimatedGif` | GIF of the timeline or a range: shorter side 240, 320 or 480 px (64–480), 10, 15, 20 or 25 fps (1–50), 60 s at most, no sound | Rust (`gif`, `color_quant`), every platform (decision 0101) |
| `Sound` | The sound alone: M4A (AAC 192 kbit/s), WAV (16-bit PCM), MP3 (256 kbit/s, only with libmp3lame) | the backend's `SoundExportSink`; WAV in Rust (decision 0102) |
| `StillPicture` | The frame at a time, at the export size: PNG, or JPEG quality 92 | the `image` crate (decision 0102) |

A GIF has one palette of 255 colours learnt by NeuQuant from 16 frames spread
over the range, ordered (Bayer 8 × 8) dithering, and each frame writes only the
rectangle that changed, its unchanged pixels transparent; delays are counted in
hundredths of a second from the start, so they never drift. The sound alone is
mixed and written in one-second pieces; a timeline with no audible sound is
refused (`ExportError::NoSound`).

## Encoders

`VideoEncoderPreference::HardwareFirst` tries the hardware encoders of the codec,
then the software ones; `SoftwareOnly` only the software ones (the same file on
every machine, used by tests). An encoder whose hardware is missing just fails to
open, silently.

| Codec | Hardware (FFmpeg) | Software (FFmpeg) | Android |
|---|---|---|---|
| H.264 | `h264_nvenc`, `h264_qsv`, `h264_amf`, `h264_videotoolbox` | `libx264`, then `libopenh264` | the preferred `video/avc` encoder, then `c2.android.avc.encoder` |
| HEVC | `hevc_nvenc`, `hevc_qsv`, `hevc_amf`, `hevc_videotoolbox` | `libx265` | the preferred `video/hevc` encoder, then `c2.android.hevc.encoder` (Android 10+) |

Which of them start is measured once per program, by starting each on a
1280 × 720 picture (`ExportCapabilities`, decision 0100): the export refuses a codec
nothing writes here, with the reason ("HEVC is not available here: no hardware HEVC
encoder works, and this FFmpeg build has no libx265"). HEVC is tagged `hvc1`, which
Apple's players need.

Quality (`VideoQuality`), the same bit rates on every backend:

| Level | Hardware, MediaCodec | libx264 | libx265 |
|---|---|---|---|
| `Smaller` | 0.05 bit per pixel and frame (≈3 Mbit/s for 1080p30) | CRF 26 | CRF 31 |
| `Recommended` | 0.1 (≈6 Mbit/s) | CRF 20 | CRF 25 |
| `Higher` | 0.2 (≈12 Mbit/s) | CRF 17 | CRF 22 |
| `CustomBitRate` | that rate (0.1–200 Mbit/s), peaks up to 1.5× over 2 s | same | same |

HEVC spends 0.6 of H.264's bits; named levels never go below 0.5 Mbit/s.
`EncodingSpeed::Fast` (the app's and Claude's "draft") uses the fastest presets
(x264 `veryfast`, x265 `ultrafast` instead of `superfast`) and adds 3 to the CRF.
x265 is slow even at `superfast` (137 s for 10 s of 1080p on the desktop PC,
against 4 s for x264 `medium`): hardware HEVC comes first.

Keyframes every 2 s; `+faststart` so the file plays while downloading.

## Proxies

Heavy videos (4K, HEVC 10-bit at 1080p60…) get a *proxy*: a copy of their pictures
that is quick to decode and to jump in, which the preview and thumbnails show instead
(decision record [0055](decisions/0055-automatic-proxies-for-heavy-videos.md)). The
export never reads it.

- **The rule** (`kadr_engine::proxies::proxy_need_of`): a proxy when the picture is
  larger than 1920 × 1080 (either way round), or when the estimated decoding work is
  more than 1080p H.264 at 60 fps (HEVC, VP9 and AV1 count twice, pictures other than
  8-bit 4:2:0 twice again), or above 100 Mbit/s. Never for a video whose pictures
  may be transparent (`VideoStreamDetails::has_transparency`: an alpha channel, as
  in ProRes 4444 or PNG videos, or a palette): its H.264 proxy would be opaque and
  cover the tracks under it, so `ProxyCache::make_proxy` and the FFmpeg backend
  refuse to make one.
- **The format** (`ffmpeg/video_proxy.rs`):
  - pictures shrunk to fit inside 1920 × 1080 (1080 × 1920 upright), even sides,
    swscale bicubic;
  - H.264 by libx264: `veryfast`, `fastdecode` (no CABAC, no deblocking), CRF 23, no
    B-frames, a keyframe at least every 5 frames, 4 slices per frame;
  - every source frame at its own time: the times are read exactly as
    `video_source.rs` reads them, so `frame_at(t)` shows the same frame in both files,
    variable frame rates included;
  - tagged with the colour matrix and range the source is read in (an untagged
    picture smaller than HD would otherwise be read as BT.601);
  - RGB sources (screen recordings, PNG or QuickTime Animation videos), which are
    read as RGBA with no matrix, are shrunk as RGBA and converted to BT.709 by
    `YuvPicture::from_rgba`, the export's own conversion, then tagged BT.709:
    swscale alone converts RGB with BT.601 coefficients, and the preview's colours
    drifted from the export's (pure green showed as about (0, 216, 0));
  - HDR and BT.2020 sources are shrunk with 10 bits, converted to SDR (see "HDR
    videos"), then tagged BT.709;
  - no sound: sound always comes from the original;
  - made by three threads, one decoding, one shrinking and converting, one encoding, with
    short queues between them: the file is the same to the byte as with one.
- **The cache** (`kadr_engine::proxies::ProxyCache`): `<key>.mp4` and `<key>.json` in
  a folder outside every project. The key hashes the proxy format's version and the
  source's canonical path, length and modification time; the `.json` repeats them and
  is checked before use. A proxy is written as `<key>.<process>.making`, checked
  (probe, size), then renamed. `trim_to_size` drops the least recently used.
- **Reading** (`ReadyProxies`): the preview's frame composer and the thumbnail maker
  look up each original there; a proxy that cannot be read is dropped and the original
  read instead. Tracked blur regions, stored in the original's pixels, are scaled to
  the proxy's (area, radius, blocks, softness).

## How it is tested

- `kadr-media/tests/ffmpeg_round_trip.rs` writes synthetic videos whose frames show
  their **frame number as a barcode** and whose sound **beeps** every second, then
  checks probing, every frame read back in and out of order, sound ranges and speeds.
- `kadr-media/tests/reading_paths.rs` asks for the same frames in order, by drags of
  every length, by steps back and by jumps, from an original, for the preview and from a
  proxy; `known_files.rs` opens files again (MP4, MOV, MKV, MPEG-TS, fragmented MP4) and
  one replaced by another. The example `reading_speed` measures all of these and prints a
  fingerprint of what it read, to compare two versions.
- `kadr-media/tests/video_proxy.rs` writes a 4K barcode video with FFmpeg, makes its
  proxy and checks every frame time in and out of order, NTSC rates, colour tags,
  stopping, refused sizes, and transparent PNG videos (described so, no proxy). `kadr-engine/tests/proxies.rs` checks that the preview
  shows the same frames from a proxy, that blurs land in the same place, that the
  export is byte for byte the same with a proxy in the cache, and that a source
  written again gets no old proxy.
- `kadr-media/tests/hdr_videos.rs` reads two tiny HEVC videos of flat patches, one
  HLG and one PQ (`tests/fixtures/`), and compares each patch, and its proxy's, with
  colours worked out outside Kadr. `kadr-engine/tests/hdr_export.rs` does the same
  for the preview and an export, with the platform's backend.
- `kadr-media/tests/ffmpeg_export_formats.rs` writes H.264 and HEVC at every quality
  level and custom bit rates (file sizes within bounds), and the sound alone in every
  format this FFmpeg has (beeps in place). `kadr-engine/tests/export_formats.rs`
  exports GIFs (frame count, delays, size, range, loop), the sound alone, PNG and
  JPEG pictures (the exact frame read back from its barcode) and HEVC, and checks the
  refusals. On Android, `mediacodec_round_trip.rs` writes HEVC and reads every frame
  back, and writes M4A and WAV.
- `kadr-engine/tests/export_sync.rs` is the phase 2 acceptance test: three cuts of one
  video, one at 1.5×, plus a music track. Every exported frame must come from the exact
  expected source frame, every beep must be within 20 ms, the music must be present at
  the right volume. Cancellation and empty projects are tested too.

## Performance in phase 2 (CPU, before phase 3a)

Kept for history; current numbers are in [rendering.md](rendering.md).

Measured on the owner's laptop (Intel Core Ultra 9 185H, Intel Arc), per 1080p frame:

| Step | Time |
|---|---|
| Decoding (H.264, multi-threaded) | ≈1 ms |
| YUV → RGBA conversion (swscale, one core) | ≈6 ms |
| Compositing, picture already at canvas size | ≈5 ms |
| Compositing, picture scaled | up to ≈25 ms |
| RGBA → YUV conversion (swscale, one core) | ≈7 ms |
| H.264 encoding with Quick Sync | ≈1 ms |

A 20 s 1080p export took between 16 s and 41 s depending on the laptop's power state
(1.2× to 0.5× real time). The colour conversions and the compositing dominate: phase 3
moves them to the GPU and adds `criterion` benchmarks.

## Known limits

- Text clips and effects are not drawn yet (phase 3).
- Phone videos with a rotation flag are not rotated yet.
- Large downscales (4K into 1080p) use plain bilinear sampling (aliasing possible) until
  the GPU renderer.
- An export holds the sounds made and not written yet (23 MB per minute): up to five
  minutes of them on a computer and one on a phone, and at least what each clip needs in
  the next minute. A clip longer than a minute counts for a minute, on a computer. Its
  whole sound is held when it is processed after its decoding (backwards, a speed curve,
  a pitch following the speed, sound effects), and always on a phone.

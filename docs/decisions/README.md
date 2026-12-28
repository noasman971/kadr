# Architecture decision records

Each important technical decision gets a short, numbered record. Records are never
rewritten: if a decision changes, a new record supersedes the old one.

| # | Decision | Status |
|---|---|---|
| [0001](0001-cargo-workspace-of-small-crates.md) | A Cargo workspace of small crates, interfaces only talk to the engine | Accepted |
| [0002](0002-gpl-3-license.md) | GPL-3.0-or-later license | Accepted |
| [0003](0003-face-blur-by-classic-tracking.md) | Face blur by classic region tracking, without AI | Accepted |
| [0004](0004-claude-through-local-mcp-only.md) | Claude only through a local MCP server, no Claude API | Accepted |
| [0005](0005-ffmpeg-through-ffmpeg-next.md) | FFmpeg through `ffmpeg-next`, behind backend traits | Accepted |
| [0006](0006-gpu-rendering-yuv-end-to-end.md) | GPU rendering with `wgpu`, YUV from end to end, CPU as reference | Accepted |
| [0007](0007-scale-from-point-tracking.md) | The tracked region's size comes from point tracking (Median Flow) | Accepted |
| [0008](0008-anchor-tracking-to-the-selection.md) | A slow-learning filter, anchored to the selection's appearance | Accepted |
| [0010](0010-mcp-server-with-rmcp.md) | The MCP server is built on `rmcp`, with tools defined in `kadr-tools` | Accepted |
| [0011](0011-allowed-folders-as-server-arguments.md) | In file mode, the allowed folders are arguments of the server | Accepted |
| [0012](0012-file-mode-saves-every-change.md) | File mode saves the project after every change | Accepted |
| [0020](0020-svelte-typescript-front-end.md) | Svelte 5 and TypeScript for the desktop front end | Accepted |
| [0021](0021-desktop-app-layout.md) | The desktop app in `apps/desktop/`, its Rust crate in the workspace | Accepted |
| [0022](0022-front-end-and-engine-communication.md) | The back end owns the project; preview frames and sound rendered by the engine, sent as binary | Accepted |
| [0030](0030-claude-edits-the-open-app-through-a-local-pipe.md) | Claude edits the project open in the app, through a local pipe; file mode when the app is closed | Accepted |
| [0031](0031-claude-access-settings-file.md) | The folders Claude may use are kept in Kadr's settings, read by `kadr-mcp` before every call | Accepted |
| [0032](0032-installer-ships-kadr-mcp-as-a-sidecar.md) | The installer ships `kadr-mcp` next to the app as a Tauri sidecar, added by a configuration used only to package | Accepted |
| [0040](0040-media-backend-features.md) | The media backend is chosen with Cargo features (FFmpeg by default, none on Android) | Accepted |
| [0041](0041-minimum-android-api-level.md) | Android 9 (API level 28) is the oldest supported Android | Accepted |
| [0042](0042-mediacodec-through-the-ndk.md) | MediaCodec through the NDK media API, with the `ndk` crate | Accepted |
| [0043](0043-speech-recognition-is-an-engine-feature.md) | Speech recognition is an engine feature (`speech`, on by default), left out of Android builds for now | Accepted |
| [0044](0044-mobile-interface-in-tauri.md) | Mobile interface: Tauri, the preview's frames through the web view (the phone plays every frame on time; scrubbing needs faster jumps in the engine) | Accepted |
| [0045](0045-engine-tests-run-on-the-platforms-backend.md) | The engine's tests run with the platform's media backend: FFmpeg on the computer, MediaCodec on Android | Accepted |
| [0046](0046-all-keyframe-proxies-on-android.md) | Proxies on Android: every opaque video, 1280 × 720, every frame a keyframe, made with MediaCodec | Accepted |
| [0047](0047-mobile-editor-first-slice.md) | The mobile editor's first slice: one magnetic track (split, ripple trim, delete), an MP4 export, and the desktop's editing layer shared in `kadr-app-backend` | Accepted |
| [0048](0048-phone-videos-copied-into-the-app-folder.md) | Videos from the phone: the system's photo picker, the video copied into the app's folder, no storage permission | Accepted |
| [0049](0049-mobile-editor-second-slice.md) | The mobile editor's second slice: sound in sync (Web Audio as the clock, the shared mixer), exports moved into the gallery and shared, thumbnails on the touch timeline | Accepted |
| [0050](0050-transitions-at-clip-edges.md) | Transitions at clip edges, using the neighbouring clip's handles | Accepted |
| [0051](0051-silence-removal.md) | Silences shortened to a pause, cut by one command on the clip's track | Accepted |
| [0052](0052-colour-luts-from-cube-files.md) | Colour LUTs: a path to a `.cube` file, read by the engine, applied after the colour adjustments | Accepted |
| [0053](0053-stabilization-from-a-stored-camera-path.md) | Video stabilisation: the measured camera path is stored, smoothed when the clip is drawn, and corrected inside a fixed enlargement | Accepted |
| [0054](0054-keyframe-curves-and-editing.md) | Keyframe curves: named eases and a bounded cubic Bézier, edited at the playhead | Accepted |
| [0055](0055-automatic-proxies-for-heavy-videos.md) | Automatic proxies for heavy videos: 1080p H.264 for quick jumps, in a cache outside projects, for the preview only | Accepted |
| [0056](0056-subtitle-tracks-following-the-timeline.md) | Subtitles: cues on subtitle tracks, styled by the track, following the timeline | Accepted |
| [0057](0057-automatic-subtitles-with-local-whisper.md) | Automatic subtitles: speech recognised on the computer with whisper.cpp, the model downloaded once after asking | Accepted |
| [0058](0058-transitions-at-every-cut.md) | Transitions at every cut: one command, one transition per cut (the later clip's entry), the last frame held where the source ends | Accepted |
| [0070](0070-pictures-are-upright-from-the-decoder-on.md) | Pictures are upright from the decoder on: a phone's rotation is applied by the media backend, old projects are corrected when opened | Accepted |
| [0071](0071-the-app-proves-itself-to-kadr-mcp.md) | The app proves itself to `kadr-mcp` with a key only the user can read before any call goes to it | Accepted |
| [0072](0072-hdr-videos-become-sdr-at-the-decoder.md) | HDR videos become SDR at the decoder: both media backends convert HLG, PQ and BT.2020 pictures to BT.709 with the same maths | Accepted |
| [0073](0073-a-phone-reads-large-videos-small.md) | A phone reads large videos small, and few at once | Accepted |
| [0074](0074-a-phones-gpu-reads-large-videos.md) | A phone's GPU reads large videos, and its proxies have a keyframe every 8 frames | Accepted |
| [0075](0075-exports-on-several-threads.md) | Exports on several threads: frames prepared, drawn and compressed at the same time, a decoder handed over from clip to clip, sounds made ahead, one GPU device shared | Accepted |
| [0076](0076-edits-answered-at-once.md) | Edits answered at once: the project saved just after the answer, its view built in one pass, unchanged clips kept, clips off the screen not drawn, missing files looked for in the background | Accepted |
| [0077](0077-nothing-is-made-twice.md) | Nothing is made twice: sound levels kept for the silence searches, thumbnails and waveforms kept on disk, cached proxies used while another is made, the first sound ready before Play, a quick picture while the playhead is dragged | Accepted |
| [0078](0078-reading-and-writing-files-faster.md) | Reading and writing files faster, with the same frames and samples: sound read alone, files examined once, the frames passed kept while stepping back, proxies made on three threads | Accepted |
| [0079](0079-analyses-made-ready-ahead-on-other-threads.md) | The analyses prepare their frames ahead on a few threads of their own, read backwards in long chunks, and leave the preview its share of the processor | Accepted |
| [0080](0080-export-resolutions-keep-the-shape-to-the-pixel.md) | Export resolutions (480p to 4K) keep the project's shape to the pixel: even sides, and a size within one pixel of the shape counts as the same shape | Accepted |
| [0085](0085-sound-fades-on-clip-edges.md) | Sound fades: two lengths stored on the clip, multiplying its volume | Accepted |
| [0086](0086-loudness-normalisation.md) | Loudness: EBU R128 measured in Rust, normalising scales each clip's volume | Accepted |
| [0087](0087-extracted-sound-and-mute-all.md) | Extracting a video's sound: the same file on an audio track, the video silenced; "mute all" mutes the tracks with sound | Accepted |
| [0090](0090-title-styling-drawn-on-the-text-picture.md) | Title styling: one style model shared with subtitle tracks, effects drawn on the text's picture by the CPU, real or made bold and italic | Accepted |
| [0091](0091-title-style-presets-in-the-app-settings.md) | Title style presets: built into Kadr or saved in the app's settings (shared with `kadr-mcp`), copied into titles when applied | Accepted |
| [0095](0095-duplicate-after-the-original-on-its-track.md) | Duplicating a clip copies everything, on its own track after itself (or at the first free place after it); nothing moves | Accepted |
| [0096](0096-replacing-a-clip-media.md) | Replacing a clip's media keeps its place and settings, shortens it if the file is shorter, and removes blur and stabilisation analyses | Accepted |
| [0097](0097-freeze-frames-as-their-own-clip-content.md) | Freeze frames are a clip content of their own (`FrozenFrame`), inserted at a cut, pushing the rest of the track and the subtitles | Accepted |
| [0098](0098-mirroring-in-the-clip-transform.md) | Mirroring is two flags in the clip's transform, applied to the cropped picture; crop and blur regions stay on the source | Accepted |
| [0099](0099-delete-and-close-the-gap.md) | Delete and close the gap: one command, each track closes up, subtitle tracks lose the same moments | Accepted |
| [0100](0100-hevc-and-quality-levels.md) | HEVC beside H.264 (hardware first, then libx265 or Android's own), named quality levels and a custom bit rate, and which encoders work measured once per program | Accepted |
| [0101](0101-animated-gifs-written-in-rust.md) | Animated GIFs written in Rust on every platform, Android included: one NeuQuant palette, ordered dithering, only changed rectangles written | Accepted |
| [0102](0102-sound-alone-and-still-pictures.md) | The sound alone as M4A, WAV (in Rust) or MP3 (only with libmp3lame), and the picture at the playhead as PNG or JPEG, through one `export_file` | Accepted |
| [0105](0105-blend-modes-per-clip.md) | Blend modes: a clip setting, the W3C's formulas on gamma-encoded colours, the GPU reads a copy of the canvas for blended layers | Accepted |
| [0106](0106-background-fill-behind-a-clip.md) | Background fill: a layer under the clip covering the canvas, its blurred copy made small on the CPU, not drawn inside an opaque clip | Accepted |
| [0107](0107-chroma-key-by-chroma-distance.md) | Chroma key: distance in BT.709 chroma, spill removed along the key's direction, colour picked on the clip's source picture | Accepted |
| [0108](0108-order-of-a-clips-picture-effects.md) | One fixed order for a clip's picture effects: blurs, steadying, sharpening, key, colour settings, LUT, vignette, opacity, blend | Accepted |
| [0110](0110-sound-effects-computed-in-rust-in-the-shared-mix.md) | Sound effects (equaliser, echo, reverb, pitch shift, voice presets): clip effects computed in Rust, in the sound recipe the export, the preview and Android share | Accepted |
| [0111](0111-speed-changes-that-let-the-pitch-follow.md) | Speed without keeping the pitch: a flag beside the speed, the sound stretched like a tape in Rust | Accepted |
| [0112](0112-beat-markers-on-the-clip-in-source-time.md) | Beat detection by spectral flux and dynamic programming; beat markers stored on the clip in source time | Accepted |
| [0115](0115-speed-curves-as-an-exact-integral.md) | Speed curves: speed keyframes in curve time, the file's moment as their exact integral, later clips kept in place | Accepted |
| [0116](0116-playing-clips-backwards.md) | Playing clips backwards: a direction on the clip, frames read in forward windows with a bounded cache, handles flipped | Accepted |
| [0125](0125-whisper-cpp-built-for-android-with-the-ndk.md) | Speech recognition on Android: whisper.cpp built with the NDK through a CMake toolchain file of Kadr's, for ARMv8.2 phones with the dot product, the C++ runtime shipped beside it | Accepted |
| [0126](0126-mp3-with-lame-compiled-into-kadr-on-android.md) | MP3 on Android with LAME compiled into Kadr (`mp3lame-encoder`): 256 kbit/s, joint stereo, an Info tag for the exact length | Accepted |
| [0127](0127-the-phone-waits-less.md) | The phone waits less: the sound output awake for a moment after a pause, a touch timeline that only looks at what is on screen, whole rows written to the encoders, and a log line saying where each export's time goes | Accepted |
| [0130](0130-blur-boxes-placed-by-hand-and-stretches-without-blur.md) | Tracked blurs: boxes placed by hand pin the tracked path (shifted towards them between pins), and stretches without blur chosen by the user; format 13 | Accepted |
| [0131](0131-preview-playback-asks-frames-ahead.md) | The desktop preview asks playback frames about 200 ms ahead and draws each when the playhead reaches it; the preview thread keeps playback frames in order, a still frame replaces them | Accepted |
| [0146](0146-several-videos-and-a-quick-opening.md) | The phone's photo picker takes several videos and photos; proxies made from a queue, slower while the preview is in use; thumbnails from the nearest keyframe before | Accepted |
| [0147](0147-mobile-placing-live-edits-and-calmer-editor.md) | The mobile editor's second design pass: alignment guides that tick, edits tried out on the preview before they are made, one overlay to place titles and clips, waveforms, the phone's back button, white as the accent | Accepted |
| [0148](0148-edges-that-hold-and-clicks-that-are-felt.md) | On the phone's timeline, an edge under a finger lands exactly on the other clips' edges, the playhead and the beats, and holds there with a line and a click; vibrations played on the vibrator itself, which needs a permission Android grants without asking | Accepted |
| [0149](0149-the-preview-seen-closer.md) | Two fingers zoom into the phone's preview while a box to blur is drawn, by enlarging the picture in the web view and asking a more detailed frame once they are off; the project does not change | Accepted |
| [0154](0154-many-transitions-and-borrowed-pictures.md) | Thirty more transition styles, combining two whole pictures in one function written in WGSL and Rust; on the phone, a clip with no pictures left lends its last ones instead of holding a frame | Accepted |
| [0155](0155-letter-animations-templates-and-fonts.md) | Titles animated letter by letter in a pose drawn into their picture, loops, text templates as plain data, and 34 bundled font families; format 15 | Accepted |
| [0156](0156-music-and-sound-search.md) | Music and sound effects searched from the device on public sites that need no key or account, in a crate of its own; the effects' names ship with Kadr, and each sound keeps its credit in a file beside it, so the project format does not change | Accepted |
| [0157](0157-overlays-on-the-phone.md) | Overlays on the phone: ordinary clips on tracks above the main one, with their own lanes | Accepted |
| [0158](0158-ready-looks.md) | Ready-made looks, computed by Kadr, seen on the user's own picture | Accepted |
| [0159](0159-placing-in-the-preview.md) | Moving, resizing and turning with the mouse in the computer's preview: the geometry shared with the phone, the gestures not, the picture drawn as the edit would leave it, what lines up is the clip's own place, one edit when the button is let go | Accepted |
| [0160](0160-copying-what-is-not-edited.md) | Exports that copy the parts of the videos nothing changes, without encoding them again: a choice, one description of the track for copied and encoded pictures, the ordinary export when a copy fails | Accepted |
| [0161](0161-the-sound-of-a-youtube-link.md) | The sound of a YouTube video from its link, as an MP3 file: yt-dlp downloaded once from its own releases when the user agrees, never shipped with Kadr, and the encoder of Kadr's MP3 exports | Accepted |
| [0162](0162-the-link-of-a-youtube-video-on-the-phone.md) | The same link on the phone: the page read inside the app by the library NewPipeExtractor, whose files are pinned by their checksums, the sound received and turned into MP3 by the code both apps share | Accepted |

## Template

```markdown
# NNNN. Title

- Status: Proposed | Accepted | Superseded by NNNN
- Date: YYYY-MM-DD

## Context
What problem are we solving, and what constraints apply?

## Options considered
1. Option A — pros, cons.
2. Option B — pros, cons.

## Decision
What we chose.

## Consequences
What becomes easier, what becomes harder, what we must watch.
```

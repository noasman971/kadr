# Architecture

Kadr is a Cargo workspace. The engine is split into small crates with one job each,
and **user interfaces only talk to `kadr-engine`**. This is what lets the same engine
run behind the desktop app, the command line, the MCP server and, later, the Android
app.

## The crates

| Crate | Job | Phase |
|---|---|---|
| `kadr-core` | Data model: project, timeline, tracks, clips, effects, keyframes, undoable commands, project file | 1 |
| `kadr-media` | Probing, decoding, encoding; thumbnails and waveforms. FFmpeg on desktop, MediaCodec on Android, behind the same traits. Sound processing in plain Rust (resampling, time stretching, sound effects), the same on both ([decision 0110](decisions/0110-sound-effects-computed-in-rust-in-the-shared-mix.md)) | 2, 8 |
| `kadr-render` | Compositing the image of the timeline at a given time, on the GPU (`wgpu`) | 2 (CPU), 3 (GPU) |
| `kadr-vision` | Classic computer vision, no AI: region tracking for face blur, optical flow, the camera's motion and its smoothing for stabilisation, silence and beat detection | 4, 8 |
| `kadr-speech` | Speech recognition on the computer with whisper.cpp, for automatic subtitles; downloads and checks its model files ([decision 0057](decisions/0057-automatic-subtitles-with-local-whisper.md)) | 8 |
| `kadr-sounds` | Music and sound effects looked for on public sites that need no account: the search, the licences, the credits, the download ([decision 0156](decisions/0156-music-and-sound-search.md)). On a computer, also the sound of a YouTube video from its link, with yt-dlp ([decision 0161](decisions/0161-the-sound-of-a-youtube-link.md)); on Android, from what the app's Kotlin side reads of the page ([decision 0162](decisions/0162-the-link-of-a-youtube-video-on-the-phone.md)). Knows nothing of projects | 8 |
| `kadr-engine` | The single API for interfaces: projects, commands, preview, background tasks with progress and cancellation | 2 → |
| `kadr-tools` | Editing tools Claude can call: name, description, JSON schema, execution | 5 |
| `kadr-mcp` | Local MCP server (stdio) exposing `kadr-tools` to Claude Desktop / Claude Code | 5, 7 |
| `kadr-app-link` | The local pipe between `kadr-mcp` and the open desktop app: one tool call, one answer ([decision 0030](decisions/0030-claude-edits-the-open-app-through-a-local-pipe.md)), once the app has proved itself with a key only the user can read ([decision 0071](decisions/0071-the-app-proves-itself-to-kadr-mcp.md)) | 7 |
| `kadr-app-backend` | What the desktop and mobile apps' back ends share: the open project with its history and autosave, the edit requests their front ends send, the project view they answer with, export jobs. Claude's link (`claude`, the desktop only), automatic subtitles (`speech`) and the search for sounds (`sound-search`) are features each app turns on ([decision 0047](decisions/0047-mobile-editor-first-slice.md)) | 9 |
| `kadr-cli` | Command-line binary to test the engine without an interface | 0 → |
| `apps/desktop` | Tauri 2 desktop app: Svelte front end, Rust back end (crate `kadr-desktop`) calling the engine. See [desktop-app.md](desktop-app.md) | 6 |
| `apps/mobile` | Tauri 2 Android app: touch Svelte front end, Rust back end (crate `kadr-mobile`) calling the engine with MediaCodec. Today the phase 9 trial showing preview frames: see [android.md](android.md), "Tauri app (trial)" | 9 |

## Planned dependencies

An arrow means "depends on". Dependencies are declared in `Cargo.toml` only when the
code starts using them (Cargo warns about unused ones and CI fails on warnings). Since
phase 2, `kadr-cli → kadr-engine → kadr-media / kadr-render → kadr-core` are real;
since phase 4, `kadr-engine → kadr-vision` (region tracking, and silence analysis
since phase 5); since phase 5, `kadr-mcp → kadr-tools → kadr-engine / kadr-core`
too (`kadr-mcp` also uses `kadr-engine` directly, for the FFmpeg backend the engine
re-exports). Since phase 7, `kadr-mcp` and the desktop app both use `kadr-app-link`
(`kadr-mcp` passes calls through it, the app answers them with its own `kadr-tools`
toolbox). Since phase 8, `kadr-engine → kadr-speech`, behind the engine's `speech`
feature (decision 0043). Since phase 9, both apps' back ends use `kadr-app-backend`
for their editing layer (decision 0047); only the desktop's turns on its `claude`
feature (`kadr-app-backend → kadr-tools`) and its `speech` feature. The others
arrive with their phase.

```mermaid
flowchart TD
    cli[kadr-cli] --> engine[kadr-engine]
    desktop[apps/desktop] --> backend[kadr-app-backend]
    mobile[apps/mobile] --> backend
    desktop --> engine
    mobile --> engine
    backend --> engine
    backend -. claude feature .-> tools
    backend -. sound-search feature .-> sounds[kadr-sounds]
    mcp[kadr-mcp] --> tools[kadr-tools]
    mcp --> link[kadr-app-link]
    desktop --> link
    desktop --> tools
    link --> tools
    tools --> engine
    tools --> core[kadr-core]
    engine --> core
    engine --> media[kadr-media]
    engine --> render[kadr-render]
    engine --> vision[kadr-vision]
    engine -. speech feature .-> speech[kadr-speech]
    media --> core
    render --> core
```

`kadr-sounds` depends on no other crate of Kadr's, and the engine does not know it: a
sound found becomes an ordinary file, then an ordinary media. It and `kadr-speech`
(which downloads its models) are the only crates that open a connection to the
internet, each to its own short list of sites.

`kadr-vision` deliberately depends on nothing: its algorithms work on plain image and
audio buffers, so each one can be tested alone on synthetic data.

## Rules that keep the Android port possible

- `kadr-core`, `kadr-render`, `kadr-vision`, `kadr-engine`, `kadr-tools` and
  `kadr-app-backend` never depend on Tauri, on a UI library or on a Windows-only
  API.
- Platform-specific media code (FFmpeg, MediaCodec) lives behind traits in `kadr-media`.
- GPU code uses `wgpu`, which runs on Vulkan, DirectX 12, Metal and OpenGL ES.
- The media backend is a Cargo feature: `kadr-engine`'s `ffmpeg` feature is on by
  default for desktop, and Android builds turn it off and turn `mediacodec` on
  ([decisions 0040](decisions/0040-media-backend-features.md) and
  [0042](decisions/0042-mediacodec-through-the-ndk.md)). A CI job builds the engine
  crates for Android, and `scripts/run-android-tests.ps1` runs their tests on a
  phone or the emulator; see [android.md](android.md).
- Speech recognition is a Cargo feature too: `kadr-engine`'s `speech` feature (on by
  default) brings `kadr-speech` and whisper.cpp, which do not build for Android yet,
  and the `automatic_subtitles` module
  ([decision 0043](decisions/0043-speech-recognition-is-an-engine-feature.md)).
  Crates that use automatic subtitles ask for it by name.

## How a frame travels (phase 2: CPU; phase 3: GPU)

Details, sync rules and measured performance: [media-and-export.md](media-and-export.md).

```mermaid
flowchart LR
    file[Source file] -->|decode| media[kadr-media]
    media -->|decoded frame| render[kadr-render]
    project[Project in kadr-core] -->|clips, transforms, effects at time t| render
    vision[kadr-vision] -->|tracked blur regions, camera paths| project
    render -->|composited frame| preview[Preview in the app]
    render -->|composited frame| encoder[kadr-media encoder]
    encoder --> export[Exported MP4]
```

Colour LUT files (`.cube`) are read by `kadr-engine` (`color_grading`, which keeps
them between frames and reads a file again when it changes) and parsed and applied by
`kadr-render` (`color_lookup_table`, on the CPU and the GPU); the project only names
the file (decision record 0052).

Preview and export use the same renderer, so what the user sees is what they get: the
desktop app's preview frames come from `kadr_engine::preview`, which composes frames
with the export's own code and only shrinks the result to the panel's size (see
[desktop-app.md](desktop-app.md)). A large canvas is composed at a half or a quarter
of its size when that still covers the panel.

Pictures are **upright** above the media backend: the rotation a phone writes in its
videos is applied as they are decoded (decision record 0070), so sizes, crops and blur
regions never need to know about it. They are **SDR** too: a phone's HDR video is
converted to BT.709 at the same place (decision record 0072).

Heavy videos get a *proxy* (`kadr_engine::proxies`, decision record 0055): a 1080p
copy that is quick to decode and to jump in, made in the background by
`MediaBackend::make_video_proxy` into a cache outside every project. Only the
preview's composer and the thumbnail maker read proxies; the export, Claude's pictures
and the blur analysis always read the originals, and the project file never names a
proxy.

A stabilisation (`kadr_engine::stabilization`, decision record 0053) stores the
camera's measured path in the project; each frame's correction is computed from it
when the frame is drawn, and handed to the renderer as the layer's
`SourceCorrection`. Analyses run in the background like the blur's
([stabilization.md](stabilization.md)).

## How Claude edits a project (from phase 5)

```mermaid
sequenceDiagram
    participant User
    participant Claude as Claude Desktop (user's subscription)
    participant Mcp as kadr-mcp (local, stdio)
    participant Engine as kadr-engine
    User->>Claude: "Blur the person on the left and export for TikTok"
    Claude->>Mcp: get_frame(clip, 2.0 s)
    Mcp-->>Claude: image of the frame
    Claude->>Mcp: blur_region(clip, 2.0 s, rectangle)
    Mcp->>Engine: track the region in the background
    Mcp-->>Claude: task id
    Claude->>Mcp: get_blur_status(task id)
    Mcp-->>Claude: tracked blur added (one undo group), ranges to check
    Claude->>Mcp: get_frame(clip, a time in each range)
    Claude->>Mcp: export(preset = vertical 1080×1920)
    Mcp->>Engine: start export task
    Mcp-->>Claude: task id, then progress
```

No request ever goes from Kadr to Anthropic. See
[decisions/0004-claude-through-local-mcp-only.md](decisions/0004-claude-through-local-mcp-only.md)
and, for the tools and their rules, [mcp-server.md](mcp-server.md).

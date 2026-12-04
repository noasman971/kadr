# Kadr documentation

| Document | What you will find |
|---|---|
| [status.md](status.md) | **Where every phase stands, and how to resume on another computer** |
| [architecture.md](architecture.md) | The crates, how they depend on each other, how a frame travels from the source file to the export |
| [data-model.md](data-model.md) | Time, identifiers, project, timeline, clips, animation, effects, commands and undo, validation rules, the `.kadr` file |
| [contributing.md](contributing.md) | Environment, naming and code conventions, branches, commits, pull requests |
| [decisions/](decisions/) | Architecture decision records: why things are the way they are |
| [media-and-export.md](media-and-export.md) | How files are read, how sound and pictures stay in sync, how an export works |
| [rendering.md](rendering.md) | YUV from end to end, colour spaces, the GPU and CPU renderers, how they are compared, benchmarks |
| [tracking-and-blur.md](tracking-and-blur.md) | The region tracker behind the face blur, step by step: settings, accuracy, speed, limits |
| [ux.md](ux.md) | The desktop app's screens and flows, shortcuts, states, languages, accessibility ([mockups](mockups/index.html)) |
| [design-system.md](design-system.md) | Interface tokens (colours, spacing, type, motion) and components |
| [android.md](android.md) | Building the engine for Android phones: toolchain, commands, testing on a phone or emulator, what works and what is left |
| [desktop-app.md](desktop-app.md) | How the desktop app is built: back end, front end, preview, playback, adding an edit |
| [mcp-server.md](mcp-server.md) | The MCP server: how Claude drives Kadr, the rules every tool follows, every tool, how it is tested |
| [transitions-and-text-animations.md](transitions-and-text-animations.md) | Fade, slide and zoom transitions between clips, text animations (type-on…), how they are drawn |
| [subtitles.md](subtitles.md) | Subtitle tracks: `.srt` import and export, the shared style, editing cues, how cues follow cuts, how they are drawn |

Documents added in later phases:

| Document | Phase |
|---|---|
| `gpu-rendering.md` — `wgpu` pipeline, shaders, adding an effect | 3 |

A feature is not finished until its documentation is up to date, in the same pull
request as the code.

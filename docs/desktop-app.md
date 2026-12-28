# The desktop app

How the Kadr desktop app is built. What it looks like and how it behaves is in
[ux.md](ux.md) and [design-system.md](design-system.md); the choices behind it are
decision records [0020](decisions/0020-svelte-typescript-front-end.md),
[0021](decisions/0021-desktop-app-layout.md) and
[0022](decisions/0022-front-end-and-engine-communication.md).

![The editor in the dark theme, in French](screenshots/desktop-editor-dark-fr.jpg)

![The editor in the light theme, in English](screenshots/desktop-editor-light-en.jpg)

## Running it

You need the Rust and FFmpeg setup of the [README](../README.md#setting-up-windows)
and Node.js 20.19 or newer. From `apps/desktop/`:

```powershell
npm ci
```

```powershell
npm run tauri dev
```

The first build compiles the whole engine and Tauri (several minutes); later ones
take seconds. The front end reloads by itself when a `.svelte` or `.ts` file changes;
a change in Rust rebuilds and restarts the app.

| Command (in `apps/desktop/`) | What it does |
|---|---|
| `npm run tauri dev` | The app with live reloading |
| `npm run package` | An optimised app and its installers, with `kadr-mcp` next to the app (`target/release/bundle/`) |
| `npm run check` | Type check of the front end (`svelte-check`, no warning allowed) |
| `npm test` | Front-end unit tests (`vitest`) |
| `npm run build` | Builds the front end alone into `dist/` |

The Rust side is a workspace crate like the others: `cargo clippy`, `cargo test` and
`cargo doc` at the root cover it.

### Driving the running app from a script

To check the app without clicking by hand, start it with the WebView's debugging port
open, then talk to it with the Chrome DevTools Protocol (Node 22 has `WebSocket`
built in):

```powershell
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222'
npm run tauri dev
```

A second app running at the same time (another session's) holds port 1420, port
9222 and the WebView2 data folder: start this one with its own, or WebView2 refuses
to start (`0x8007139F`):

```powershell
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9237'
$env:WEBVIEW2_USER_DATA_FOLDER = 'C:\Users\you\kadr-build\webview-2'
node node_modules/@tauri-apps/cli/tauri.js dev --config other-ports.json
```

with `other-ports.json` setting `build.devUrl` to `http://localhost:1437` and
`build.beforeDevCommand` to `npm run dev -- --port 1437` (`npm run tauri dev --
--config …` loses the option in PowerShell). Vite reloads the page when a
translation file changes: the app goes back to the home screen.

`http://127.0.0.1:9222/json` lists the page; `Runtime.evaluate`, `Input.dispatchKeyEvent`,
`Input.dispatchMouseEvent` and `Page.captureScreenshot` do the rest. Things learned
doing it:

- `window.__TAURI_INTERNALS__.invoke` is read-only: it cannot be replaced to fake an
  answer. Every call goes through `fetch("http://ipc.localhost/<command>")`, which can
  be wrapped, for example to answer `plugin:dialog|open` with chosen files instead of
  opening the native dialog.
- A faked answer must carry the header `Tauri-Response: ok` (and `Content-Type:
  application/json`), or Tauri's IPC script hands it to the error callback and
  nothing happens.
- Node 20 has `WebSocket` only with `node --experimental-websocket` (Node 22 has it
  by default).
- Ctrl+I without that opens the real dialog, which a script cannot close.
- A file drop from the explorer can be imitated by emitting Tauri's own event:
  `invoke("plugin:event|emit", { event: "tauri://drag-drop", payload: { paths, position } })`.
- Real clicks (`Input.dispatchMouseEvent`) are better than `element.click()`: they
  also show hover states and go through pointer events.

## The two halves

```mermaid
flowchart LR
    subgraph webview[Webview: apps/desktop/src]
        ui[Svelte components] --> state[State: editor, playback, preferences]
        state --> api[api/backend.ts]
        canvas[Preview canvas, WebGL] 
        audio[Web Audio]
    end
    subgraph rust[Rust: apps/desktop/src-tauri]
        commands[Tauri commands] --> open[OpenProject: edit history + file]
        commands --> preview[Preview thread]
        commands --> thumbnails[Thumbnail thread]
        commands --> sound[Timeline sound mixer]
    end
    api -- "invoke (JSON)" --> commands
    commands -- "project view (JSON)" --> api
    preview -- "YUV frame (bytes)" --> canvas
    sound -- "PCM (bytes)" --> audio
    rust --> engine[kadr-engine, kadr-core, kadr-media]
```

### Back end (`src-tauri/src/`)

The editing layer is shared with the mobile app: since phase 9 it lives in the
crate `kadr-app-backend` (`crates/kadr-app-backend/src/`, decision record 0047),
and `kadr-desktop` re-exports its modules under their old names
(`kadr_desktop::editing`, `open_project`, …). Its `claude` feature brings
Claude's side of the open project (`impl EditableProject for OpenProject`) and
its `speech` feature the transcribed subtitles, and its `sound-search` feature the
search for sounds.

| Module | Role |
|---|---|
| `open_project.rs` (shared) | The project being edited: `EditSession` (undo / redo), its `.kadr` file, the revision counter, the snapshot shared with the worker threads. **Every change goes through `OpenProject::edit`**, which has the file saved afterwards |
| `project_writer.rs` (shared) | The thread that saves the open project just after each change (decision record 0076, "Projects on disk" below) |
| `window_closing.rs` | The window that closes once the project is saved, or stays open and has the user asked |
| `known_files.rs` (shared) | Which media files and LUTs are on the disk, for `isMissing`: asked on a thread of its own, so no view waits for a disk that sleeps ("Projects on disk" below) |
| `editing.rs` (shared) | `EditRequest`: what the interface can ask, and the rules each request follows (for example *add at the end of the first track of the right kind*). One request is one undo step; undo labels are keys the front end translates |
| `project_view.rs` (shared) | `ProjectView`: the description the front end draws, rebuilt after every change, with tracks in display order and computed clip lengths |
| `media_workers.rs` | The preview and thumbnail threads, which own their decoders (FFmpeg's are not `Send`). The preview thread renders only the newest waiting request. Both read proxies when they are ready, and close their files on request. Dropping a worker ends its thread and waits for it; tests (`AppState::for_tests`) give the preview the CPU renderer, so they open no GPU |
| `proxy_jobs.rs` | Proxies of heavy videos: a thread that checks each new video, another that makes proxies one at a time, and their states sent to the front end (decision records 0055 and 0077) |
| `sound_search.rs`, `sound_files.rs` (shared, feature `sound-search`) | Music and sound effects looked for on the internet with `kadr-sounds`, added to the project and credited (decision record 0156) |
| `video_sounds.rs` (shared, feature `sound-search`) | The sound of a YouTube video from its link: fetched by `kadr-sounds` (yt-dlp here, the app's own reading of the page on Android), turned into MP3 by the engine, added as the sounds found are (decision records 0161 and 0162) |
| `binary_messages.rs` | The byte layouts of frames, thumbnails, waveforms and sound |
| `commands/` | The Tauri commands, thin calls into the above and `kadr-engine` |
| `recent_projects.rs` | The home screen's list, in the app's configuration folder |
| `command_error.rs` (shared) | Errors with a stable code the front end translates, plus the engine's details |
| `export_job.rs`, `blur_overlay.rs`, `sound_view.rs` (shared) | The running export (progress, cancellation); the blur regions the preview draws over a clip; a clip's sound effects and beats in the project view |
| `claude_link.rs` | Serves `kadr-mcp`'s pipe and runs Claude's calls on the open project (phase 7d) |
| `claude_setup.rs` | The *Connect to Claude* screen: allowed folders, finding and writing Claude Desktop's configuration (phase 7e) |

### Front end (`src/`)

| Folder | Role |
|---|---|
| `lib/api/` | Typed calls to the commands (`backend.ts`), the shared types (`types.ts`), binary decoders |
| `lib/state/` | `editor` (project view, playhead, selection, imports), `playback` (clock and sound), `preferences` (language, theme, interface size), `toasts` |
| `lib/components/` | Screens and panels: home, top bar, library, preview, inspector, timeline, dialogs |
| `lib/ui/` | Reusable components: buttons, icon buttons, dialog, key caps, notifications, icons |
| `lib/i18n/` | French and English texts (`messages.en.ts` defines the keys, `messages.fr.ts` must translate all of them) |
| `lib/styles/` | Design tokens (`tokens.css`) and base styles |
| `lib/sounds/` | The search for sounds, the listening and the licences' words, without Svelte: the phone's app imports them |
| `lib/time/`, `lib/timeline/` | Ticks, frames and timecodes; time ↔ pixels and ruler steps (unit-tested) |

The front end holds **no project data of its own**: it draws the latest project view
and sends requests. Selection, playhead and zoom are its only state.

**A view is replaced, never changed in place** (`$state.raw`, decision record 0076). What
an edit left alone keeps the same objects from one view to the next (`viewReuse.ts`), so
only the clips it changed are drawn again; `findClip` (`timeline/clipIndex.ts`) looks a
clip up in an index made once per view.

## Preview

1. The preview panel asks for the frame at the playhead, at the size it shows it
   (panel size × screen pixel ratio, or a fixed fraction of the canvas when the
   quality is set to full, 1/2 or 1/4).
2. `render_preview_frame` takes a snapshot of the project and queues a job on the
   preview thread. A still frame (the playhead stands or is moved by hand) answers
   every job still waiting *superseded*: scrubbing never builds a backlog. Playback
   frames wait in the order asked (next section). Its `kind` says which.
3. The thread renders with `kadr_engine::preview::PreviewRenderer`, which uses the
   **same frame composition as the export** (decoders, renderer, effects), then
   shrinks the frame with a box filter. Its parallel loops (shrinking, converting,
   composing on the CPU) run on the preview thread alone, not on rayon's global
   pool: spread over every core, a frame took several times longer whenever other
   programs kept some cores busy (decision record 0131).
4. The YUV planes travel as raw bytes; WebGL 2 uploads them as three textures and a
   shader converts BT.709 limited range to RGB.

When the playhead stands or is moved by hand, the panel asks for one frame at a time
and always for the newest position, so a slow frame makes the preview skip, never
lag (`preview/stillFrames.ts`, tested). A second or more away from the last frame, in
a video without a ready proxy, it first asks for a **quick** frame: the keyframe a
little before, which needs no decoding in between; the exact frame follows as soon as
it is drawn, unless the playhead has moved on. Clips with a tracked blur or a
stabilisation always give their exact picture (decision records 0074 and 0077), and
playback, exports and Claude's pictures never ask for a quick one. While the edit
plays, the panel asks frames ahead instead (see "Playback").

A canvas much larger than the panel is composed at a half (or a quarter…) of its size,
the smallest still covering the panel (`kadr_engine::preview::composition_size_for`):
a 4K project in a 1280-pixel panel is composed at 1920 × 1080, then shrunk. Positions
and text sizes are scaled; videos fit the smaller canvas by themselves.

### Placing with the mouse

Decision record [0159](decisions/0159-placing-in-the-preview.md), what the user sees in
[ux.md](ux.md#place-it-on-the-picture-decision-record-0159). `PlaceOverlay.svelte` lies
over the picture, under the blur boxes, and turns pointer positions into canvas pixels;
`state/placeTool.svelte.ts` holds the gesture; `preview/mousePlacing.ts` and
`preview/placeHandles.ts` are its rules, pure and tested.

```mermaid
sequenceDiagram
    participant Overlay as PlaceOverlay
    participant Tool as placeTool
    participant Back as Back end
    Overlay->>Tool: press(kind, point)
    Tool->>Tool: wait for the edits asked before
    Tool->>Back: get_title_overlay, get_clip_overlay (what shows at the playhead)
    Overlay->>Tool: move(point), as often as the mouse moves
    Tool-->>Back: render_preview_frame(trial), one at a time, the newest
    Overlay->>Tool: release()
    Tool->>Back: apply_edit(setClipValues), once
```

- `trial` is the edit letting go will send. `render_preview_frame` draws
  `kadr_app_backend::trial_edit::project_with_trial`: a copy of the project after it,
  the project itself when it is refused. No undo step, nothing saved.
- `placeTool.box` is where the element is drawn now: under the mouse, then where it was
  left until the project's own place is known, then the project's.
- Two places come back for each element: `pictureToCanvas` / `sourceToCanvas`, where it
  is drawn at that moment (what the mouse holds, the outline, the handles), and
  `restingBounds`, its own place without the motion of an animation, a transition or a
  stabilisation. Guides, neighbours and what stays in sight use the second: on the first,
  a floating title dropped on the middle was saved up to 28 px beside it.
- The arrow keys' step is dropped when the clip's own values change meanwhile (Claude's
  edit), not when another clip's do (`dropOvertakenNudges`).
- The blur boxes are fetched again when the trial ends, and drawn only then.
- The guides, boxes and values are shared with the phone
  (`preview/alignmentGuides.ts`, `pictureGestures.ts`, `canvasElements.ts`): plain
  TypeScript, without packages nor the desktop's state.

## Thumbnails and waveforms

Each thumbnail and waveform is made once, then kept in `overviews`, beside the
proxies in the app's cache folder (`kadr_engine::overview_cache`, decision record
0077), limited to 500 MB, the least recently used deleted first. A file's name there
holds the media file's path, length and modification time: a media file that changes
gets new ones, and one that changes while it is read is read again. The thumbnail
thread looks there as soon as it is asked, before making any other, and again when a
thumbnail's turn comes, so one asked several times is made once. It makes the
thumbnails of one file asked together in the order of their times. The last ones made
are in memory too, so that they are not made again where nothing can be written.

The page keeps what it drew in memory (`media/mediaCaches.svelte.ts`) and forgets it
when the window gets the focus back: a file can only have changed while the user was
in another program. What it still waits for is not asked again.

## Proxies

Decision record [0055](decisions/0055-automatic-proxies-for-heavy-videos.md); what
the user sees is in [ux.md](ux.md#2-import-media).

```mermaid
flowchart LR
    open[Project opened, media imported, Claude's call] --> notice[AppState::notice_media_of_open_project]
    notice --> checks[Checking thread]
    checks -->|cache has it| ready[ReadyProxies]
    checks -->|heavy video| line[Line of proxies to make]
    line --> make[Making thread: ProxyCache::make_proxy]
    make -->|proxy-changed events| front[Front end: proxies.svelte.ts, MediaTile]
    make --> ready
    ready --> preview[Preview thread]
    ready --> thumbnails[Thumbnail thread]
```

- **When.** `notice_media_of_open_project` runs after a project is opened or
  created, after an import, and after each of Claude's calls that changed the
  project. New videos (by path, once a session) go to the checking thread
  (`proxy_jobs.rs`), which:
  1. lists the cache's proxy if the file as it is now has one, for every video first;
  2. then reads the other streams' descriptions and applies the rule
     (`kadr_engine::proxies::proxy_need_of`), and queues a proxy when the video is
     heavy.

  The making thread makes queued proxies one at a time, sending `proxy-changed`
  events (a video's state, at most four times a second), then lists the proxy in
  `ReadyProxies` and trims the cache to 10 GB (least recently used first, never the
  session's). A proxy made in an earlier session is thus used at once, even while
  another one takes minutes to make. A state is recorded with the change that causes
  it, and told in that order (`ProxyShared::change_board`): a proxy stopped just as it
  is queued is never made.
- **In which order.** Both threads take the videos under the playhead first
  (`ProxyJobs::prefer_videos_shown_at`, called with every preview frame), then the
  open project's in the order of its timeline, then the others. The proxy being made
  is never stopped for another one.
- **Stopping and again.** `stop_proxy` sets the stop flag the progress callback
  reads (the unfinished file is deleted) or takes it out of the queue;
  `make_proxy_again` queues it, whatever the rule says.
- **The setting** is `proxy-settings.json` in the app's configuration folder
  (`set_automatic_proxies`). Off, the thread makes nothing, `ReadyProxies` answers
  nothing, and the states disappear; on again, the open project is noticed again.
- **Clearing** (`clear_proxy_cache`): every proxy is stopped and forgotten, the
  preview and thumbnail threads close their files (Windows cannot delete an open
  file), then the files are deleted in a blocking task.
- **Front end.** `state/proxies.svelte.ts` keeps the states by file path (listening
  to `proxy-changed`, reading `get_proxy_overview` at start and when the settings
  open); `media/proxyBadge.ts` (tested) turns a state into the tile's badge, tooltip,
  progress and action.
- **Not in the project.** The project view and the `.kadr` file know nothing of
  proxies: states travel on their own, keyed by `MediaView.filePath`.

## Playback

Web Audio is the clock. Pressing play:

1. fetches the first second of mixed sound (`get_timeline_sound`, mixed by
   `kadr_engine::timeline_sound::TimelineSoundMixer` exactly like the export) while
   the audio output starts;
2. starts the clock 60 ms later and schedules that second at an exact time;
3. at every screen refresh, computes the playhead from the audio clock, and fetches
   the next second whenever less than two are scheduled ahead.

Two things make the first sound ready before it is asked (decision record 0077).
Once the playhead has rested 200 ms, the back end makes the second Play would ask
first (`playback.prepareSoundAtPlayhead`, `prepare_timeline_sound`) and keeps it. Only
a request for the very sound being made waits for it. After that sound, it stops if
the playhead rests elsewhere or the edit plays. A clip made whole from more than a minute of its file (played faster, backwards
or with effects) is left for Play. And after each answer, the back end decodes the five
seconds that follow (`PlaybackSound::prepare_after`, as on the phone). Each project has
its own sound (`OpenProjectSound`): nothing more is decoded for one that is left.

A chunk that arrives late starts part-way through so it stays in sync. A clip
played at normal speed without sound effects is decoded in parts of ten seconds,
around what is asked; any other clip's sound is decoded once, whole. Both are kept
(up to about ten minutes of sound), so playing again starts at once. J and L play at 2× and 4× when pressed again (the
sound is sped up with its pitch); backwards play has no sound and uses
`performance.now()` as its clock. Any edit restarts playback from the playhead with
the new sound.

The pictures are asked ahead (decision record
[0131](decisions/0131-preview-playback-asks-frames-ahead.md),
`src/lib/preview/playbackFrames.ts`): from the frame under the playhead, about
200 ms of the edit (6 frames at 30 fps), every second or fourth frame at 2× and
4×, downwards when playing backwards. Each is asked at its frame's start and drawn
when the playhead reaches it; when several have come by then, only the latest is
drawn. The preview thread renders them in the order asked, so the engine works on
the next frames while one travels to the web view, and a frame slowed down by
another program is covered by those already waiting. When answers take longer
than the edit plays, the next frame asked is the one after the frame expected
under the playhead when its answer comes back, so the frames drawn stay on time;
and when the back end needs more than about 1.25 frames' time per frame, only
every second (third…) frame is asked, so the frames shown stay evenly spaced.
A pause or a seek asks a still frame, which drops the playback frames still
waiting; a new start, speed, revision or size asks its frames afresh.

## Thumbnails and waveforms

- Thumbnails come from the thumbnail thread (`ThumbnailMaker` keeps the six most
  recent decoders open) as RGBA bytes, drawn on small canvases. The front end keeps
  the last 600 in memory, by file path, time and size.
- Waveforms are decoded once per file at 8 kHz and reduced to 100 peaks per second
  (one byte each), kept by the back end and the front end.

## Projects on disk

- New projects go to `Documents/Kadr/<name>.kadr`; a taken name gets a number.
- The project is saved after **every** change (atomic write: a temporary file, then a
  rename), **just after the answer to it** (decision record 0076). `ProjectWriter`
  (`project_writer.rs`) hands the newest project to a thread that starts at once; one
  replaced before its turn is never written. A writer's lock is never held during the
  write, nor is the open project.
- Whoever leaves the project waits until its newest state is on the disk: closing it or
  opening another (both hold the project until then, so that an exit meanwhile waits for
  them), *Save*, a rename, "save as", Claude's changes before Claude is answered, opening
  the same file again (`finish_writing_file`), the window closing (`window_closing.rs`)
  and the app's exit (`RunEvent::Exit`). **Reading the file elsewhere must wait too**:
  `OpenProject::saving().finish()`, without holding the project.
- On Android, going to the background (`WindowEvent::Suspended`) tries a failed save
  again, but does not hold the system back: `onPause` returns before the app hears of it.
  What protects the last change is that its save started with it.
- One project file is written at a time in the program, so two openings of one file
  never write it together (`write_project_file` for a write of one's own).
- A failed save shows *Not saved* in the top bar with the reason. The view of a change
  only knows about the saves before it: `state/saveState.svelte.ts` waits for the save
  after each view (`wait_until_saved`) and says how it ended, and *Saving…* when it lasts
  more than a second. The next change, Ctrl+S or leaving the project tries again.
- **A project whose last changes cannot be saved is never left without asking**
  (`OpenProject::save_before_leaving`). `close_project` refuses and the project stays open;
  a window asked to close stays open and the front end hears it (`window-close-refused`).
  `state/leaving.svelte.ts` then asks the user: save elsewhere, leave without the last
  changes (`leavesUnsaved`), or go on. Claude's `open_project` and `create_project` are
  refused with the reason. A window with nothing left to write closes at once.
- **Missing files:** a view says what the disk last said of the media files and LUTs.
  The first view after two seconds has the disk asked again in the background. When a
  file was lost or found since the view, the answer to `wait_until_saved` says so
  (`missingFilesChanged`) and the front end asks for the view again. Opening a project
  waits for the disk: its first view is right.
- Opening a project describes its videos eight at a time, to turn upright those an old
  Kadr saved lying (decision record 0070).
- Renaming the project renames its file. The recent list follows renames.

## Editing on the timeline

Every gesture is worked out in the front end while it happens and sent as **one**
request when it ends, so one gesture is one undo step:

- **Rules during a gesture** live in `src/lib/timeline/placement.ts`, as pure,
  tested functions: snapping (clip edges, the playhead and the start, within 8 screen
  pixels), overlaps, which tracks accept a clip, trimming limits (the other edge, the
  file's length, the neighbours), and the cut times for ↑ / ↓.
- **`TimelinePanel`** shows the result before anything is sent: a ghost where the
  clip would land (red, with the reason, when it cannot), the yellow snapping guide,
  the length while trimming. Clips are dragged with pointer events, not HTML drag
  and drop (see the pitfalls in `CLAUDE.md`).
- **Only the clips on screen are in the page** (`drawnClips.ts`, decision record 0076),
  with a margin, and those a gesture or the keyboard still needs wherever they are:
  dragged, trimmed, pressed, focused or selected. Code that looks for a clip's element
  (`data-clip-id`) may find none.
- **Media dragged from the library** cross two panels: `state/mediaDrag.svelte.ts`
  holds the gesture, the library starts it, the timeline previews and places the
  clip, and the editor screen draws the badge under the pointer.
- **The back end** (`editing.rs`, `editing/arrangement.rs`) turns each request into
  `kadr-core` commands in one transaction. The engine checks everything again: the
  front-end rules only make refusals visible before the release.
- Pointer positions go through `pointerOffsetX` (`src/lib/ui/pointer.ts`), because
  the interface size setting zooms the page.

![A file dragged from the library: ghost, snapping guide and badge](screenshots/desktop-timeline-drop.jpg)

![Trimming a clip: its length, and the frame at the edge in the preview](screenshots/desktop-timeline-trim.jpg)

## Inspector and titles

The inspector shows the project when nothing is selected, and the settings of the
clip when one is (`ClipInspector.svelte`): picture, sound, speed, colour and text, only
where they apply. Each change sends one request (`editing/clip_settings.rs`), so one
undo step:

- `NumberField` takes typing, ↑ / ↓ (Shift for steps ten times bigger) and dragging
  its label sideways; the value is sent when the gesture ends.
- **Keyframes** (phase 8e, decision record 0054): the five picture values and the
  volume are `AnimatableField`s.
  - The field shows the value at the playhead (`src/lib/keyframes/keyframes.ts`
    repeats the engine's curves only for that number and for drawing).
  - Its diamond sends `addKeyframe` or `removeKeyframe`.
  - Changing an animated value sends `setClipValue` with `timeTicks`, the playhead:
    the back end sets the keyframe there if the value is animated in the project as
    it is then (`editing/keyframes.rs`, `clip_settings.rs`).
  - `KeyframeLane` moves keyframes (`moveKeyframe`, snapped to the timeline's frames).
    `CurveEditor` sends `setKeyframeCurve` with a `bezier` curve when a handle is
    released.
  - `TimelineClip` draws one diamond per moment with keyframes; dragging it sends
    `moveKeyframe` with empty `values` (every keyframe at that moment).
  - Keyframes are named by their moment from the clip's start (`offsetTicks`).
    The back end reads the rest (the value at that time, the curve of the stretch)
    when it applies the request.
- Crop, colour and text requests name **only the settings that change**
  (`changes: { alignment: "left" }`); the back end reads the others from the project
  when it applies the request. The view the inspector draws can be behind: an
  earlier change may not be answered yet, or Claude may have changed the clip.
  Sending every setting from that view put old values back (new words, then a quick
  click on an alignment button, brought the old words back).
- The title's words field follows the project's words, except while it has the
  focus: an answer arriving then (to a font size change, say) must not replace what
  is being typed. Leaving the field sends the words only if the user changed them.
- The colour adjustment is an effect added on the first change, replaced afterwards,
  and removed by *Reset*. Since phase 8o the same `setClipColor` request also carries
  `sharpen`, `vignette` and `vignetteSoftness`: sharpening and the vignette are
  effects of their own (decision record 0108), added, changed or removed (amount 0)
  in the same undo step as the adjustment. *Reset* removes them too, never the
  chroma key.
- The Colour section's **LUT** row:
  - Choosing a `.cube` file (the native picker, filtered on `.cube`) calls its own
    command, `choose_clip_lut_file`. It reads and parses the file in the
    background, then applies `SetClipLut` with that file.
  - An unreadable file is answered with the error code `lutUnreadable` and changes
    nothing.
  - The strength field and slider send `setClipLut` with the strength only. A
    `filePath` sent through `apply_edit` is refused like any unknown name: the
    front end cannot name a file the back end has not read.
  - A new file keeps the strength the project has then. A first file starts at
    100 %.
  - *Reset* leaves the LUT: *None* among the looks, or *Remove the LUT*, takes it off
    (decision record 0158).
  - The view says when the file has gone (`isMissing`): the clip is then shown
    without its look.
- A speed change keeps the clip's start; a clip that would then overlap the next one
  is refused by the engine.
- The **Blending** and **Chroma key** sections (phase 8o,
  `CompositingInspector.svelte`, back end `editing/compositing.rs`):
  `setClipBlendMode`, `setClipBackgroundFill { changes: { kind, blurStrength,
  color } }` and `setClipChromaKey { changes: { keyColor, similarity, softness,
  spillSuppression } }` each name only what changes; `removeClipChromaKey` removes
  the key. The view gives each clip `blendMode`, `backgroundFill`, `chromaKey`,
  `sharpen` and `vignette`.
- The **eyedropper** (`state/keyColorPicker.svelte.ts`,
  `KeyColorPickerOverlay.svelte`) pauses playback and lays a surface over the
  preview, like the blur tool. It asks `get_clip_overlay` for the clip's mapping at
  the playhead, turns a click into the clip's source pixels with the inverse of
  `sourceToDisplayMatrix`, refuses a click outside `visibleSource`, and calls
  `pick_clip_color` (the 5 × 5 average of the clip's source picture there,
  `kadr_engine::still_frames::clip_color_around`, in `spawn_blocking`), then sends
  `setClipChromaKey` with that colour only, with the opening it started on.
  Escape, *Cancel*, selecting another clip or leaving the project stops it.

Titles (`editing/titles.rs`) are text clips added at the playhead, 3 s long, on the
first *Titles* track free at that time (a new one on top otherwise), in one of three
styles sized from the canvas height. The inspector then focuses their words.

A title's **Animation** section (phase 8j, `TextAnimationInspector.svelte`) sets its
entry and exit: kind, slide direction, duration (`setTextAnimation`, with only what
changes, and `removeTextAnimation`; back end `editing/text_animations.rs`), and its
loop (`setTextLoop`, `removeTextLoop`). The view gives each text clip `textAnimations`
(`entry`, `loop`, `exit`). Like the other sections, it keeps the clip's id and the
project's opening from its creation.

What the title tools offer (templates, looks, animations, fonts, decision record 0155)
comes from the back end by id (`get_text_library`, `kadr-app-backend`'s
`text_library.rs`); the words are in the messages (`textTemplate.name.…`,
`titleStyle.preset.…`, `textAnimation.kind.…`, `textLoop.kind.…`, `font.category.…`), which
a test of `text_library.rs` checks in both languages. The helpers in
`src/lib/titles/textLibrary.ts` put them in groups; the phone imports the same file.
`get_text_tiles` answers small moving pictures of them, and `list_installed_fonts` the
computer's own fonts, which take a moment the first time.

The **project inspector** (phase 8j, `ProjectFormatInspector.svelte`, created again
for each opening) changes the format:

- *Shape* (16:9, 9:16, 1:1, 4:5, 4:3, 21:9) computes a size keeping the canvas's
  shorter side (`components/editor/projectShapes.ts`) and sends `setCanvasSize`
  with both sides; *Width* and *Height* send `setCanvasSize` with **one side only**,
  the back end keeping the other as the project has it then.
- *Frame rate* sends `setProjectSettings { changes: { frameRate: "29.97" } }`: one of
  eight named rates (`editing/project_settings.rs`, `FrameRateChoice`), so the
  request cannot carry a rate the engine refuses. *Background* sends
  `setProjectSettings { changes: { backgroundColor } }`.
- Each is one undo step, and each ends the automatic format
  (`adoptsFirstVideoFormat`).

![The inspector of a video clip](screenshots/desktop-inspector.jpg)

**The library's Text tab** (`TextTab.svelte`, decision record 0155, "Addition of
2026-12-25") shows the templates and the built-in looks in a `TileGrid` of `TextTile`s.
`libraryTiles.chooseText` sends `addTextTemplate` or `addTextEffect` without a selected
title, `applyTextTemplate` or `applyTextEffect` with one. `titles/textTiles.ts` holds the
tab's one `TilePlayer`, which the phone uses too: it asks `get_text_tiles` for the tiles
on the screen and keeps their cycles, from one opening of the tab to the next, within its
memory (64 MB at most). The tiles that said a title's words are forgotten once they say
others (`sayWords`); those that say their own names stay.

![Titles from the Text tab](screenshots/desktop-titles.jpg)

## Transitions

Phase 8i, decision records 0050, 0058 and 0154; the model is in
[transitions-and-text-animations.md](transitions-and-text-animations.md). Back end:
`editing/transitions.rs`; front end: `TransitionInspector.svelte` (its edits in
`src/lib/state/transitionEdits.ts`), `ProjectTransitions.svelte`,
`src/lib/transitions/transitions.ts`.

- **A cut has one transition**, the entry of the clip after it. The inspector of a
  video or an image shows its **Start** and **End**: at a cut, *End* shows and
  changes the next clip's start (`transitionAtEdge`), so both clips of a cut show
  the same transition. Each edge says what it plays over ("Cut from “A”",
  "Appears over what is below"…).
- Each edge has a kind (*None* or one of 33 styles, grouped by category in the
  list: basic, movement, blur, light, shapes, effects), a direction for the styles
  that have some, and a duration (0.04 to 60 s). The styles, categories and
  directions are in `transitions.ts`, which the phone imports too
  (`TRANSITION_CATEGORIES`, `directionsFor`); a test of `kadr-app-backend` compares
  them with the engine's.
  Choosing a kind sends `setEdgeTransition` with `changes: { kind }` only; the back
  end reads the direction and duration from the project as it is then, keeps them
  when they fit, and otherwise uses the kind's default (a fade of 0.5 s for a new
  transition). *None* sends `removeEdgeTransition`. At a cut, the back end turns the
  end of a clip into the start of the next one (`edge_holding_transition`).
- Where the clip before a cut has no picture left past it, its last frame is
  held: the view carries `heldFrameTicks` (from `Cut::held_frame_duration`) and the
  inspector shows a warning under the start. The duration field stops at what the
  clip before has left (`handleTicks`), so that no picture is held; when it has
  nothing left, any duration goes, with the warning
  (`longestTicksWithoutHolding`).
- **Every cut at once**, one undo step each (`SetTransitionsAtCuts`,
  `RemoveTransitions`):
  - From a clip: the copy button of an edge sends `applyTransitionToCuts` with
    `source: { type: "edge", clipId, edge }`. The back end reads that edge's
    transition from the project when it applies the request, never from the view.
    The scope is the whole timeline or this clip's track. *Remove all transitions*
    sends `removeTransitions` with the same scope.
  - From the project inspector (nothing, or several clips, selected):
    `ProjectTransitions.svelte` has its own kind, direction, duration and scope
    (the whole timeline, the selected clips, or one video track), sent whole as
    `source: { type: "chosen", … }`: those values are the user's, not a copy of the
    project.
  - The answer's notice `transitionsApplied` counts the cuts, the cuts with a
    held frame (and, for the phone's request, those skipped); the toast says both and offers *Undo*.
- A transition shows the clip touching it past its cut: a blurred clip may then
  show frames its blur never analysed, where the box stays put. Every transition
  change (`setEdgeTransition`, `removeEdgeTransition`, `applyTransitionToCuts`,
  `removeTransitions`) compares `kadr_engine::FramesNeverAnalysedByBlur` before and
  after, and answers the notice `blurFramesNeverAnalysedShown` with the blurs that
  show more of them. The toast names each as the *Blur* section does ("Blur 2 of
  “interview.mp4”", `namesOfBlurs`) and points to the red stretches and Shift+B;
  Claude's transition tools say the same in their answers. Its toast group, named
  after the blurs it names, makes the next one about the same blurs replace it
  (the length field commits each arrow key, and each step can answer the notice
  again), while one about other blurs shows beside it.
- **On the timeline** (`TimelineClip.svelte`), a clip's entry and exit are ramps
  over its edges, as wide as they play (shortened in proportion like the engine,
  `fittedEdgeTicks`). At a cut without a transition, the clip after it shows a
  **+** while the pointer is over it or it is selected: a click selects the clip
  and adds a 0.5 s fade at that cut (`setEdgeTransition` with empty `changes`).
- **The library's Transitions tab** (`TransitionsTab.svelte`, decision record 0154,
  "Addition of 2026-12-25"): a `TileGrid` of `TransitionTile`s and, under it,
  `CutTransitionSettings`, made anew for each cut like the inspector's sections.
  - `state/libraryTiles.svelte.ts` holds what a click does: the cut it goes to
    (`cutToChange` in `transitions/cuts.ts`), the edit (`ClipTransitionEdits`, start of
    the clip after the cut), then `playback.playStretch`, which plays a stretch once and
    rests where it is told. Only the last of several quick clicks is played.
    `playback.isShowingStretch` says that nobody has moved the playhead since: the next
    click then goes to the same cut, even with another track's nearer to the playhead.
  - The two pictures come from `CutPictures` (`transitions/cutPictures.svelte.ts`), as
    thumbnails; one that comes for a cut left meanwhile is dropped. While the project
    plays, the line follows the nearest cut, and its pictures are asked at the stop.
  - `scrollbar-gutter: stable` keeps the tiles' size when a category is too short to
    scroll: pictures are made for a size.
  - Every tile moves on one `TileClock` (24 pictures a second), only while it is on the
    screen (`IntersectionObserver`). `libraryTiles.areAtRest` stops them all while the
    project plays or the window is hidden.
  - The drawings (`transitionDrawing.ts`, `pointContext.ts`, `tilePictures.ts`) are
    shared: the phone's transition sheet imports the same files.

## Subtitles

Decision record 0056; the model and the drawing are in [subtitles.md](subtitles.md).

- **Import**: *Import* under *Subtitles* in the library's Text tab, an `.srt` file
  dropped on the window or picked in the import dialog. `import_subtitle_file` reads
  and parses it in `spawn_blocking`, then adds a subtitle track on top named after the
  file, as the undo step `importSubtitles`. A broken file is answered with the error
  code `subtitlesUnreadable` and the engine's sentence, which names the line; nothing
  changes. The notice gives the count, the warnings as its details, and Undo; the
  first cue is selected.
- **Timeline**: subtitle tracks are listed with the video tracks, in stack order, with
  the captions icon. Cues are clips of kind `subtitle`: moved, trimmed, split (S) and
  deleted like the others, only on subtitle tracks (`trackAcceptsClip`), without a
  file to run out of when trimmed. Subtitle tracks can be hidden, not muted.
- **Inspector** (`SubtitleInspector.svelte`, shown instead of `ClipInspector` for a cue):
  - the words, with the draft and commit rules of titles;
  - *Start* and *End* in seconds to the millisecond;
  - *Split at the playhead*, *Merge with the next*, *Delete*;
  - the track's style;
  - *Export as .srt…*.

  Requests name only what changes: `setSubtitleCue` (`text`, `startTicks`,
  `endTicks`; undo label `editSubtitle`, or `moveSubtitle` for times only) and
  `setSubtitleStyle` (`editing/subtitles.rs`). Colour inputs have no opacity: a new
  colour keeps the current one's (`withHexAlpha`), so a half-transparent box stays so.
- **Adding**: *Add* under *Subtitles* (the Text tab) or *Add a subtitle at the playhead* (the timeline's
  toolbar) sends `addSubtitleCue`: on the top subtitle track (a new *Subtitles* track
  if there is none), two seconds, less if the next cue starts sooner; refused when
  less than 0.2 s is free. The inspector then focuses its words.
- **Export**: the native save dialog (which asks before replacing a file), then
  `export_subtitle_file`, which writes the track's cues in `spawn_blocking`; an error
  is `subtitlesNotSaved`.
- Changing the project's format refits the subtitle style with the titles
  (`refit_clips_to_canvas`), and so does the format an "Automatic" project takes
  from its first video: an `.srt` dropped with a phone video is imported first.

### Automatic subtitles

Decision record 0057. *Automatic* under *Subtitles* in the Text tab opens
`AutomaticSubtitlesDialog.svelte`:

- **Settings:** the language spoken (detected, or one of the usual ones), the
  accuracy (the three models with their sizes, *on this computer* when downloaded,
  from `list_speech_models`), and where the cues go: a new track, or in place of a
  subtitle track's cues.
- **Downloading:** when the chosen model is missing, the dialog says its size and
  source, and the start button reads *Download (190 MB) and start*. Only that click
  sends `allowModelDownload`. The back end otherwise answers `speechModelMissing`.
- **Running:** `transcribe_speech` runs in `spawn_blocking` on a snapshot of the
  project (`speech_jobs.rs`), changes nothing, and sends its stage and fraction
  through a `Channel`. Like an edit, it carries the view's `openingIdentity` and is
  refused (`projectChanged`) when another project is open, as a request waiting
  while Claude opened one would be; the transcript names that opening.
  `start_transcription` takes the snapshot and the transcription's ticket with the
  project held, so the stop that follows Claude's opening of another project ends
  it (both tested in `speech_jobs.rs`). *Stop* and
  closing the dialog call `stop_transcription`; a newer transcription also ends an
  older one (`superseded`, ignored). The dialog
  belongs to the project shown: closing the project or opening another (by the user
  or by Claude) stops the transcription with the other analyses
  (`AppState::stop_analyses_of_open_project`), and the dialog closes
  (`TranscriptionRun`, on `editor.onProjectLeft`), ignoring what it still answers,
  or the cues would land on the next project, in place of the cues of its track of
  the same id.
- **Adding:** the dialog sends the cues back to `add_transcribed_subtitles`, after
  the changes asked before (`editor.addTranscribedSubtitles`, undo label
  `transcribeSpeech`): a new *Transcription (fr)* track, or `ReplaceSubtitleCues`
  over the transcribed range. The notice gives the count with *Undo*, or says no
  speech was found. The first cue is selected.
- **The timeline changed meanwhile:** the transcript carries the fingerprint of the
  copy's `SoundLayout` (`soundLayout`), sent back with the cues. If clips with
  sound were moved, cut, trimmed, added, removed or given another speed since, or
  a track holding some was muted or unmuted (by Claude, say), the command
  answers `timelineChangedWhileTranscribing` and the dialog asks to start again.
  It checks the transcript's `openingIdentity` first (`add_transcribed_subtitles_to`):
  another opening, even of the same file with the same sound, is refused with
  `projectChanged`, since its track of the same id is another track; a rename keeps
  the opening.
- **Errors:** `speechModelNotDownloaded` (network), `speechModelBeingDownloaded`
  (Claude, or another Kadr program, is downloading the same model, or a download
  stopped a moment ago still waits for its next piece),
  `transcriptionFailed`, or `editRefused` when the timeline has no time to
  transcribe. A download stopped with the transcription keeps what it received:
  the next one continues it.

## Removing silences

*Remove silences…*, in the Sound section of the inspector, opens
`SilenceRemovalDialog.svelte` (decision record 0051):

- **Three settings**: the threshold (dB), the shortest silence and the pause kept.
  Each change starts a new search at once.
- **The search** runs in the back end (`find_clip_silences`, `kadr-app-backend`'s
  `silence_search.rs`, shared with the phone) on a snapshot of the project, off
  the interface's thread, with its progress through a Tauri channel. The first
  search of a clip reads its whole sound and keeps its levels, one per 10 ms
  (`kadr_engine::silence_analysis::SoundLevelCache`, decision record 0077): the next
  ones, whatever their settings, only look at those. A newer search, or closing the
  dialog (`stop_silence_search`), stops the running one after its current 30 s of
  sound, and the next one reads only what is left;
  its result then comes back as `superseded` and is ignored. The dialog searches
  again if the clip changes meanwhile (an undo, or Claude).
- **The strip** shows the clip with what would go hatched, and a summary: how many
  silences, how many seconds, the clip's length before and after
  (`src/lib/silences/silencePlan.ts`, tested).
- **Remove silences** sends the cuts found as one edit (`removeSilences`, one undo
  step). The clip keeps its identifier for its first piece, so the inspector stays
  on it; the later clips of its track move up, other tracks do not. A notice
  offers Undo.

## Sound: fades, extracted sound, mute all, loudness

Phase 8k (decision records 0085 to 0087, [ux.md](ux.md#sound-phase-8k)):

- **Fades** are edits (`setSoundFades`) whose `changes` carry only the fade that
  changed (`fadeInTicks` or `fadeOutTicks`), like the other inspector requests.
  `ClipView.soundFades` gives both; `TimelineClip.svelte` draws them as ramps
  over the waveform (`src/lib/sound/soundFades.ts`, tested, shortened as the
  engine shortens them).
- **Extract audio** is the edit `extractAudio`; its answer's created clip (the
  sound clip) is selected. The view gives a video on an audio track the kind
  `audio` and no picture, so the timeline keeps it on audio tracks.
- **Mute all** is the edit `setAllTracksMuted` over `TrackView.hasSound`
  (`src/lib/sound/muteAll.ts`, tested). The **preview's own volume and mute** are
  preferences (`previewVolume`, `isPreviewMuted`): a `GainNode` between the timeline
  sound and the speakers (`playback.svelte.ts`), never an edit.
- **Loudness** (`loudness_jobs.rs`, `commands/loudness_commands.rs`,
  `src/lib/state/loudness.svelte.ts`): `measure_clip_loudness` and
  `normalize_clip_loudness` measure a snapshot of the project in `spawn_blocking`,
  with progress through a `Channel`, after the changes asked before
  (`editor.changesAskedSoFar`) and outside the edit queue, so editing goes on. One
  measure at a time: a newer one, `stop_loudness_measure` or closing the project
  (`AppState::stop_analyses_of_open_project`) stops it (`superseded`, ignored). The
  normalisation applies its volumes as one edit (`normalizeLoudness`) only if the
  same opening is open and every measured clip and its file are unchanged; otherwise
  `projectChanged` or `loudnessClipChanged`, and nothing changes. The front end
  numbers its runs and forgets them on `editor.onProjectLeft`.

## Sound effects, the pitch choice and beats

Phase 8p (decision records 0110 to 0112, [ux.md](ux.md#sound-effects-and-beats-phase-8p)):

- **Sound effects** (`editing/sound_effects.rs`, `SoundEffectsInspector.svelte`):
  the edits `setSoundEffect` (its `changes` name the effect's `kind` and only the
  settings that changed; a new effect takes its defaults), `setSoundEffectEnabled`,
  `removeSoundEffect` and `applyVoicePreset` (`null` removes every sound effect).
  A clip has one effect of each kind, so a field names the effect by its kind,
  never by an id read when it commits. `ClipView.soundEffects` lists them in the
  order they apply (`sound_view.rs`).
- **Keep the pitch** is the edit `setSpeedKeepsPitch`; `ClipView.keepsPitch`.
- **Beats** (`kadr-app-backend`'s `beat_jobs.rs`, `commands/beat_commands.rs`,
  `src/lib/state/beats.svelte.ts`, `BeatInspector.svelte`): `detect_clip_beats`
  analyses a snapshot of the project in `spawn_blocking`, with progress through a
  `Channel`, outside the edit queue. One detection at a time (`AppState`'s
  `beat_analyses`): a newer one, `stop_beat_detection` or closing the project stops
  it (`superseded`, ignored). The beats are kept as one edit only if the same
  opening is open and the clip still plays the same file (`projectChanged` or
  `beatClipChanged` otherwise); the answer is the project after. The front end
  numbers its runs and forgets them on `editor.onProjectLeft`; a detection goes on
  when the inspector closes. `ClipView.beats` gives the beats the clip plays in
  timeline ticks and the tempo as played; `TimelineClip.svelte` draws them
  (`src/lib/sound/beatMarks.ts`, tested) and `collectSnapPoints` snaps to them.
  `removeBeats` forgets them.

## Music and sounds found on the internet

Decision record 0156, [ux.md](ux.md#music-and-sounds-found-on-the-internet). The library's
*Sounds* tab is `SoundsTab.svelte`, `SoundRow.svelte` and `SoundsBeingAdded.svelte` (the
downloads whose row is gone), its state
`state/soundSearch.svelte.ts`, on top of two classes without Svelte that the phone uses
too: `sounds/soundSearch.ts` (when a search starts, which answers count, which sentences
show) and `sounds/soundListener.ts` (one sound at a time). The back end is
`kadr-app-backend`'s `sound_search.rs` behind `commands/sound_search_commands.rs`.

- **Searching:** `search_sounds` sends events through a `Channel`: `results` (rows to add
  under those there), `sourceFailed` and `done`. A search starts 400 ms after the last
  letter, or at once with Enter or a suggestion; a newer one stops the one before, and
  `SoundSearcher` numbers them, so an older answer is never shown. A search stopped by
  the back end never says `done`. For effects a first
  `done` comes at once, from the names Kadr holds; Wikimedia's may follow with a second.
- **Order of the calls:** Tauri runs commands on several threads, so two calls made one
  after the other may arrive in the other order, and a stop would end what was asked
  after it. `SoundListener` and `SoundSearcher` therefore wait for the answer of a stop
  before asking anything, send none when a call replaces another (the back end does it),
  and ask once more when the call before ended theirs. An addition waits for the end of
  the last call for the same sound, which the back end refuses to add twice at once.
- **Identifiers only:** the back end keeps the sounds it found (`SoundSearch`), and the
  page names one by its `id`. An unknown id is `soundRefused`: the page can never
  make the back end fetch an address.
- **Listening:** `listen_to_sound` answers MP3 bytes, the first 1.5 MB of a piece of
  music or a whole effect, played from a `blob:` address. The last eight are kept in
  memory, and used again when the sound is added. The project's playback and a sound
  listened to are never heard together.
- **Adding:** `add_found_sound` takes its ticket with the project held, fetches the file
  outside the edit queue (editing goes on), then checks that the same opening is still
  open and adds the sound in one undo step (`addFoundSound`). `stop_sound_work`, or
  closing the project (`AppState::stop_analyses_of_open_project`), stops it
  (`superseded`, ignored), and no file is left. A download cut in the middle is
  `soundDownloadStopped`: asking again goes on from there.
- **Landing:** the new clip is selected only if the user did nothing else meanwhile
  (`isStillFollowed` in `state/soundLanding.ts`: same selection, focus not
  outside the tab, no blur or colour being picked). Anything that changes the selection
  by itself needs the same care: it closes the inspector's fields, and the next letters
  typed become shortcuts.
- **Files:** `<project folder>/<project name> - Sounds/<title> - <author>.mp3`, with
  `<file>.credit.json` beside it. A sound already there, or already in the project, is not
  fetched again.
- **Credits:** `project_sound_credits` reads the credit files of the sounds the clips
  really play. `soundCredits` (front end) asks again after each change of the project while
  the tab is open. `exportJob` asks for its own when an export starts, since the file is
  made from the project as it is then (`creditsText`).
- **End with the video** (`fitSoundToVideo`) is an ordinary edit, offered by the menu of a
  sound that goes on after the last picture (`sounds/endWithVideo.ts`).
- **A YouTube link** (decision record 0161): `sounds/videoLink.ts` tells a link from words,
  `SoundSearch.type` then searches nothing, and `sounds/videoSounds.ts`, shared with the
  phone, asks `read_video_link` what it leads to (nothing is asked on the internet) and
  runs `add_video_sound` for `state/videoSounds.svelte.ts`. Its channel sends each step:
  `downloadingTool`, `readingLink`, `found`, `downloading`, `converting`. The back end is
  `kadr-app-backend`'s `video_sounds.rs`, whose additions are the same as the sounds' (`SoundLanding`): the same
  `stop_sound_work`, the same landing. `tool` in the request says what the user agreed to:
  nothing (`asItIs`), the first download (`mayDownload`), or yt-dlp's latest version
  (`update`).
- **Trying it without the sites** (debug builds only): with `KADR_SOUND_SITES_PORT` set to
  the port of a server on `127.0.0.1`, each site is a folder of it
  (`/archive.org/…`, `/incompetech.com/…`, `/commons.wikimedia.org/…`), as in the tests
  (`crates/kadr-sounds/tests/support/`). yt-dlp and QuickJS-ng then come from
  `/github.com/…`; what yt-dlp does is its own, and it asks YouTube.

## Export

The dialog (`components/export/ExportDialog.svelte`) gathers the settings; the export
itself is `state/exportJob.svelte.ts` on the front end and `export_job.rs` on the back
end:

- **Sizes.** The presets come from `kadr_engine::export_presets`, shared with Claude's
  tools. A preset of the project's shape exports a scaled copy of the project; one of
  another shape first changes the project's format as an undoable step
  (`setCanvasSize`), which also refits titles (`refit_clips_to_canvas`).
  Since phase 8j the dialog lists the project's format and the resolutions in its
  shape (`resolution480p` … `resolution2160p`, `ExportResolution` in the engine),
  then the fixed presets of another shape (`export/exportSizes.ts` mirrors the
  engine's sizes and its to-the-pixel shape rule, decision 0080).
- **Copying what is not edited** (decision record
  [0160](decisions/0160-copying-what-is-not-edited.md)). `get_copy_estimate` asks the
  engine what an export at this size and frame rate would copy (`copy_estimate.rs`, in
  `spawn_blocking`: it opens the videos). The dialog asks again when the project, the size
  or the frame rate changes, and keeps the last question's answer only.
  `export/copying.ts`, shared with the phone, turns it into a sentence and a file size.
  `start_export` plans the copies anew: the estimate is only what the person is told.
- **Running.** `start_export` takes a snapshot of the project, so editing during the
  export changes nothing in the file, and runs the engine's `export_project` on its
  own thread. Progress (a few times a second) and the result come back through a
  Tauri channel. One export at a time.
- **Files.** An existing file is replaced only after the user agrees
  (`exportFileExists`, then a confirmation). The engine writes to a temporary file
  and renames it at the end, so a failed or cancelled export never leaves a broken
  file. Only files exported during the session can be shown in the explorer or
  played from the app (`reveal_exported_file`, `open_exported_file`).
- **Keep editing** folds the dialog into a progress pill in the top bar; when the
  export ends, a notice says so.

![The export settings](screenshots/desktop-export-settings.jpg)

![An export finished](screenshots/desktop-export-done.jpg)

## Blurring a face

The flow is in [ux.md](ux.md#blurring-a-face-phase-7); the tracker itself in
[tracking-and-blur.md](tracking-and-blur.md).

```mermaid
sequenceDiagram
    participant User
    participant Front as Preview (BlurOverlay)
    participant Back as Back end
    participant Thread as Tracking thread
    User->>Front: B, then draws a box
    Front->>Back: get_clip_overlay(clip, playhead)
    Back-->>Front: source → canvas mapping, boxes of existing blurs
    User->>Front: Blur and follow (Enter)
    Front->>Back: start_region_tracking(clip, time, box in source pixels, shape, opening)
    Back->>Thread: track_region (forwards, then backwards)
    Thread-->>Front: progress (channel)
    Thread->>Back: add the tracked blur (one undo step)
    Thread-->>Front: finished, with the new project view
```

- **Coordinates.** A blur lives in the **source video's pixels**. `get_clip_overlay`
  answers with the renderer's own map from source pixels to canvas pixels for the clip
  at the playhead (`kadr_engine::clip_geometry`, keyframes included) and the visible
  part of the source. The front end multiplies it by the display scale to draw, and
  inverts it to turn the pointer into source pixels (`lib/blur/sourceMapping.ts`). A
  box is an upright rectangle in the source: on a rotated clip it shows rotated.
- **The tool** (`lib/state/blurTool.svelte.ts`): off → drawing → adjusting →
  tracking. It works on the selected video clip under the playhead, or the top one
  there (`lib/blur/blurTarget.ts`). Moving the playhead while adjusting keeps the box
  in source pixels over the new frame; the analysis starts from the frame under the
  playhead.
- **The analysis** (`tracking_job.rs`, in `kadr-app-backend` and shared with the phone since decision 0140) runs on its own thread with copies of what it
  needs, one at a time. Like an edit, `start_region_tracking` names the opening of
  the view the box was drawn on and is refused (`projectChanged`) when another
  project is open by then (`OpenProject::snapshot_of_shown_opening`): Claude may
  open one while the request waits for the project, and its clip of the same id is
  another clip. When it ends, it locks the open project, checks it is still
  the same opening (`OpenProject::identity`, kept by renaming) and that the clip
  still shows what was analysed (`kadr_engine::ClipFootage`, recorded when it
  started, compared as Claude's `blur_region` does), adds the effect as the undo step
  `blurRegion`, and sends the new view. Editing goes on meanwhile, but a clip cut or
  trimmed meanwhile, or showing more of its video than was analysed, its handles
  under its neighbours' transitions included (the transition at the cut after it,
  held by the next clip's start, added or made longer, the clip sped up next to
  one, a clip with a transition brought next to it, or a neighbour shorter than
  its two transitions drawing the one at the clip's cut longer, its other
  transition removed or shortened, the neighbour made longer or cut into pieces; in
  the app or by Claude), gets nothing (`trackingClipChanged`): a blur on its first
  piece only would leave the face visible in the others, and the frames newly shown
  were not analysed. A change that shows no more of the clip keeps the result, as the
  analysis covers what shows: a transition at its edges removed or shortened, or
  the one at the clip's own start, its entry, added or changed, which shows the
  clip before it (`edge_holding_transition`).
  Closing the project or opening another (by the user or by Claude) stops it; the
  front end closes the blur tool then (`editor.onProjectLeft`) and ignores what that
  analysis still sends, or its clip id and box would land on the next project.
- **Errors** before the analysis (box too small or outside the picture, clip not on
  screen) come back from `start_region_tracking`, and the box stays to be fixed;
  errors found while analysing (no detail to follow) come as a `failed` event, with
  the box kept too. Each has its own error code and sentence.
- **Settings** are ordinary edit requests (`setBlurSettings`, `setBlurEnabled`,
  `removeBlur`, `editing/blur_settings.rs`); they never touch the samples.
- The preview draws the boxes of the selected clip's blurs at the playhead, when not
  playing (they would lag behind the picture): solid when the tracker was sure,
  dashed and marked ⚠ when not, and on a frame the blur never analysed
  (`TrackedBlur::region_shown_at`, with the video's frame rate: lost there, as the
  render hides it). Boxes follow clip transforms, not the motion of phase 8's
  transitions.

### Checking and correcting

- The project view gives each blur's **unsure ranges in timeline ticks**
  (`project_view.rs`: source times mapped through the clip's range and speed, each
  range to the end of its last frame). They come from
  `kadr_engine::tracked_blur_ranges_to_check`, the list Claude gets too: where the
  tracker was unsure, and, as lost, the frames the clip shows that the blur never
  analysed (a transition at the cut after it set or made longer afterwards, the
  clip made longer); `framesNeverAnalysed` says whether a range holds such frames
  (`kadr_engine::tracked_blur_frames_never_analysed`): `all`, and its tooltip says
  the blur never analysed them rather than that the tracker lost the region, or
  `part`, for a stretch of the tracker's ending at the blur's last sample (or
  starting at its first) that the engine lists with the frames never analysed past
  it as one lost range, and its tooltip says both (`unsureRangeDescriptionKey`).
  It is judged on the part of the range the clip shows, as the band is drawn: a
  clip trimmed since to show only the frames never analysed gets `all`.
  The timeline draws them as striped bands under the clip's name, amber
  (uncertain) or red (lost), with ⚠ and a tooltip; clicking one puts the playhead
  in its middle. **Shift+B** and the inspector's *Next* go to the next moment to
  check (`lib/blur/unsureMoments.ts`, round the edit).
- **Correcting** is the same tool with `correctedEffectId` set: dragging a blur's box
  on the preview (or *Correct the box here* in the inspector, then the arrow keys,
  Shift for bigger steps) puts the box where the face is, and *Correct from here*
  (Enter) calls `start_region_tracking` with the blur's `effectId`. The back end
  builds the request with `RegionTrackingRequest::for_correction` (only up to the
  neighbouring anchors) and `blur_results.rs` merges the analysis into the blur **as
  it is then** with `corrected_tracked_blur`, as the undo step `correctBlur`.

| Drawing the box | Following it |
|---|---|
| ![The box drawn on the preview, with its handles and the Blur and follow bar](screenshots/desktop-blur-draw.jpg) | ![The analysis' progress with Stop](screenshots/desktop-blur-following.jpg) |
| **A moment the tracker lost (dashed, ⚠) and the Blur section** | **Light theme** |
| ![The inspector's Blur section next to a lost box](screenshots/desktop-blur-inspector.jpg) | ![The same in the light theme](screenshots/desktop-blur-light.jpg) |
| **Correcting: the box dragged onto the target, the lost stretch striped on the clip** | **Corrected: the stretch is now only where the target was hidden** |
| ![Correcting a lost box](screenshots/desktop-blur-correct.jpg) | ![After the correction](screenshots/desktop-blur-corrected.jpg) |

## Steadying a shaky clip

The flow is in [ux.md](ux.md#steadying-a-shaky-clip-phase-8d); the algorithm in
[stabilization.md](stabilization.md).

- **The analysis** (`stabilization_job.rs`) has its own slot, next to the blur's:
  `start_clip_stabilization(clip, openingIdentity, channel)` measures what the clip
  shows (its source range and the handles its neighbours' transitions show past its
  cuts) plus a second on each side (`StabilizationRequest::for_clip`) on its own
  thread, sending progress at most every 150 ms. Like an edit, it starts only on the
  project of the view the click was made on, refused (`projectChanged`) when Claude
  opened another one while the request waited. When it ends, `stabilization_commands.rs` locks the
  open project and checks it is still the same opening and that the clip still
  shows the same part of the same video (`kadr_engine::ClipFootage`, recorded when
  it started, as the blur does); `stabilization_results.rs` then adds the
  stabilisation (undo step `stabilizeClip`) or replaces the clip's existing one
  keeping its smoothing (`analyseStabilizationAgain`), and sends the new view. A
  clip cut meanwhile (in the app or by Claude) gets nothing
  (`stabilizationClipChanged`): on the first piece only, the others would stay
  shaky. A clip only trimmed is refused too, on purpose: `ClipFootage` cannot tell
  a trim from a cut, and the message says so. So is a clip whose video was
  described again (the motion was measured in other pixels), with its own details.
  Changed transitions beside it are accepted, even one showing more of the clip
  than was analysed, which the blur refuses: the path is stored by source time and
  the clip shows the same part of its file, so the result is the one a transition
  changed just after the analysis would give. Frames a transition shows past what
  was analysed (more than the second analysed past the clip's handles) are not
  steadied: the view's `coversClip` (`kadr_engine::stabilization_covers_clip`),
  which looks at what the clip shows, handles included, turns false, and the
  inspector asks to analyse again.
  `cancel_clip_stabilization` stops it; nothing is added. Closing the project or
  opening another (by the user or by Claude) stops it too, with the blur's
  (`AppState::stop_analyses_of_open_project`); the front-end store then forgets its
  clip (`editor.onProjectLeft`) and ignores what that analysis still sends, or the
  next project's clip of the same id would show its progress and its end.
- **Settings** are edit requests naming the effect (`setStabilizationSettings` with
  `changes.smoothingInSeconds`, `setStabilizationEnabled`, `removeStabilization`,
  `editing/stabilization_settings.rs`). A new smoothing refits the enlargement from
  the stored path (`stabilization_with_smoothing`): instant.
- **The project view** gives each clip's `stabilization` (smoothing, enlargement,
  whether the analysis covers the clip, the unmeasured moments in timeline ticks),
  never the camera path itself.
- **The front end**: a global store (`lib/state/stabilization.svelte.ts`) keeps the
  running analysis, so its progress survives a change of selection;
  `StabilizationInspector.svelte` keeps its clip's id and its project's opening from
  its creation, and its edits (`ClipStabilizationEdits`) read the stabilisation from
  that project when they are sent.
- The blur overlay draws boxes on the steadied picture: `clip_geometry` applies the
  correction of the frame shown.


## Claude in the app

Decision record [0030](decisions/0030-claude-edits-the-open-app-through-a-local-pipe.md);
the user's view in [ux.md](ux.md#claude-in-the-app-phase-7).

- `claude_link.rs` serves `kadr-mcp`'s pipe (`kadr-app-link`, started in `lib.rs`'s
  setup on desktop only; it writes the link's key, `claude-link.key`, in the app's
  local data folder and answers `kadr-mcp`'s challenge with it, decision
  [0071](decisions/0071-the-app-proves-itself-to-kadr-mcp.md)) and runs each call
  with the app's own `KadrToolbox`:
  - tools that only read get a **snapshot** host (`SnapshotHost`): no lock held while
    a contact sheet is drawn;
  - other tools get the window's project (`AppProjectHost`) under its lock.
    `OpenProject` implements `kadr_tools::EditableProject`: Claude's steps go through
    `run_tool_steps` into the same `EditSession`, labelled `Claude: …`, and Claude may
    only undo or redo its own steps. Its `opening_identity` is `OpenProject::identity`,
    so Claude's blur analyses survive a rename or "save as", not a reopening;
  - `open_project` / `create_project` replace the window's project.
  - When the user opened another project since Claude's last call, the ids Claude
    read belong to the previous one (`claude_link/project_switch.rs`): a tool that
    changes the project is refused once, naming the project now open, and a tool
    that only reads runs with a note saying which project it read. The same file
    opened again, or the same opening renamed, is the same project. Each request
    names the project of Claude's previous calls (`expected_project_file`), so the
    check also holds after the app was started again on another project, and when
    the previous calls ran on the project file while the app was closed; the app's
    own memory serves requests that name none.
- After a call (or when a blur analysis ends, checked every second), the back end
  emits `claude-changed-project` with the view, the step and the clips that changed
  (`OpenProject::take_clips_changed_by_claude`). `lib/state/claude.svelte.ts` shows it,
  outlines the clips (`TimelineClip`, class `changed-by-claude`) and offers Undo.
  That Undo (`editor.undoActionFor`) hides once the view's revision moved on, and
  sends the notice's revision with `undo`: the back end refuses (`undoStepNotLast`)
  when a step came on top meanwhile, so it never undoes the person's own edit. The
  notices of a stabilisation or a blur added when its analysis ends offer the same
  Undo, as other steps may come on top, or another project open, within their 8 s.
  So does every notice announcing the person's own edit (clips deleted, silences
  removed, format adopted, transitions put at cuts, subtitles imported or
  transcribed), with the view its answer brought (`EditResponse.view`), never the
  view shown when it is clicked: Claude's change may come on top meanwhile.
- Locks are always taken toolbox first, then project.

![Claude split a clip through kadr-mcp: the notice with Undo, the two parts outlined](screenshots/desktop-claude-changed.jpg)
- Trying it without Claude Desktop: the scratch MCP client used while building it
  spawned `kadr-mcp` with `KADR_APP_LINK_ADDRESS` set to the app's pipe; set the same
  variable for both (from PowerShell: Git Bash rewrites `\\.\pipe\…` values).

### Connect to Claude

Decision record [0031](decisions/0031-claude-access-settings-file.md); the user's
view in [ux.md](ux.md#connecting-claude-settings--claude).

- The allowed folders live in `claude-access.json`, in the app's configuration
  folder (`kadr_tools::claude_access`: load, atomic save, add, remove, union with the
  `--allowed-folder` arguments). `kadr-mcp --kadr-settings <file>` reads it before
  every call; `claude_link.rs` uses the same union for the calls it runs.
- `claude_setup.rs`:
  - finds `kadr-mcp` next to the app's program (`target/debug`, `target/release`,
    or the installed folder);
  - finds Claude Desktop's configuration: `%APPDATA%\Claude`, the Store package
    folders and `%LOCALAPPDATA%\Claude-Data\*` on Windows, the usual places on macOS
    and Linux;
  - tells *connected*, *not connected*, *another Kadr* and *unreadable* apart;
  - writes only the `kadr` entry (the command and `--kadr-settings`), atomically,
    with a `.kadr-backup` of the previous file, and never touches a file that is not
    valid JSON.
- `commands/claude_commands.rs` exposes it to `ClaudeDialog.svelte` (Settings →
  *Connecter à Claude…*).

### Shipping `kadr-mcp` with the app

Decision record [0032](decisions/0032-installer-ships-kadr-mcp-as-a-sidecar.md).
The installers put `kadr-mcp` next to the app's program (`kadr-mcp.exe` beside
`kadr.exe` on Windows), so *Connect to Claude* works right after a normal install.

- `npm run package` is `tauri build --config src-tauri/tauri.bundle.conf.json`. That
  configuration is used only to package: it adds `kadr-mcp` as a Tauri sidecar
  (`bundle.externalBin`) and, before the app is built,
  `scripts/prepare-kadr-mcp-sidecar.mjs` (`npm run build:kadr-mcp`) builds `kadr-mcp`
  for Tauri's target and profile and copies it to
  `src-tauri/binaries/kadr-mcp-<target triple>[.exe]` (ignored by git). The
  installers drop the triple.
- `externalBin` stays out of `tauri.conf.json`: `tauri-build` checks and copies every
  sidecar when the crate compiles, so plain `cargo` commands, CI and `tauri dev`
  would fail on a fresh checkout. `npm run tauri build` without that configuration
  makes installers **without** `kadr-mcp`.
- Quit Claude Desktop before packaging or updating Kadr: a running `kadr-mcp` cannot
  be replaced.
- To check an installer without installing it, unpack the MSI into a temporary
  folder: `msiexec /a <file>.msi /qn TARGETDIR=<folder>`; `kadr-mcp.exe` is next to
  `kadr.exe`.

## Adding an edit

1. Add a variant to `EditRequest` in `editing.rs` (`crates/kadr-app-backend`,
   shared with the mobile app), with a test, and a branch in
   `apply_edit_request` that runs `kadr-core` commands inside one transaction whose
   label is a key (`"splitClip"`).
   A request that changes some settings of a group (a title's style, say) names
   only those, as `Option` fields, and the back end applies them to the project
   as it is then: never send values the user did not change.
2. Add the same shape to `EditRequest` in `src/lib/api/types.ts`.
3. Add `undo.<label>` to both message files.
4. Call `editor.edit({ type: "…", … })` from the component. Edits, undo and redo
   go to the back end **one at a time, in the order they were made**
   (`editor.svelte.ts`, `inOrder`): Tauri runs commands on a pool of threads, so
   two requests sent together could otherwise be applied in either order. They
   carry the `openingIdentity` of the view they were made on: when Claude opened
   another project meanwhile, the back end refuses them (`projectChanged`) rather
   than apply their clip ids to it, and `acceptView` ignores views of a project left
   since (only `showProject` changes the project shown). "Made on" is when the
   gesture started, not when it was sent: an inspector (and each of its fields, the
   blur, subtitle, transition and stabilisation sections, the silence dialog) keeps
   the `openingIdentity` it was created with and passes it to
   `editor.edit(request, openingIdentity)`, and finds its clip with
   `editor.clipOfOpening`; a timeline drag keeps the one of its press. A field
   committing as the inspector closes after Claude opened another project is then
   refused, rather than sent with the new project's identity. A single click (the
   timeline's **+** at a cut, the project inspector's transition buttons) is sent at
   once, to the project shown, which it was made on.

An edit that must read a file first (importing media, choosing a LUT) gets its own
command: it reads the file in `spawn_blocking`, then applies its `EditRequest`
through `open_project.edit`. The front end sends it through the same queue
(`editor.chooseLutFile` uses `applyChange`, like `edit`), with the opening the
inspector was made on: `choose_clip_lut_file` checks it before reading the file
and again before the edit, as Claude may open another project while the file dialog
is open. The file's path is filled
by the back end after reading it (`#[serde(skip_deserializing)]`), never taken from
the front end's JSON.

## Languages

`t("key", { name })` returns the text in the current language. The language follows
the system (French if it is French, English otherwise) until the user picks one in
the settings. Default track names from the engine ("Video 2") and undo labels are
translated on display; error codes from the back end map to `error.<code>` texts.

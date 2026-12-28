# Status, and how to resume

Last updated: **2026-12-28**, on the laptop: the sound of a YouTube video from its link,
just below. Before that: 2026-12-25, on the desktop PC: the speed work and the features of
the night. Before that: 2026-12-24, on the laptop: the owner accepted the redesigned
editor on their phone ("the APK works very well"), once decisions 0073 and 0074 had ended the
decoder error, the wait and the grain they saw with 22 videos in 4K HDR. What they still
missed is phase 9u: clicks that are felt and edges that hold on the timeline (decision
0148), and the preview zoomed to place a blur (decision 0149).
Before that: 2026-12-10, with phase 9c (the Tauri Android trial, #39)
and the start of phase 8, part 2 (CapCut-level features); 2026-12-04, with the review
fixes of phases 7 and 8 (#36).

This page says where every phase stands and how to pick the work up on another
computer. Each open pull request starts with a **"Status for resuming"** section,
which is more detailed and is the reference for its phase.

## The sound of a YouTube video from its link (asked for on 2026-12-28)

The owner asked that a YouTube link given to Kadr become an MP3 file. They chose the
computer first, then the phone, in two pull requests, and allowed Kadr to download yt-dlp
and QuickJS-ng once, after asking its user ([decision
0161](decisions/0161-the-sound-of-a-youtube-link.md)).

- **On the computer:** the *Sounds* tab, or Ctrl+V anywhere in the editor
  ([ux.md](ux.md#music-and-sounds-found-on-the-internet)).
- **On the phone: to do**, in its *Music* sheet. yt-dlp does not run on Android as it is.
  The library in view is [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor)
  (GPL-3.0, Java, 0.27.2), which the Android app would call from Kotlin: about 6 MB with
  what it needs, from jitpack.io and Maven Central. Below Android 13 it also needs
  Google's `desugar_jdk_libs_nio`. Ask the owner before fetching them. `kadr_engine::sound_conversion` already works with
  Android's codecs, and `SoundLanding` (`sound_search.rs`) takes the file from there.

## Resuming from 2026-12-25

The owner asked on 2026-12-24 for Kadr to be made as fast as possible, then, on the night
of 2026-12-25, for improvements chosen and coded without asking them. **A feature the
owner does not like is removed on their word**: each has its own pull request, whose
record says what it touches.

| Work | Pull request | Record |
|---|---|---|
| Edits answered at once, long timelines, opening a project | [#89](https://github.com/noasman971/kadr/pull/89) | [0076](decisions/0076-edits-answered-at-once.md) |
| Overlays on the phone | [#90](https://github.com/noasman971/kadr/pull/90) | [0157](decisions/0157-overlays-on-the-phone.md) |
| Sound search on the computer (*Sounds* tab) | [#91](https://github.com/noasman971/kadr/pull/91) | [0156](decisions/0156-music-and-sound-search.md) |
| Nothing is made twice: silences, thumbnails, waveforms, the first sound of Play | [#92](https://github.com/noasman971/kadr/pull/92) | [0077](decisions/0077-nothing-is-made-twice.md) |
| Sound search on the phone (*Music*) | [#93](https://github.com/noasman971/kadr/pull/93) | 0156 |
| Transitions and texts as moving tiles on the computer | [#94](https://github.com/noasman971/kadr/pull/94) | 0154, 0155 |
| Placing with the mouse in the computer's preview | [#95](https://github.com/noasman971/kadr/pull/95) | [0159](decisions/0159-placing-in-the-preview.md) |
| Stabilisation and face tracking prepared ahead | [#96](https://github.com/noasman971/kadr/pull/96) | [0079](decisions/0079-analyses-made-ready-ahead-on-other-threads.md) |
| The phone waits less (Play, timeline, encoder) | [#97](https://github.com/noasman971/kadr/pull/97) | [0127](decisions/0127-the-phone-waits-less.md) |
| Twelve ready-made looks, on both | [#98](https://github.com/noasman971/kadr/pull/98) | [0158](decisions/0158-ready-looks.md) |
| Exports on several threads | [#99](https://github.com/noasman971/kadr/pull/99) | [0075](decisions/0075-exports-on-several-threads.md) |
| Videos, sounds and proxies read and written faster | [#100](https://github.com/noasman971/kadr/pull/100) | [0078](decisions/0078-reading-and-writing-files-faster.md) |
| Clips cut in `.mpg` files export with their sound | [#101](https://github.com/noasman971/kadr/pull/101) | |

All of it is in `main`. An installer for the computer and an APK for the phone were made
from it on the desktop PC. The installer's Kadr was tried there (a project, playback, the
new tabs, a sound search, an export), and the phone's own APK on an emulator (a project, a
cut, a video on top, a look, a sound search, an export). **The APK carries the desktop
PC's key**: sign it again on the laptop, whose key the owner's phone knows, and never
uninstall Kadr from the phone.

**Measured again with everything together**, the program of before and the new one in
turn, on a PC that other programs kept busy (the better of two runs; one run for the
analyses):

| What | Before | After |
|---|---|---|
| Export of 100 cuts | 41.4 s | 6.9 s |
| Export with a blur | 19.5 s | 5.5 s |
| Stabilisation of 60 s of 1080p | 47.3 s | 10.7 s |
| Tracking, 1080p benchmark | 6.0 s | 3.9 s |
| Export of 20 s of 4K in 1080p | 12.0 s | 8.5 s |
| Export with titles | 12.9 s | 10.6 s |
| Export of one 1080p video, 60 s | 26.7 s | 25.9 s |

Jumps to an exact frame of an original, and playback of a 4K original, are no quicker. The
double speed measured earlier for one 1080p video alone did not come back in this sitting:
measure it again on a quiet computer.

**Not checked yet**, for want of a phone and of the owner's word on downloads:

- nothing of this ran on a real phone, only on the emulator. The first export there says in the log where its
  time goes (`adb logcat -s Kadr`, docs/android.md);
- no sound was downloaded from the real sites: the searches ran on them, the download and
  the *+* button on a server of our own;
- the looks were judged on landscapes and drawn faces, never on a video of a person.

**The owner's choices still open:** speech recognition on the graphics card, exports
through the phone's GPU. Copying the unchanged parts of a video without encoding them again
was asked for the same day: see below.

### Exports that copy what is not edited (asked for on 2026-12-25)

A choice in both apps' export panels, off at first ([decision
0160](decisions/0160-copying-what-is-not-edited.md)): the parts of the videos nothing
changes are copied, the rest is encoded. Measures are in
[media-and-export.md](media-and-export.md#copying-what-is-not-edited).

**Not checked, for want of the devices:** the files in QuickTime and on an iPhone, and the
copy on a real phone (the media and engine tests of the copies pass on the emulator).

**To resume:** the time left is mostly the sound's encoding, which waits for its turn in the
thread that writes the pictures; give it a thread of its own (the ordinary export gains from
it too), then open the GPU while the copies are planned.

## Resuming from 2026-12-24

Phase 9u's two pull requests (`feat/mobile-magnet-and-haptics`, then
`feat/mobile-blur-zoom`) hold all the work that is not in `main`; once they are merged,
none is left. The next step is the owner's, on their phone: trying the APK of 2026-12-24.
The branch
`handoff/session-2026-12-23` (`handoff/README.md`) has the session's notes: how to
install that APK from the laptop, what was and was not checked, what waits for the
owner, and the scripts that drive the emulator. It is never merged.

**Never uninstall Kadr from the owner's phone: its projects would be lost.** Each
computer signs with its own debug key (`scripts/run-android-trial.ps1` makes one when the
computer has none), and Android only updates an app with the same key. Since 2026-12-23
the script stops when the signatures differ; a copy of it from before uninstalls the app.
An APK built on another computer than the phone's is
first signed again (`handoff/scripts/resign-apk.ps1` on that branch). The projects are
copied to the computer before that: once the new Kadr has saved one (file format 15), the
old one cannot open it.

## Work in progress on 2026-12-22

Phases 8a–8l, 8n and 9a–9d are merged, and so is `kadr-mcp` in the desktop installers
(#40, phase 7's last piece). Work runs in parallel sessions, at most three building
at once (memory), each ending in its own pull request into `main`:

| Work | State |
|---|---|
| 8k, sound basics | Merged (#46) |
| 8m, clip operations | Merged (#49) |
| 8n, export formats | Merged (#47); owner's check below |
| 8o, picture | Merged (#50) |
| 8p, audio effects and rhythm | Merged (#48) |
| 8q, time | Merged (#51) |
| 9e, quick jumps on Android (proxies made with MediaCodec) | Merged (#53); then the owner's phone run (see "Phase 9") |
| 9f, the mobile editor's first slice | Merged (#54, #55); then the owner's phone (see "Phase 9") |
| 9g, the mobile editor's second slice | Merged: sound while playing (#56), the export into the gallery (#57) and thumbnails on the timeline (#58); then the owner's phone (see "Phase 9") |
| 9h, speech recognition and MP3 on Android | Merged: the engine part (#59, whisper.cpp built with the NDK, automatic subtitles and MP3 export checked on the emulator) and the mobile interface for them (#60, the subtitles sheet asking before any model download, the export of the sound alone, `libc++_shared.so` in the APK, checked on the emulator); then the owner's phone (see "Phase 9") |
| 9i, subtitle cues on the mobile timeline | Merged (#61): subtitle lanes above the main track, cues selected, moved, cut, deleted and their words changed by touch, checked on the emulator; then the owner's phone (see "Phase 9") |
| 9j, blur by tracking on the phone | Merged (#67, decision 0140): the blur's background work moved into `kadr-app-backend`, the box drawn with a finger on the preview and followed through the clip, the blurs' sheet, the moments to check on the touch timeline, and tools that follow the selection; checked on the API 36 emulator with real touches (a box followed and corrected, 3.7 px from the truth on average, the export blurred where the pattern moves); the first of the mobile catch-up slices 9j–9r (below) |
| 9k, media, photos and music on the phone | Merged (#69, decision 0141): *Add* inserts a video or a photo at the main track's cut nearest the playhead (`InsertTimeInTrack`), *Music* adds a sound on a sound lane where it moves, trims, splits and goes, a long press reorders the main track (`MoveClipInTrackOrder`), a speaker mutes everything, and photos stored on their side or in HEIC are copied upright as JPEG; checked on the API 36 emulator with real touches (a photo and a video added, the photo moved first, an MP3 moved and trimmed, the export's tones and pictures where they belong, every step undone one at a time) |
| 9l, titles on the phone | Merged (#68, decision 0150): *Text* adds a title at the playhead, title lanes on the touch timeline (selected, trimmed, moved), the title moved with one finger and pinched with two on the preview (`setClipValues`, one undo step), its words, built-in looks, colour, size and bold, and its entry and exit animations; checked on the API 36 emulator with real touches (a title added, moved, pinched, styled, animated and moved along its lane, the export showing it) |
| 9o, transitions on the phone | Merged (#70, decision 0151): a mark on each cut of the touch timeline opens the cut's transition, as does *Transition* with a clip selected; fade, slide, zoom, the direction, the duration, *Apply to every cut* and *Remove*, with the desktop's edits; checked on the API 36 emulator with real touches (fade, slide, zoom, the duration dragged, every cut, the export zooming at the cut) |
| 9p, format and export on the phone | Merged (#71, decision 0152): *Format* sets the project's shape, background colour and frame rate; the export sheet chooses the video, the sound, a GIF or a picture, a video's resolution (480p to 4K), frame rate, quality and HEVC when the phone writes it, with `get_export_formats` and the choices checked by `check_file_export` before the export starts; checked on the API 36 emulator with real touches (shapes, background, frame rate, a 1080p 50 fps video, a GIF, a PNG, and a 4K and an HEVC export refused by the emulator's encoders with their reasons) |
| 9m, a clip's sound and speed on the phone | Merged (#72, decision 0142): *Sound* (volume, fades, five voices and their effects, the loudness evened out in the background, the sound extracted onto a lane) and *Speed* (0.5× to 3×, a slider from 0.1× to 16×, five speed curves, backwards, the pitch kept or not), the main track's later clips following a new length in the same undo step (`RemoveTimeFromTrack`); checked on the API 36 emulator with real touches (2× without the pitch kept plays 880 Hz, a reversed clip's frames come last to first, the evened-out clip measures −14.0 LUFS, every step undone one at a time) |
| 9q, subtitles by hand, silences and beats on the phone | Merged (#74, decision 0143): *Subtitles* adds a cue at the playhead or imports an `.srt` file (Android's document picker), a cue's *Style* (size, colour, bold, outline or box, top or bottom, capitals), and the *Sound* sheet's silences cut out and beats marked on the touch timeline (`silence_search` and `beat_jobs` moved into `kadr-app-backend`); checked on the API 36 emulator with real touches (one silence cut to a 0.2 s pause, 15 beats at 120 BPM, three imported cues at the file's times, the styled cue drawn in the export, every step undone) |
| 9n, a clip's picture on the phone | Merged (#73, decision 0153): *Picture* sets a clip's colour (four sliders, the rest under *Advanced*), a `.cube` look from the phone's files, mirror, quarter turn and crop by dragging its edges on the preview, background, chroma key (with a colour tapped on the picture), blend mode and stabilisation (its job moved into `kadr-app-backend`); a selected clip is moved and pinched on the preview; a long press on a clip opens Duplicate, Freeze frame, Replace and Mirror |
| 9r, keyframes and projects on the phone | Merged (#75, decision 0144): a diamond and two arrows beside the play button key the selection's picture or a sound's volume, *Curve* eases them, the touch timeline marks them; the home screen renames and deletes projects; Android 9 asks for the storage permission at the first export (compiled, not run: no Android 9 here); checked on the API 36 emulator with real touches (the exported picture within a pixel of the curve, the sound within 0.5 %) |
| 9s, one dark look for the phone | Merged (#76, decision 0145), the owner's choice of 2026-12-21 ("dark, in the manner of CapCut"): neutral greys on every screen, white for what is chosen, the preview shrunk above an open sheet instead of hidden, a way back at the start of the tool row, switches, and each project's first picture on the home screen. No feature changes |
| 9t, the phone's editor redesigned after the owner's trial of 2026-12-22 | Merged (#78 to #81). Several videos at once and a quick opening (decision 0146); HDR videos in their right colours, and Android's software decoder when the phone's gives no picture (0072); thirty-three transitions that never freeze a picture (0154, file format 14); 33 text templates, letter animations and loops, 33 more font families and one text sheet (0155, file format 15); a calmer editor and home screen, guides that tick, edits shown under the finger, waveforms, the back button (0147); an export panel with stepped sliders; then a second pass of fixes on all of it. Checked on the API 36 emulator with real touches (the list is in "Phase 9"). Accepted by the owner on their phone on 2026-12-23, after decisions 0073 and 0074 |
| 9u, what the owner missed in it | Vibrations that are felt and edges that hold on each other on the timeline (decision 0148), the preview zoomed with two fingers while a box to blur is placed (decision 0149), a small title moved by its middle. Checked on the API 36 emulator with real touches; how the clicks feel is the owner's to say |

**Waiting for the owner:** the end test of phase 7 (then `v0.8.0`), the checks of
8h and 8i before phase 8 is validated (then `v0.9.0`). The phone run of the Tauri
trial is done: the owner accepted decision 0044 on 2026-12-11 (see "Phase 9").
Next, the trial with proxies (9e, merged) and the redesigned mobile editor (9t) on the
owner's phone, once the APK is installed by hand over the old one, never after
uninstalling it (that erases the projects):
`.\scripts\run-android-trial.ps1 -Serial <phone> -Abi arm64-v8a -SkipInstall`. For
the colours the owner found wrong: their videos are HDR (HEVC with 10 bits, PQ), so
decision 0072 applies to them; whether they now look right is the owner's to say.

**The owner's decisions of 2026-12-10:**

- **CapCut-level features, lots 1 and 2, are approved** (phase 8, part 2, below):
  features without AI, after an inventory of what Kadr already had.
- **Lot 3, the features that need AI** (voice isolation and enhancement,
  background removal, automatic reframe, video quality enhancement, text to
  speech), waits for the owner's choice, feature by feature. If approved, each runs
  on the computer with a model downloaded once with consent, like the automatic
  subtitles; nothing goes to a cloud service. Cloud projects and generative AI are
  ruled out by the specification's principles (everything local, nothing sent).
- **Auto-merge without asking:** Claude turns on auto-merge on every pull request
  it opens (CLAUDE.md, "Merging").

**The owner's decisions of 2026-11-27 that are written nowhere else:**

- **Work faster.** Keep the tests, the quality benchmarks, CI and the end-of-phase
  checklist. Write the code directly rather than through large multi-agent
  workflows, review once before the pull request, and move non-essential polish to
  "Later steps".
- **Automatic subtitles are approved**, as their own pull request after 8g: speech
  recognition on the computer with whisper.cpp through a Rust binding, the model
  downloaded on demand and never shipped, nothing sent anywhere. 8g was asked to keep
  one function from (start, end, text) cues to the subtitle track and one command
  that inserts a batch of cues. Building whisper.cpp needs CMake on the `PATH`:
  `winget install Kitware.CMake` (Visual Studio Build Tools ship one, but not on the
  `PATH`); add it to `scripts/setup-windows.ps1`. Use the next free decision record
  number (0057).
- **Phase 9 (Android) resumes only after all of phase 8**, automatic subtitles
  included. It starts with a half-day trial: a minimal Tauri 2 Android app showing
  the engine's preview frames, measured on the owner's phone. If it is not smooth,
  the mobile interface moves to Flutter with `flutter_rust_bridge` (or Kotlin) on the
  same engine.
- **A friend of the owner with a Mac may contribute to phase 10 (iOS).** The owner
  has the prompt to give them. Decision records 0060–0069 are reserved for phase 10.
  The owner reviews and merges that contributor's pull requests; Claude never does.
  Open question for the owner: Kadr is GPL, which is widely considered incompatible
  with the App Store, so outside contributions may need a contributor agreement
  first.
- **Auto-merge is allowed on the repository** (`gh pr merge --auto --merge`), for
  the pull requests Claude opened with the owner.

**Disk space limits parallel work.** The laptop's disk was nearly full on
2026-11-27 (about 8 GB free, build folders taking about 150 GB). On the desktop PC
on 2026-12-10, C: fell to 14 GB free with three sessions building, one of them
reaching 40 GB in an hour. **Build folders on the desktop PC now go on D:**
(`D:/kadr-build/<session>`, the owner's choice, 220 GB free). A session's build
folder is deleted as soon as its pull request is merged, without asking the owner
(their instruction of 2026-12-10).

## Resuming on another computer

1. **Install the tools.** In PowerShell, from a copy of the repository:

   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts/setup-windows.ps1
   ```

   It checks everything and prints the `winget` command for what is missing:
   - Visual Studio Build Tools;
   - Rust (rustup);
   - Git;
   - the FFmpeg command line (Gyan);
   - LLVM (libclang);
   - the FFmpeg 9 "shared" development files (`winget install BtbN.FFmpeg.GPL.Shared.9.0`),
     with the user variable `FFMPEG_DIR` pointing to the folder that holds `include\`
     and `lib\`, and that folder's `bin\` on the `PATH` (see `README.md`, "FFmpeg
     development files");
   - Node.js 20.19 or newer, for the desktop app.

   The Android tools are only needed for phase 9 (see its pull request). If the
   Claude app was open while the tools were installed, restart it, or its sessions
   keep the old `PATH` (CLAUDE.md, "Pitfalls").
2. **Get the latest work.** In an existing copy: `git switch main`, `git pull`, then
   `git fetch --prune --tags`. Otherwise clone it, preferably outside another Git
   repository and outside OneDrive:

   ```powershell
   git clone https://github.com/noasman971/kadr.git
   ```

3. **Check the build:**
   1. `cargo build --workspace`;
   2. `powershell -ExecutionPolicy Bypass -File scripts/generate-test-fixtures.ps1`;
   3. `cargo test --workspace`;
   4. for the app, from `apps/desktop`: `npm ci`, then `npm run tauri dev`.

   The first build takes several minutes.
4. **Open the folder in Claude Code.** `CLAUDE.md` is read automatically. Start one
   session per phase to continue, with the prompt given in that phase's section
   below.
5. **Keep two or three sessions at most at the same time**, and limit each build:
   `$env:CARGO_BUILD_JOBS=4` in PowerShell, or `export CARGO_BUILD_JOBS=4` in Git
   Bash. Each session's build folder grows to 10–30 GB: watch the free disk space.

## Phases at a glance

| Phase | State | Branch / pull request | Next step |
|---|---|---|---|
| 0–3 | Done, validated, tagged `v0.1.0`–`v0.4.0` | `main` | — |
| 4. Tracking and blur | Done, tagged `v0.5.0` | `main` (#7, #8) | — (owner's real-video test still to do) |
| 5. MCP server | Done, tagged `v0.6.0` | `main` (#9) | — (owner's Claude Desktop test still to do) |
| 6. Desktop app | Done, tagged `v0.7.0` | `main` (#6, #10, #14, #15, #16; fix #18 after the tag) | — (owner's edit-and-export test still to do) |
| 7. Blur and Claude in the app | 7a–7e merged (#17, #19, #20, #21, #24), blur inspector fix merged (#25); review fixes of phases 7 and 8 in #36 | `main`, `fix/phase-7-8-review` (#36) | The owner's end test |
| 8. Features | 8a–8i merged (#11, #23, #27, #30, #28, #31, #29, #34, #38); review fixes of phases 7 and 8 merged (#36). Part 2 (CapCut-level features, started 2026-12-10): 8j (title animations, project format, export sizes, `set_track`) merged (#43), 8k (sound basics) merged (#46), 8l (title styling) merged (#44), 8n (export formats) merged (#47), 8m (clip operations) merged (#49), 8o (picture) merged (#50), 8p (audio effects and rhythm) merged (#48), 8q (time) merged (#51): part 2 is all merged | `main`; one branch and pull request per part 2 sub-phase | Owner: check 8h and 8i. Part 2: see "Phase 8, part 2". The owner decides whether `v0.9.0` waits for part 2 |
| 9. Android | **In progress again** (resumed by the owner on 2026-12-04). 9a (refreshed after the phase 8 merge: speech left out of Android, decision 0043) and 9b (passes its device tests on the API 36 emulator) merged (#12); 9c, the Tauri trial, measured on the emulator, then on the owner's phone: playback smooth at every depth, scrubbing too slow because of the engine's jumps; decision 0044 accepted on 2026-12-11, the interface stays in Tauri; 9d, the engine's tests (export, tracked blur, preview, rotation) pass on the API 36 emulator through MediaCodec (decision 0045); 9e, proxies made with MediaCodec (decision 0046), cut scrubbing's p95 on the emulator from 1.0–1.2 s to 0.11–0.23 s; 9f, the mobile editor's first slice (decision 0047): the shared editing layer, then open, cut and export by touch, checked on the emulator; 9h, speech recognition and MP3 on Android (decisions 0125 and 0126), the engine part (#59) and the mobile interface for them (#60, the subtitles sheet and the MP3 export) checked on the emulator and merged; 9g, sound, gallery and thumbnails, 9i, subtitle cues, 9j to 9s, the mobile catch-up and its dark look, and 9t, the redesign: all merged, checked on the emulator | `main` ([#12](https://github.com/noasman971/kadr/pull/12), [#39](https://github.com/noasman971/kadr/pull/39), [#42](https://github.com/noasman971/kadr/pull/42), [#53](https://github.com/noasman971/kadr/pull/53), [#54](https://github.com/noasman971/kadr/pull/54)); the later ones in the table above | The APK of 2026-12-23 on the owner's phone (see the top of this page), the trial with proxies there, `scripts/run-android-tests.ps1 -Abi arm64-v8a` on the phone; 9b and 9d on Android 9 and 10 (docs/android.md, "What is left") |
| 10. iOS | Needs a Mac | — | — |

Versions are tagged in phase order, each after the owner validates the phase:
`v0.8.0` for phase 7, `v0.9.0` for phase 8, and so on. `v0.5.0` and `v0.6.0` point to
the same commit (the merge of #8): phase 5 was finished first, but tags follow the
phase order. `v0.7.0` points to the merge of #16.

## Phases 4, 5 and 6: done

Tagged on 2026-11-27 at the owner's request. The real tests the specification
describes have **not** been done by the owner yet; they are the first thing to try
on the laptop:

- **Phase 4:** `kadr-cli blur <video with a face> --at <seconds> --rect x,y,w,h -o out.mp4 --debug`,
  then watch the debug video. On the 60 s benchmark the mean centre error is 2 px
  (`docs/tracking-and-blur.md`).
- **Phase 5:** build `kadr-mcp` in release, add it to Claude Desktop (README,
  "Editing with Claude"), and ask for a simple edit and an export.
- **Phase 6:** in the app (`npm run tauri dev`), a real edit: import, cut, titles,
  inspector, export.

Fixes found after the tags, both merged: inspector changes lost when it closes (#16,
in `v0.7.0`), quick inspector changes undoing each other (#18, after it).

## Phase 7: blur and Claude in the app

- **Plan**, one branch and pull request each, merged in order:
  1. **7a, blur tools for Claude** (merged, #17): MCP tools `blur_region`
     (background analysis; with an `effect_id` it corrects a blur and re-tracks from
     there), `get_blur_status` (ranges to check), `cancel_blur`.
  2. **7b, blur in the app** (merged, #19): draw a box on the preview, tracking with
     progress and cancel, a Blur section in the inspector.
  3. **7c, checking and correcting** (merged, #20): unsure ranges on the timeline, go
     to the next one, correct the box and re-track.
  4. **7d, live link** (merged, #21): decision record 0030; `kadr-mcp` passes
     Claude's calls to the open app, which runs them on its own project; *"Claude a
     modifié le projet"* notice; file mode when the app is closed.
  5. **7e, Connect to Claude** (merged, #24): decision record 0031; Settings →
     Claude writes the Claude Desktop configuration and manages the allowed folders,
     read by `kadr-mcp --kadr-settings` before every call. Docs in the README,
     `docs/mcp-server.md`, `docs/ux.md` and `docs/desktop-app.md`.
- **Fix merged:** #25: the inspector's Blur section had the race #18 fixed for the
  other settings (two quick changes, the second undoing the first). Blur requests now
  name only what changes.
- **Review fixes** (#36, branch `fix/phase-7-8-review`, one commit per finding; the
  list is in the CHANGELOG's *Fixed* and *Security*). What changes for phase 7:
  - `kadr-mcp` sends Claude's calls only to an app that proves itself with the key
    it keeps in `claude-link.key` (decision record 0071, link protocol 2):
    `kadr-mcp` and the app must come from the same version, as the end test below
    builds them;
  - after the user opens another project, a tool that changes the project is
    refused once, naming the project now open;
  - Claude's blur results follow the project's opening (kept by a rename, not by a
    reopening) and are refused when their clip was cut meanwhile;
  - in file mode, `kadr-mcp` never saves over or reads an old copy of a file the app
    changed, and stops its own analyses once calls go to the app;
  - second review: each request names the project of Claude's previous calls (the
    app refuses a change on another one, even after a restart); a pipe that cannot
    be opened, or a listener without a key file, leaves the call on the file; the
    app's listener has a time limit per client and survives failed connections;
    the app's blur tool refuses a result whose clip was cut meanwhile; unsure
    tracking under a neighbour's transition is reported and correctable; inspector
    fields, drags and LUT choices name the project they were made on;
  - later rounds: the app's blur and stabilisation starts name their project, and
    every notice's *Undo* undoes only its own step; frames a blur never analysed
    (shown later by a transition or a longer clip) are drawn, hidden and reported
    as lost, in the app, to Claude and in the export.
- **Next step: the owner's end test**, once #36 is merged. Its steps, in French, are
  below. After it, the owner validates phase 7, and it is tagged `v0.8.0`.
- **Installer** (decision record 0032): `npm run package` (in `apps/desktop`) makes
  installers that put `kadr-mcp` next to the app, so *Connect to Claude* works after
  a normal install. Checked by unpacking the MSI, not by installing it.
- **Not done yet (not blocking):** the Connect screen's native pickers were not
  clicked by a person; macOS / Linux configuration paths are untested.

### End test of phase 7 (for the owner, in French)

1. Quitter Claude Desktop, puis construire l'installateur depuis `apps/desktop` :
   `npm ci`, puis `npm run package` (il construit `kadr-mcp` avec l'app). Installer
   Kadr avec `release\bundle\nsis\Kadr_0.1.0_x64-setup.exe`, dans le dossier de
   compilation : `kadr-mcp.exe` est installé à côté de `kadr.exe`.
2. Lancer Kadr installé, ouvrir **Paramètres → Claude →
   Connecter à Claude…**, ajouter le dossier qui contient `interview.mp4` (une vidéo
   avec deux personnes) et celui des exports, puis **Connecter Kadr à Claude
   Desktop**.
3. Quitter complètement Claude Desktop (aussi depuis l'icône près de l'horloge), le
   rouvrir, et dans une nouvelle conversation, avec l'app Kadr ouverte : *« floute le
   visage de la personne à gauche dans interview.mp4 et exporte pour TikTok »*.
4. Vérifier : Claude regarde une image, donne le rectangle, le suivi tourne dans
   l'app (le flou apparaît, avec *« Claude a modifié le projet »*), Claude vérifie
   les moments incertains, et la vidéo exportée (1080 × 1920) garde le visage flouté
   du début à la fin.
- **Done when** the owner says in Claude Desktop *« floute le visage de la personne
  à gauche dans interview.mp4 et exporte pour TikTok »* and it works.
- Decision records 0030–0039 are reserved for phase 7.
- **Resume with:** *"Resume phase 7 of Kadr: read CLAUDE.md, docs/status.md and the
  'Status for resuming' section of the latest phase 7 pull request, then continue
  with its next step."*

## Phase 8: features

- One pull request per feature. The owner is asked in one line before each one
  starts (the specification requires it).
- **8a, transitions and text animations** (merged, #11): entry and exit transitions
  (fade, slide, zoom) and text animations (fade, slide, pop, type-on, word by word),
  file format 2 with a migration, decision record 0050.
- **8b, silence removal** (merged, #23): the core command removing parts of a clip and
  closing the gaps, the engine's plan, the MCP tool `remove_silences`, `kadr-cli
  remove-silences` and the desktop app part (decision record 0051). Merging it with
  phases 7d and 7e needed one fix: tools now receive a `ToolCall`, not the
  `KadrToolbox`.
- **8c, colour grading with `.cube` LUTs** (merged, #27):
  - the `color_lut` effect (file format 3);
  - the parser and the CPU/GPU application in `kadr-render`;
  - reading and caching in the engine (a LUT that cannot be read is skipped with an
    export warning);
  - Claude's `add_color_lut`;
  - the inspector's LUT row;
  - `kadr-cli assemble --lut`;
  - decision record 0052.

  Not tried by a person yet: the inspector's native picker, and a real LUT from
  Resolve on a real video (the tests use small generated tables). Owner's check:
  `kadr-cli assemble -o graded.kadr --lut <a .cube> <a video>`, then
  `kadr-cli render graded.kadr graded.mp4`, or the inspector's Colour section.
- **8e, editable keyframes with curves** (#28, decision record 0054, file format 4):
  - core: the curves ease in, ease out and cubic Bézier (handles kept from 0 to 1),
    `MoveKeyframe`;
  - the app: a diamond per setting in the inspector adds or removes a keyframe at
    the playhead, the field sets the value at the playhead, a lane per animated
    value moves keyframes, the *Curve* menu and a small curve editor change the
    curve; diamonds on the timeline clip;
  - Claude's `set_keyframes`.

  Owner's check, in French: *sélectionner un titre, mettre la tête de lecture à son
  début, cliquer sur ◇ devant Position X et Opacité, mettre l'opacité à 0 et la
  position X à −600 ; avancer d'une seconde, remettre l'opacité à 100 % et la
  position X à 0 ; choisir « Arrivée en douceur » dans Courbe ; lire, annuler
  (Ctrl+Z), rétablir, enregistrer, rouvrir, exporter.*
- **8f, automatic proxies for heavy videos** (#31, decision record 0055):
  - the rule, the proxy format (1080p H.264 `fastdecode`, a keyframe every 5
    frames, 4 slices, same frame times, no sound) and the cache outside projects,
    in `kadr-media` and `kadr-engine::proxies`. Since the review fixes (#36, proxy
    format 3), videos that may be transparent get no proxy (it would be opaque),
    and RGB sources are converted with the export's BT.709 matrix;
  - the preview and thumbnails read proxies; the export, Claude's pictures and the
    blur analysis never do; nothing goes into `.kadr` files;
  - the preview composes large canvases at a half or a quarter of their size;
  - the app makes proxies in the background on import, with progress, stop, again,
    a setting and *Delete the proxies*.
  
  Owner's check: import a 4K video (`scripts/generate-proxy-benchmark.ps1` makes
  two), watch the tile go from *Proxy 0 %* to *Proxy*, then scrub and play. The
  steps, in French, are in #31.
- **8g, subtitles with SRT import and editing** (#29, decision record 0056,
  [subtitles.md](subtitles.md)):
  - subtitle tracks whose cues share the track's style (file format 5);
  - a forgiving `.srt` reader with line-numbered errors, and a writer;
  - cues burned in identically by the CPU and the GPU;
  - cues follow the timeline, and silence removal removes the same moments from
    them;
  - Claude's `import_subtitles`, `list_subtitles`, `edit_subtitles`,
    `set_subtitle_style`, `export_subtitles`;
  - the app: import, cues on the timeline, the inspector's cue and style sections,
    *Export as .srt…*;
  - `kadr-cli import-subtitles` / `export-subtitles`.

  Owner's check:
  1. In the app, Text tab, *Subtitles* → *Import* on a video's `.srt`.
  2. Fix a few cues in the inspector.
  3. Export the video, and *Export as .srt…*.
- **Review fixes** (#36, with phase 7's): besides proxies, `.srt` files whose words
  hold an arrow now import, and every `.srt` Kadr writes reads back; subtitles
  dropped with a phone video take the vertical style; the *Remove silences* dialog
  and the animated fields no longer act on a clip or a moment that changed under
  them. Stabilisation and the automatic subtitles' transcription follow the blur's
  rules for background analyses: they record the project's opening and what the
  clip shows, stop when the project changes, and stop on the file when Claude's
  calls go to the app. A stopped speech model download is kept and continued.
- **8j, title animations, project format and export sizes in the app; Claude's
  track switches** (#43, branch `feature/phase-8j-app-format-and-titles`, decision
  record 0080). The first lot of the CapCut-level features the owner asked for on
  2026-12-10 (8k to 8q follow, each in its own session and pull request):
  - the title inspector's *Animation* section (entry and exit: kind, slide
    direction, duration);
  - the project inspector: shape (16:9, 9:16, 1:1, 4:5, 4:3, 21:9) or a custom
    even size, frame rate (23.976 to 60 fps), background colour;
  - the export dialog's 480p, 720p, 1080p, 1440p (2K) and 4K in the project's
    shape, sized to the pixel (decision 0080), for Claude too (`export` presets);
  - Claude's `set_track` (mute, hide) and title animations through `add_text` /
    `edit_text`;
  - no file format change.

  Owner's check:
  1. Add a title, choose *Slide* (left) as its entry and *Fade* as its exit; play it.
  2. With nothing selected, choose the 4:5 shape, then 25 fps and a dark blue
     background; undo the three changes one by one.
  3. Export at 720p; then ask Claude: "mute the music track and make the title pop
     in".
- **8k, sound basics** (#46, branch `claude/gracious-booth-7996f9`, decision records
  0085 to 0087), in the app and for Claude:
  - **mute all sound** in one undo step (timeline toolbar, project inspector,
    `set_all_tracks_muted`), and the preview's own volume and mute, kept in the
    app's preferences, never in the project or the export;
  - **sound fades** (`Clip::sound_fades`, file format 8): fade in and out lengths
    on the clip, multiplying its volume (keyframes included), kept at the edges by
    trims and splits, played the same by the export and the preview
    (`clip_gain`), shown as ramps on the timeline; `set_sound_fades`;
  - **extract audio**: the video's sound as a clip of the same file on an audio
    track (a new one if none is free), the video silenced, one undo step
    (`ExtractClipSound`, inspector button, `extract_audio`); a video on an audio
    track has no picture (`validation.rs`), and every view calls it `audio`;
  - **loudness**: EBU R128 integrated loudness measured in Rust
    (`kadr-engine/src/loudness.rs`, works on Android), and normalising to a
    target (−14 LUFS by default) by scaling each clip's volume curve, one undo
    step, for a clip or every clip (`measure_loudness`, `normalize_loudness`;
    the inspector's *Measure* and *Normalise*, measured in the background).

  Owner's check:
  1. Put a video with speech and a music file on the timeline. In the music's
     *Sound* section, set *Fade in* to 2 s and *Fade out* to 3 s; play it, trim
     the music's start, play again.
  2. Select the video, *Extract audio*; move the new sound clip, then undo.
  3. In the project inspector, *Normalise every clip*; export, and check with
     `ffmpeg -i out.mp4 -af ebur128 -f null -` (about −14 LUFS when one clip plays
     at a time).
  4. Press *Mute all sound* in the timeline's toolbar, then lower the preview's
     own volume; ask Claude: "fade out the music over 4 seconds and bring
     everything to -16 LUFS".
- **8p, audio effects and rhythm** (#48, branch `claude/clever-cray-bca32c`, decision
  records 0110 to 0112, file format 12), in the app and for Claude:
  - **sound effects** on clips: equaliser (three bands, low and high cuts),
    echo, reverb (Freeverb), pitch shift keeping the length, and five voice
    presets (deeper, higher, robot, telephone, radio); each can be turned off
    without losing its settings. They are computed in Rust
    (`kadr-media/src/sound_processing/`) in the clip sound recipe that the
    export, the preview's mixer and the loudness measure share
    (`kadr-engine/src/clip_sound.rs`), so Android sounds the same;
  - **speed without keeping the pitch** (`MediaSegment::keeps_pitch`): the sound
    decoded at normal speed, then stretched to the clip's length like a tape;
    the resampler and WSOLA moved from the MediaCodec backend to
    `sound_processing`, which every platform uses. 8q's reverse and speed
    curves go through the same recipe; a speed curve always keeps the pitch;
  - **beats**: spectral flux, a tempo from its autocorrelation and beats by
    dynamic programming (`kadr-vision/src/beat_detection.rs`), kept on the clip
    in its file's time (`Clip::beat_markers`), so they follow moves, trims,
    splits, speed changes, speed curves and playing backwards
    (`Clip::beats_on_timeline`); drawn on the timeline, where edges snap to them;
    found in the background in the app (`beat_jobs.rs`, the store
    `beats.svelte.ts`), during the call for Claude;
  - Claude: `set_sound_effects`, `detect_beats`, `get_beats`, `remove_beats`,
    `set_clip_speed`'s `keeps_pitch`; `get_clip` shows the effects, the pitch
    choice and the beats.

  Owner's check:
  1. Put a music file and a video with speech on the timeline. In the video's
     *Sound effects* section, choose the *Telephone* voice, play, then turn its
     equaliser off with the eye and on again; add an *Echo*.
  2. Set the music's speed to 1.5× and untick *Keep the pitch*: it plays higher.
  3. In the music's *Beats* section, *Detect beats*: lines appear on the clip;
     drag the video's end near one, it snaps. Trim the music's start: the lines
     stay on the same notes.
  4. Export, and listen: the effects and the higher music are there. Ask Claude:
     "cut the video on the strong beats of the music".

- **8o, picture** (#50, branch `claude/suspicious-morse-314176`, decision records 0105
  to 0108, file format 10), in the app and for Claude, drawn the same by the GPU and
  the CPU:
  - **blend modes** per clip (multiply, screen, overlay, add, darken, lighten, soft
    light, difference), with opacity, keyframes and transitions; the GPU draws a
    blended layer in its own pass, reading a copy of the canvas (`set_blend_mode`);
  - **background fill** behind a clip that does not cover the canvas: a blurred,
    enlarged copy of the clip (made small on the CPU, graded like the clip) or a
    colour (drawn as chosen); it fades and moves with the clip's transitions and is
    not drawn inside an opaque clip, so a dissolve looks the same
    (`set_background_fill`);
  - **chroma key** by BT.709 chroma distance, with similarity, softness and spill
    removal, the colour picked on the preview with an eyedropper or read on the
    clip by Claude (`set_chroma_key` with `pick_color_at`);
  - **colour**: tint, hue, highlights and shadows in the colour adjustment;
    sharpening and a vignette as effects (`set_sharpening`, `set_vignette`); one
    fixed order for a clip's picture effects (decision 0108);
  - checked: GPU-vs-CPU tests for each feature, export tests on both renderers,
    MCP tests, and frames exported from a vertical project (mandelbrot with a
    blurred fill), an FFmpeg green screen keyed over a test pattern, and blend
    modes, all through the real `kadr-mcp`.

  Owner's check:
  1. Put a landscape video in a vertical project; in *Blending*, choose
     *Background* → *Blurred*, then *Colour*. Add a dissolve before the clip: the
     clip must not look tinted by its fill while it fades in.
  2. Put a green-screen clip above another video; *Chroma key* → the eyedropper,
     click the screen in the preview; raise the similarity until the screen is gone.
  3. Set a title to *Screen* or *Multiply* over a video; in *Colour*, try hue,
     tint, highlights, shadows, sharpen and vignette, then *Reset*.
  4. Ask Claude: "blur the background behind this landscape clip and give it a
     soft vignette".
- **8i, transitions in the app and at every cut at once** (issue #37, decision
  record 0058, #38):
  - `SetTransitionsAtCuts` and `RemoveTransitions`, one undo step each, over the
    whole timeline, tracks, clips or clip starts (`kadr-core/src/cuts.rs`);
  - a cut has one transition, the entry of the clip after it; where the clip before
    has no picture left, its last frame is held and reported;
  - Claude's `add_transition` sets real edge transitions, plus
    `add_transitions_at_cuts` and `remove_transitions`;
  - the app: the inspector's *Transitions* section, *Apply to every cut*, *Remove
    all transitions*, the project inspector's form, marks and a **+** on the
    timeline;
  - no file format change.

  Owner's check:
  1. Put three clips end to end, select the second, choose *Slide* at its start.
  2. Click the copy button: every cut gets the slide, in one undo step.
  3. Play it, then *Remove all transitions* and undo it.
  4. Ask Claude: "put a short dissolve between all the shots".
- **8h, automatic subtitles** (#34, branch `feature/phase-8h-automatic-subtitles`,
  decision record 0057, [subtitles.md](subtitles.md#automatic-subtitles)):
  - the speech is recognised on the computer with whisper.cpp (new crate
    `kadr-speech`). The model (`fast` 60 MB, `balanced` 190 MB, `accurate` 574 MB)
    is downloaded once, only after the user agreed, and checked by SHA-256;
  - cues on a new track, or in place of a track's cues over the range
    (`ReplaceSubtitleCues`), as one undo step;
  - Claude's `transcribe_speech`, `get_transcription_status`,
    `cancel_transcription`;
  - the app's *Automatic* button, under *Subtitles*;
  - `kadr-cli transcribe`.

  Building needs CMake: on the owner's computers, the user variable `CMAKE` names
  Visual Studio's (`scripts/setup-windows.ps1` prints the command). The tests use
  the tiny model (31 MB) through `KADR_SPEECH_TEST_MODEL`, or from the model folder.

  Owner's check:
  1. In the app, Text tab, *Subtitles* → *Automatic* on a video where someone speaks
     French.
  2. Accept the download of the *Balanced* model (190 MB, once).
  3. Read the cues, fix a few, export.
- **8l, title styling** (#44, branch `feature/phase-8l-title-styling`, decision
  records 0090 and 0091, file format 7):
  - outline, shadow, soft glow and box; bold, italic and underline from the font's
    faces or made; case shown without changing the words; letter and line spacing;
    all drawn on the CPU into the text's picture (`kadr-render/src/text_effects.rs`);
  - subtitle tracks share italics, case, letter spacing, shadow and glow;
  - seven built-in looks and looks the user saves in the app's settings
    (`title-style-presets.json`), which Claude lists and applies too;
  - the app's *Style* section; Claude's `style` object, `preset` and
    `list_title_styles`.

  Owner's check:
  1. Add a title, open *Style*, choose *Neon*, then *Caption box*; undo each.
  2. Turn on a shadow and make it softer; set the case to UPPERCASE.
  3. *Save this look…* as "Ma chaîne", then apply it to another title.
  4. Ask Claude: "make the title bold with a yellow outline, in my look Ma chaîne".
- **8m, clip operations** (branch `claude/distracted-bassi-f66579`, decision
  records 0095–0099, file format 9):
  - duplicate a clip with everything it has, on its own track after itself or at
    the first free place after it (Ctrl+D, the clip's menu, `duplicate_clip`);
  - replace a clip's media, keeping its place and settings; a shorter file shortens
    it, blurs and stabilisation are removed and reported (the menu, a library file
    dropped on a clip with Ctrl, `replace_clip_media`);
  - freeze frame: a new clip content (`FrozenFrame`), inserted at a cut, pushing the
    rest of the track and the subtitles (the menu, `freeze_frame`);
  - mirror left to right and top to bottom in the clip's transform, GPU and CPU
    alike, crop and blur boxes following (the inspector, the menu, `set_transform`);
  - delete and close the gap in the app (Shift+Delete, the menu), one undo step,
    subtitles following.

  Owner's check:
  1. Right-click a clip: *Duplicate*, then *Mirror left to right*; the preview and an
     export show it mirrored.
  2. Put the playhead in a video, right-click, *Freeze frame…* for 2 s; play across
     it, then export and watch the held picture.
  3. Drag a library file onto a clip with Ctrl held: it shows the new file.
  4. Select the freeze frame, Shift+Delete: the gap closes; Ctrl+Z.
  5. Ask Claude: "duplicate the second clip, mirror it and freeze its first second".
- **8n, export formats** (#47, branch `claude/silly-hofstadter-5ba70c`, decision
  records 0100–0102):
  - HEVC beside H.264 (hardware first, then libx265; MediaCodec's HEVC on
    Android), refused with the reason where nothing writes it;
  - quality levels (smaller, recommended, higher, draft) and a custom bit rate in
    Mb/s, with the estimate following;
  - animated GIFs of the timeline or a part, written in Rust, Android included;
  - the sound alone as M4A, WAV or MP3 (MP3 only with libmp3lame, never on
    Android), and the picture at the playhead as PNG or JPEG;
  - the app's dialog asks *Video*, *GIF*, *Sound* or *Picture* first; Claude's
    `export` takes `format` and the new settings, and `get_export_formats` says
    what this computer writes;
  - no file format change.

  Owner's check:
  1. Export the same project as H.264 and as HEVC at *Recommended*: compare the
     sizes, play the HEVC file.
  2. Choose *Bit rate*, type 2, export: the file is about 2 Mb/s.
  3. GIF tab: a 3-second part at *Medium*, 15 fps; open it in a browser.
  4. Sound tab: M4A, then MP3 (greyed out if Kadr's FFmpeg has no MP3 encoder).
  5. Move the playhead, Picture tab, PNG: the picture is that frame.
  6. Ask Claude: "make a GIF of the first three seconds and send me the sound as
     an mp3".
- **Next step:** the owner chooses the next feature (8d stabilisation was merged
  in #30).
- Decision records 0050–0059, 0090–0094 for 8l, 0095–0099 for 8m and 0100–0104 for 8n.
- **Resume with:** *"Resume phase 8 of Kadr: read CLAUDE.md, docs/status.md and the
  'Status for resuming' section of the open phase 8 pull request, then continue with
  its next step."*

## Phase 8, part 2: CapCut-level features (lots 1 and 2)

The owner asked on 2026-12-10 for the choice of features CapCut offers. An
inventory of the code (audio, text, video editing, advanced video and export, each
checked twice) found about a third present, a third partly there and a third
missing, and several features that the engine has but neither the app nor Claude can
reach. The owner approved lots 1 and 2, the features without AI, split into
sub-phases of one session and one pull request each, started at most three sessions
at once:

| Sub-phase | Content | Decision records | State |
|---|---|---|---|
| 8j, lot 1 | What the engine has but the app or Claude cannot reach: title animations (fade, slide, pop, type-on, word by word) in the app and for Claude; the project's frame rate, background colour and more canvas shapes (4:5, 4:3, 21:9, custom) in the app; 480p, 720p and 1440p exports in the app; muting and hiding a track for Claude | 0080–0084 | Merged (#43) |
| 8k, sound basics | Mute every track at once; one-click sound fades in and out; detach a video's sound to its own audio clip; loudness normalisation (the sound alone is exported by 8n) | 0085–0089 (0085–0087 used) | #46 |
| 8l, title styling | On titles: outline, shadow, glow, background box (padding, rounded corners), bold, italic, underline, case, letter and line spacing; saved style presets | 0090–0094 | Merged (#44) |
| 8m, clip operations | Duplicate a clip with its settings, replace a clip's media, freeze frame, mirror (flip), close the gap on delete in the app | 0095–0099 | Merged (#49) |
| 8n, export formats | HEVC, GIF, the sound alone, a still picture, a quality or bitrate choice, on FFmpeg and MediaCodec | 0100–0104 | Merged (#47) |
| 8o, picture | Blend modes, blurred background behind a smaller video, chroma key (green screen), more colour settings (tint, hue, highlights and shadows, sharpen, vignette), on GPU and CPU alike | 0105–0108 | Merged (#50) |
| 8p, audio effects and rhythm | Equaliser, echo, reverb, pitch shift and speed without keeping pitch, computed in Rust so the preview, the export and Android sound the same; beat detection (classic onset detection) with markers on the timeline | 0110–0114 (0110–0112 used) | #48 |
| 8q, time | Reverse a clip, speed curves (ramps), with the sound, blur samples, stabilisation and transitions following | 0115–0119 (0115 speed curves, 0116 playing backwards) | Merged (#51) |

Rules for these sessions:

- Each starts from `main` in its own worktree and build folder, merges `main` again
  before its pull request (the CHANGELOG, this page, `docs/mcp-server.md`, the
  clip inspector and the tool catalog are shared), and is merged by Claude once CI
  is green.
- A file format change takes the version after `main`'s when it merges; the
  second to merge renumbers (CLAUDE.md, "File format changes").
- Every feature reaches the app and Claude, with docs (`docs/ux.md`,
  `docs/mcp-server.md`) and a check in the running app.

## Phase 9: Android (in progress)

- Paused at the owner's request on 2026-11-26, **resumed at the owner's request on
  2026-12-04** on the desktop PC. The owner chose the emulator first; the trial
  was measured on the owner's phone on 2026-12-10 (see 9c below).
- 9a and 9b are merged into `main` (#12):
  - 9a, the engine building for Android without FFmpeg, is done and checked
    locally. Merging phase 8 broke it (the engine needed whisper.cpp, which does
    not build for Android as is): speech recognition is now the engine's `speech`
    feature, left out of Android builds (decision 0043). A CI job builds for
    `aarch64-linux-android`; it is not a required check.
  - 9b, the MediaCodec backend, builds for Android and passes every device test
    on the API 36 emulator (2026-12-04, `scripts/run-android-tests.ps1`). Left:
    an API 28 and an API 30 emulator or phone (Android 9 and 10 export sound
    without the AAC priming, since their MP4 writer would stop the app on a
    negative time: decision 0042), a real phone (hardware codecs), and the GPU
    renderer on OpenGL ES 3.0 (docs/android.md, "What is left").
  - 9c, the half-day trial, is merged into `main` (#39): a minimal
    Tauri 2 Android app (`apps/mobile`, crate `kadr-mobile`) showing the engine's
    preview frames, with play/pause, scrubbing, a pinch-zoom timeline strip and a
    measurement harness with pass criteria set after a first exploratory round
    (docs/android.md, "Pass criteria"). **First measured on the API 36 emulator**
    (2026-12-04, docs/android.md, "Measurements"): three runs of two videos for
    each of three variants, and **no criterion was met in any run**. At the
    preview area's size (1080 × 1475 device pixels) playback reached 11 to 22 of
    30 fps with almost no frame on time, a jump took 0.7 to 1.2 s (p95), and the
    cost Tauri adds was 92 to 235 ms (p95) in playback, 28 to 92 ms alone,
    against a 10 ms limit. The engine alone misses on the emulator too (its
    virtual decoder, the CPU renderer), but Tauri's own cost is the frame's
    bytes crossing the web view: about 3 ms + 15 ms per MB alone, two to three
    times that in playback. Of two cheap variants, frames fetched from the
    app's own URI scheme (`frame_protocol.rs`) are faster than `invoke` and are
    now the default; asking three frames ahead did not help there. The same app
    on Windows (release, WebView2, GPU renderer) plays 30 of 30 fps and scrubs
    within 150 ms, though Tauri's cost is 11 to 25 ms there too. A review on
    2026-12-10 led to fixes (the screen kept on, a failed measurement reported
    at once, smoothness judged apart from Tauri's cost, which is each frame's
    delay and failed on Windows too, 100 jumps, 2, 3 and 4 frames ahead, a
    cool-down and the phone's heat recorded, `kadr-mobile` built for Android in
    CI, playback stopping cleanly) and a second round on the emulator
    ("Review round"): still no criterion met, the engine limits playback there
    at every depth, and a frame's transfer cost a third of the first round's
    per byte, so those figures were that day's conditions. Decision 0044
    records the data and the options (Tauri as is, Tauri with the engine
    drawing into a native surface under the web view, Flutter with
    `flutter_rust_bridge`, Kotlin). **Measured on the owner's phone on
    2026-12-10** (Samsung Galaxy S26 Ultra, Android 17; docs/android.md, "On a
    phone"; one run per video and depth, the USB link kept dropping): playback
    is smooth at 2, 3 and 4 frames ahead (30 of 30 fps, every frame on time),
    a frame's bytes cost about 3 ms, and the app starts in 0.4 to 0.7 s; a jump
    takes 370 to 390 ms (p95), against 150 ms, because the engine's own jump
    through MediaCodec takes 355 to 374 ms (p95). **The owner accepted decision 0044
    on 2026-12-11: the mobile interface stays in Tauri**, frames through the
    web view, two frames ahead. Next: faster jumps on Android (9e below),
    then the mobile editor in `apps/mobile`, and a mid-range phone measured
    before it ships.
- 9d, the engine's tests on Android, is merged into `main` (#42): `kadr-engine`'s
  tests take the platform's backend (decision 0045) and pass on the API 36
  emulator through MediaCodec (2026-12-10, `scripts/run-android-tests.ps1`):
  exports with cuts, a speed change and music in sync, text, subtitles,
  transitions, colour effects; the tracked blur's analysis, correction and
  blurred export; stabilisation; silence removal; the preview and thumbnails; a
  phone video exported upright. Only proxies (FFmpeg made them; they run there
  since 9e) and automatic subtitles (no speech recognition on Android) stayed
  desktop tests. The files
  exported on the device were checked on the computer with FFmpeg
  (`-KeepExportsIn`, docs/android.md). Running them found and fixed two
  MediaCodec bugs: a decoder flushed before its first output lost its set-up
  (every read not starting at frame 0 failed), and exports outlasted their
  pictures by up to one AAC frame. Left: the same run on a real phone and on
  Android 9 and 10.
- 9e, quick jumps on Android, is merged (#53): the MediaCodec backend makes
  proxies (decision 0046): on a phone every opaque video gets a 1280 × 720
  proxy whose every frame is a keyframe, written by the phone's H.264 encoder
  and MP4 writer, so a jump decodes one frame. The trial app makes the open
  video's proxy in the background and previews from it; its measurements
  compare with and without proxies (`-Proxies Both`, the default). On the API
  36 emulator, in one sitting (2026-12-11, docs/android.md, "Proxies on the
  emulator"): scrubbing's p95 went from 1.0 to 1.2 s to 0.11 to 0.23 s, within
  150 ms at half the preview area; at its full size the emulator's slow
  transfers still push it over. The engine's proxy tests now run on the
  emulator too. Keeping decoders open (they already are) and showing the
  nearest keyframe first (every frame of a proxy is one) were not needed.
  **Left: the owner's phone**, with
  `.\scripts\run-android-trial.ps1 -Serial <phone> -Abi arm64-v8a -SkipInstall` (with and
  without proxies in one sitting); if jumps from a proxy still miss 150 ms
  there, MediaCodec's low-latency decoding next (docs/android.md, "What is
  left").
- 9f, the mobile editor's first slice (decision 0047, with 0048 for picking the
  phone's videos), in two pull requests. The first (#54, merged) moved the
  desktop's editing layer into the shared crate `kadr-app-backend`, which builds
  for Android without Claude or speech recognition, and added the ripple trim
  (`RippleTrimClip`, the `rippleTrimClip` edit request) the magnetic main track
  needs. The second (branch `feature/phase-9f-mobile-editor`, auto-merge on)
  builds the editor in `apps/mobile` on top of 9e's proxies: the projects, a new
  project from a video in the photo picker or the app's `Media` folder, the touch
  timeline, split, trim, delete, undo, autosave and an MP4 export; the trial
  became its *Measure* screen. On the API 36 emulator (docs/android.md, "The
  editor on the emulator"), a phone-style video was opened, cut and exported by
  touch, and the export checked with FFmpeg: frame-exact (PSNR 41 dB against the
  source, 26 dB one frame off), sound continuous. **Left:** the editor on the
  owner's phone (scrubbing with proxies, playback, a hardware export), then the
  next slice (docs/android.md, "What is left": the export into the gallery,
  sound while playing, thumbnails, more tracks).
- 9g, the mobile editor's second slice (decision 0049), in three pull requests.
  The first (#56) gives playback its sound: the back end mixes it
  a second at a time with the desktop's `TimelineSoundMixer` (moved into
  `kadr-app-backend` as `playback_sound`, with `binary_messages`), Web Audio
  plays it two seconds ahead, and the frame player follows the sound's clock
  (decision 0022), the output's latency counted, skipping frames expected after
  their slot. On the API 36 emulator (docs/android.md, "Sound in sync on the
  emulator"), every beep lands on its second and frames drawn on time are within
  -15 to +27 ms of their sound. The second (#57) moves a finished
  export into the gallery (`MediaStore`, `Movies/Kadr`, `GalleryPlugin.kt`) and
  offers it to the share sheet; on Android 9 it stays in the app's folder and is
  shared from there. The third (#58) tiles the touch timeline's clips with
  thumbnails, from the desktop's thumbnail thread (moved into
  `kadr-app-backend` as `media_workers`). All three are merged.
  **Left:** the owner's phone (sound sync heard, not only measured; the export
  found in Photos and shared), Android 9's gallery, music and titles in the next
  slice.
- 9h, speech recognition and MP3 on Android (decisions 0125 and 0126). The
  engine part (branch `feature/phase-9h-android-speech-mp3`): whisper.cpp builds
  for Android with the NDK through a CMake toolchain file of Kadr's
  (`crates/kadr-speech/android/whisper.toolchain.cmake`, no patched crate), for
  ARMv8.2 phones with the dot product (older ones are refused with a message);
  the engine's `speech` feature is on in CI's Android job and in
  `scripts/run-android-tests.ps1`, which copies a model already on the computer
  (never downloads one). On the API 36 emulator, `kadr-speech`'s tests and the
  engine's automatic subtitles pass with the tiny model, and the speed was
  measured (docs/android.md, "Speed on the emulator"). The MediaCodec backend
  writes MP3 with LAME compiled into Kadr: exported on the emulator and checked
  with FFmpeg on the computer (exact length, beeps in place). Doing so found
  that Android read MP3 files 37 ms late and 40 ms too long: fixed. Reads from
  the middle, still approximate then, are timed since 9t by counting the file's
  frames from its start (decision 0126).
  The second part (branch `feature/phase-9h-mobile-speech-mp3`) gives
  the mobile editor its interface: a captions button opens the automatic
  subtitles sheet (language, model with its size, a download only after the
  button that names its size and source; the fast model offered first), and
  the export asks for the video or the sound alone in MP3 (into the phone's
  music). The jobs are the desktop's, moved into `kadr-app-backend`, and the
  APK carries `libc++_shared.so` (docs/android.md, "Mobile editor"). Checked
  on the API 36 emulator: the fast model downloaded through the sheet, a
  12-second speech transcribed word for word into three cues (one undo step),
  shown in the preview, and an MP3 export moved into `Music/Kadr` and read
  back whole by FFmpeg (docs/android.md, "Automatic subtitles and the sound
  alone").
  **Left:** the phone's speed with tiny, base and small (those two downloaded
  only with the owner's OK) to confirm the model offered first, and the time a
  read near the end of a long MP3 takes on a phone (the subtitle tracks on the
  touch timeline are 9i).
- 9i, subtitle cues on the mobile timeline (#61, branch
  `feature/phase-9i-mobile-subtitle-timeline`, checked on the API 36 emulator
  with real touches): each subtitle track is a lane
  of cues above the main track; a tap selects a cue, a second tap opens its
  words in a sheet, the selected cue's handles move its edges between its
  neighbours, and *Split* and *Delete* act on it (docs/android.md, "Subtitle
  cues on the timeline"). Adding a cue by hand and the subtitles' style came
  with 9q.
- **The mobile catch-up** (the owner's request of 2026-12-21, "code what the
  mobile part lacks"), one slice and one pull request each, in this order,
  decision records 0140–0159: **9j** blur by tracking and tools that follow the
  selection (decision 0140); **9k** videos, photos and music added, clips
  reordered, all sound muted (decision 0141); **9l** titles; **9m** a clip's
  sound and speed, its sound extracted, its loudness evened out (decision
  0142);
  **9n** a clip's picture (colour, LUT, crop by gestures, mirror, background,
  chroma key, blend modes, stabilisation, duplicate, freeze, replace);
  **9o** transitions; **9p** the project's format and the export's choices;
  **9q** subtitles by hand, their style, SRT import, silences and beats;
  **9r** keyframes, renaming and deleting projects, the gallery on Android 9.
  Each is checked on the emulator with real touches before it is pushed; CI is
  waited for only then (the owner's instruction of 2026-12-21). Two sessions
  share them (2026-12-21, to halve the time): one does 9j, 9k, 9m, 9q and 9r
  (decision records 0141–0149), the other 9l, 9o, 9p and 9n (0150–0159), each
  in its own worktree, build folder and emulator; whoever merges second merges
  `main` and resolves the shared files (the tool row, the messages, the
  editor's state).
- **9t, the phone's editor redesigned** (merged, #78 to #81). The owner tried
  the first APK on their phone on 2026-12-22: one video at a time, a slow opening,
  colours that looked filtered, a look they found cheap, nothing to tell when a title is
  centred. The answer, all in docs/android.md, "Mobile editor":
  - several videos at once, and a project that opens at once (decision 0146);
  - a calmer editor and home screen, placing on the preview with guides that tick, edits
    shown under the finger, waveforms, the back button (decision 0147);
  - HDR videos converted to SDR, one log line per opened video, and Android's software
    decoder when the phone's gives no picture (decision 0072);
  - thirty-three transitions, with pictures borrowed from the clip before when it has
    none left (decision 0154, file format 14);
  - text templates, letter animations, loops, fonts and one text sheet (decision 0155,
    file format 15);
  - an export panel with stepped sliders (resolution, frames per second, bit rate);
  - a second pass of fixes: sheets that leave a preview to look at, sliders that a
    scroll does not move, the project kept when Android starts the page again, the
    status bar and the keyboard on older web views, sound decoded in parts, decoders
    that failed replaced (CHANGELOG.md has them all).

  Checked on the API 36 emulator on 2026-12-22, with real touches:
  - a new project from Android's photo picker, with one video, then with twelve at once
    in the order they were chosen; playing; dragging the timeline;
  - the back button: the sheet, then the selection, then the project;
  - the transitions' sheet: six tabs, tiles showing the user's own pictures, one
    transition applied, then put at 10 cuts;
  - the text sheet: six tabs (33 templates, 34 fonts, 24 effects, 29 animations, *My
    styles*); a title placed with the centre guides, one undo step per drag, then
    resized and turned with two fingers;
  - every tool's sheet opened; nothing covered by the status bar or the keyboard any
    more; the screen kept on only while playing;
  - bigger letters, another display size, the page reloaded, the app left and opened
    again: the project was kept each time;
  - an MP4 export of 31 s with transitions and titles, into the gallery
    (`Movies/Kadr`);
  - an HLG chart in VP9 10-bit beside its SDR original (decision 0072 has the values).

  **On the owner's phone (2026-12-23):** 22 videos in 4K HDR at 60 frames per second
  were very slow, and playback ended on a decoder error. Decision 0073: originals read
  small for the preview, decoders few and replaced when lost, proxies made faster, and
  how far they are shown in the editor. The owner's word on it: smooth once every video
  is prepared, but that takes far too long, and the preview has a kind of grain. Decision
  0074: the phone's GPU reads the originals (110 pictures per second in 4K HDR instead of
  37), so nothing waits for the proxies any more, and those keep a keyframe every 8 frames
  instead of every frame, about 8 dB better at the same size. Measured on that phone with
  the `proxy_speed` example. The owner's word on it: "the APK works very well".
- **9u, what the owner missed in that APK** (2026-12-24): vibrations that are felt, and
  edges that hold on each other on the timeline (decision 0148); the preview zoomed with
  two fingers while a box to blur is placed (decision 0149).
- The computer needs the Android SDK, an NDK (r30 on the laptop, 27.1 from Android
  Studio on the desktop PC), `cargo-ndk` and the `aarch64-linux-android` target,
  plus an emulator image for the device tests. docs/android.md, "Setting up the
  toolchain", gives the versions and how they were installed.
- **Resume with:** *"Resume phase 9 of Kadr: read CLAUDE.md, docs/status.md and
  docs/android.md, start from `main`, then continue with the next step: the
  redesigned mobile editor (9t) and the trial with proxies on the owner's phone
  (never uninstalling the Kadr it has: see the top of docs/status.md)
  (decisions 0046, 0072 and 0147), the device tests on the owner's phone, then
  what is left (docs/android.md, "What is left")."*

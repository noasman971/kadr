# 0047. The mobile editor's first slice: one magnetic track, the desktop's back end shared

- Status: Accepted
- Date: 2026-12-11

## Context

Decision 0044 keeps the mobile interface in Tauri: `apps/mobile` grows from the
trial into the mobile editor, with the front end importing the desktop's code, the
preview's frames through the frame protocol, two frames ahead. Decision 0046 gives
Android jumps quick enough to scrub, through proxies made with MediaCodec.

The trial opens a video as a one-clip project (`assemble_project_from_files`) and
shows it; it cannot change, save or export anything. The desktop app's back end
(`kadr-desktop`) already has everything an editor needs around the engine: the
open project with its undo history, its opening identity and its saving after every
change (`open_project.rs`), the gestures an interface sends, each one undo step
(`editing.rs`, `EditRequest`), the view the front end draws (`project_view.rs`,
mirrored by the desktop's `types.ts`), and the export running in the background
(`export_job.rs`). It cannot build for Android: the crate depends on FFmpeg,
whisper.cpp and Claude's tools.

Questions:

- what the first slice holds, small enough for one or two pull requests;
- how the mobile back end shares the desktop's code rather than copying it;
- how a touch timeline edits a project, given a phone's small screen and the
  desktop's rules (edits carry `openingIdentity`, one at a time, only what the user
  changed);
- what is left for later slices.

## Options considered

1. **Sharing the back end.**
   1. Copy the few pieces the slice needs (an open project, three gestures, a small
      view) into `kadr-mobile`: quick, but two copies of the same rules drift, and
      every later slice copies more.
   2. Depend on `kadr-desktop` from `kadr-mobile`: impossible, it does not build for
      Android.
   3. **Move the desktop's editing layer into a crate both apps depend on**, with
      the parts that need FFmpeg, speech recognition or Claude's tools behind
      features the desktop turns on. One implementation of every gesture and one
      view contract: the mobile front end uses the desktop's `types.ts` as it is,
      and every desktop gesture is ready for later mobile slices.
2. **The timeline's model on a phone.**
   1. The desktop's free tracks: clips anywhere, gaps allowed. A trim leaves a gap
      (black in the export) that the user must close by moving the clip, which
      needs precise dragging on a small screen.
   2. **A magnetic main track**, as phone editors do: deleting a clip closes the
      gap, and trimming either edge moves the rest of the track with it ("ripple
      trim"), so the edit never has holes. The engine has the ripple delete
      (`RemoveClipsAndCloseGaps`, decision 0099) but no ripple trim.
3. **How a trim is asked for.** The desktop's `TrimClip` takes the edge's new time
   on the timeline. A ripple trim of a clip's start keeps the clip's start in
   place and changes which moment of the file it begins with; extending the first
   clip's start would need a time before zero. Asking for the clip's **new
   duration** (and which edge moves) says the same without that limit.

## Decision

- **The first slice:** a list of projects; a new project from a video picked on
  the phone (decision 0048), its format following the video's; the editor with the
  preview (the trial's frame protocol, two frames ahead, 0046's proxies),
  play / pause and a touch timeline; **split at the playhead, trim either edge,
  delete**, undo and redo; the project saved after every change, as on the desktop,
  and reopened from the list; **export to MP4** through `kadr_engine::export_file`
  (MediaCodec on Android) into the app's folder, with progress and cancel. The
  trial's measurement harness stays (decision 0044) behind a *Measure* entry.
- **A shared crate, `kadr-app-backend`** (option 1.3): the desktop's
  `command_error`, `editing` (with its sub-modules), `project_view`,
  `blur_overlay`, `open_project` and `export_job` move there, with what they used
  from the rest of the desktop crate (`lock_shared`, the answer to an edit
  `EditResponse`, a transcribed cue `TranscribedCue`). Its `speech` feature adds
  the automatic subtitles' cues (`add_transcribed_subtitles`), its `claude`
  feature the history shared with Claude's tools
  (`impl EditableProject for OpenProject`); the desktop turns both on, the mobile
  app neither. `kadr-desktop` re-exports the moved modules and items under their
  old names, so the rest of its code and its tests did not change.
- **The main track is magnetic** (option 2.2). Split uses `SplitClips`, delete
  `RemoveClips` with `close_gaps`, and trim a new gesture, `RippleTrimClip`
  (option 3): the edge given moves so the clip lasts the new duration, its start
  stays in place, and the later clips of its track move by the difference. It is
  one engine command, `kadr_core::commands::RippleTrimClip`, one undo step: like
  `RemoveClipParts` and `FreezeFrame`, subtitle tracks lose or gain the same
  moments so their words stay on the voice. The desktop can offer it later (a
  modifier key while trimming).
- **The front end follows the desktop's rules**: edits, undo and redo carry the
  view's `openingIdentity` and go one at a time, in order; a view older than the
  one shown, or of another opening, is ignored; requests name only what changes.
  It imports the desktop's `types.ts`, time helpers and WebGL renderer as
  `$desktop/...` (files without package imports, CLAUDE.md), not copies.
- **The touch timeline**: the playhead is a fixed line in the middle and the
  timeline slides under the finger (scrubbing as it moves), as phone editors do;
  two fingers zoom. A tap selects a clip, whose edges then show handles: dragging
  one shows the new edge, and letting go sends the trim.

## Consequences

- Every gesture the desktop has is one request away for later mobile slices; the
  mobile app needs only its interface. A change to a gesture changes both apps.
- The desktop's back end is split over two crates. New desktop-only work (Claude's
  link, dialogs, transcription jobs) stays in `kadr-desktop`; what an editor on
  any platform needs goes in `kadr-app-backend`.
- Projects made on the phone have one video track without gaps. A project from
  elsewhere opens, and the slice's gestures keep its tracks' clips where they are
  apart from the ripple.
- **Not in this slice** (next ones): sound during playback; saving exports to the
  gallery and sharing them; more than one video; titles, music and the desktop's
  other gestures in the touch interface; deleting and renaming projects; a release
  signing key; a mid-range phone measured before shipping (decision 0044).

# 0143. Subtitles by hand, silences and beats on the phone

- Status: Accepted
- Date: 2026-12-21

## Context

The phone already makes subtitles automatically (decision 0125) and shows
their cues on the touch timeline, where they are moved, cut, deleted and
their words changed (phase 9i). On the computer one can also:

- add a cue by hand (`addSubtitleCue`) and import an `.srt` file
  (`kadr_engine::subtitle_files`, decision 0056);
- change a subtitle track's style (`setSubtitleStyle`);
- cut the silences out of a clip (decision 0051), found in the background by
  `silence_search.rs`;
- find a music clip's beats (decision 0112), in the background too, by
  `beat_jobs.rs`.

Both background jobs lived in the desktop's back end. Phase 9q of the mobile
catch-up brings them to the phone.

Two things differ on the phone:

- **There is no file path to type.** Android's photo picker shows only
  pictures and videos; the music picker (decision 0141) only sounds.
- **There is no room for the computer's dialogs.** The silence dialog lists
  every silence with its own switch, and the beat panel has its own
  settings.

## Options considered

1. **Copy the desktop's dialogs** to the phone, one bottom sheet each. That
   is faithful, but it is crowded on a phone and uses settings few people
   change (the loudness threshold, the kept pause).
2. **Fold them into the sheets the phone already has**:
   - the silences and beats go in the clip's Sound sheet, with the
     computer's default settings and one choice, the shortest silence to
     shorten;
   - adding a cue and importing an `.srt` file go in the Subtitles sheet;
   - the style gets its own sheet, opened from a selected cue.

## Decision

Option 2. `silence_search.rs` and `beat_jobs.rs` move into
`kadr-app-backend`, and the desktop re-exports them, as it does the other
shared modules.

- **Silences**:
  - The Sound sheet finds a clip's silences in the background, with its
    progress. It uses the computer's settings (−40 dB, 0.2 s kept), and the
    shortest silence to shorten is chosen from 0.3, 0.5, 1 and 2 s.
  - It then offers *Cut n silences (x s)*: one `removeSilences` request, one
    undo step. The clip's own track closes up (decision 0051), so the
    magnetic main track keeps no gap.
  - Its cuts are sent only while the clip and the settings are as they were
    searched (`removableCuts`, the computer's rule).
- **Beats**:
  - *Detect beats* finds the clip's beats in the background, with *Stop*,
    and keeps them on the clip as markers, in one undo step, only on the
    opening it started on and only if the clip did not change meanwhile.
    These are the computer's checks, now in the shared layer.
  - The markers are drawn on the touch timeline, on main-track clips and
    sound lanes alike, with the computer's thinning (`beatMarksOf`).
  - *Delete the beat markers* forgets them.
- **Adding a cue**: *Add a subtitle here* adds a cue at the playhead
  (`addSubtitleCue`, on the first subtitle track or a new one), selects it
  and opens its words.
- **Importing an `.srt` file**:
  - Android's document picker (`ACTION_OPEN_DOCUMENT`, every type, with
    `application/x-subrip` and `text/plain` preferred, no permission) copies
    the file into the app's `Imports` folder, apart from the projects'
    videos.
  - `import_subtitle_file` reads it, deletes the copy, and adds its cues on
    a new subtitle track named after it, in one undo step. A file whose name
    does not end in `.srt` is deleted and refused.
  - The first cue is selected, and a notice says how many came.
- **Style**: a selected cue has a *Style* tool. Its sheet changes the
  track's size, letter colour, bold, what is behind the letters (none,
  outline, box), top or bottom, and capitals. Each change is one
  `setSubtitleStyle` request that names only the setting changed.
- The sheets keep the clip, the track and the opening they were opened on.
  Closing the Sound sheet stops its searches, and a project opened
  meanwhile closes them. The searches are numbered, so a stopped one's
  answer is ignored. Opening, creating or closing a project stops both jobs
  in the back end, like the other analyses.

## Consequences

- The silences are all cut or none: choosing which ones stays on the
  computer.
- The kept pause, the loudness threshold, the outline's width and colours,
  the box's colour, the margin and the widest line stay on the computer. The
  phone shows what they are set to there.
- An `.srt` file is copied into the `Imports` folder and deleted once read;
  the project keeps its cues, not the file.
- Exporting the subtitles as `.srt` stays on the computer for now.

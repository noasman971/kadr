# 0112. Beat markers: found by spectral flux, stored on the clip in source time

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8p asks for beat detection: find the beats of a clip's music, show them
on the timeline with snapping, and let Claude read them to cut on the beat. No
AI, no model file (the project's rule): classic onset detection. The analysis
runs in the background in the app, so its result may land on a project that
changed meanwhile (CLAUDE.md, background analyses).

## Options considered

Where to keep the beats:

1. **Project-level markers in timeline time.** They stay put when the music
   clip moves, is trimmed or sped up, and become wrong.
2. **On the media file.** Every clip of the file would share them, but a media
   entry has no place for analysis results and a file's beats could not follow
   one clip's speed.
3. **On the clip, in its source's time** (`Clip::beat_markers`). The clip's own
   mapping (`Clip::beats_on_timeline`) places them on the timeline, so they
   follow moves, trims, splits, speed changes, speed curves and playing
   backwards (where the last beats come first).

How to find them: an onset detector alone marks every note, not the beat; a
tempo estimate alone drifts. The usual classic method combines both.

## Decision

Option 3, with spectral flux and dynamic programming.

- `kadr-vision/src/beat_detection.rs`: the sound at 16 kHz mono, 64 ms Hann
  windows every 10 ms, the log-compressed spectral flux (rises only) with its
  local average removed as the onset strength; the tempo from its
  autocorrelation, 40 to 220 BPM, weighted toward 120 BPM; the beats by Ellis's
  dynamic programming (a beat near every onset peak, one period apart), refined
  to the nearest strong onset. An onset is attributed to the end of the window
  where it shows, minus one hop. No steady tempo: the onset peaks themselves.
- `BeatMarkers { analysed_source_start, analysed_source_end,
  tempo_in_beats_per_minute, beats: [{ source_time, strength_fraction }] }`
  (`kadr-core/src/beat_markers.rs`), set with `SetBeatMarkers` (one undo step,
  `None` removes them). The tempo is the file's: views multiply it by the clip's
  speed. A split gives both parts the markers; each plays the ones in its range.
- The engine's `BeatAnalysisRequest` (`kadr-engine/src/beat_analysis.rs`)
  records the clip, its media and file path when it starts; the result lands
  only while the clip still plays the same media from the same file
  (`still_fits`), in the same opening of the project. Cuts, trims, moves and
  speed changes meanwhile do not matter: the beats are in source time.
- The desktop runs it as the other analyses (decision 0030 rules): a slot in
  `AppState` (`beat_analyses`) stopped with the project's other analyses,
  numbered requests in the front end's `beats` store, which forgets on
  `onProjectLeft`. Claude's `detect_beats` runs it during the call;
  `get_beats` lists the beats a clip plays in timeline time.
- The timeline draws each beat the clip plays as a thin line (taller when
  marked), and clip edges snap to the beats of the other clips.

## Consequences

- Beats stay right through editing, and Claude can cut on the beat with the
  times `get_beats` gives.
- File format 12 adds `beat_markers` to clips (older files: none).
- Replacing a clip's media (`ReplaceClipMedia`, phase 8m) drops its beats: they
  were found in the old file. A freeze frame plays no sound, so it gets no beats
  (nor sound effects) from the clip it holds; a duplicated clip keeps them.
- Detection accuracy is measured on click tracks at several tempos (every click
  within 20 ms, the tempo within 2 %) and a synthetic music-like track with
  eighth notes (90 % of the beats within 30 ms, not the off-beats)
  (`beat_detection.rs` tests).
  Real music with a weak beat may give no steady tempo; the markers are then
  the onsets.

# 0142. A clip's sound and speed on the phone

- Status: Accepted
- Date: 2026-12-21

## Context

On the computer, a clip's sound (volume, fades, effects, loudness, decisions
0085 to 0087 and 0110) and its time (speed, speed curves, playing backwards,
the pitch, decisions 0111, 0115 and 0116) are set in the inspector, through
edit requests the shared editing layer already has. The phone had none of
them (phase 9m of the mobile catch-up).

Two things differ on the phone:

- **Its main track is magnetic** (decision 0141): nothing the phone does may
  leave a gap there. A speed changes a clip's length; on the computer the
  later clips stay where they are, and a clip made slower that would run into
  the next one is refused.
- **Loudness is measured in the background** (decision 0086), by
  `loudness_jobs.rs`, which lived in the desktop's back end.

## Options considered

1. **Change the speed, then move each later clip** with the existing
   commands. Several undo steps for one gesture, and a slower clip is refused
   before the later clips can move (each command is checked on its own).
2. **A request option, `movesLaterClips`**, on `setClipSpeed` and
   `setClipSpeedCurve`. When it is set, the shared layer works out the clip's
   new end on a copy of the project, then, in the same undo step, opens room
   at the clip's old end before it grows (`InsertTimeInTrack`, decision 0141)
   or removes the empty stretch after it shrinks (`RemoveTimeFromTrack`, new).
   Subtitle cues after the clip move with the later clips. The computer keeps
   its own rule by leaving the option off (its default).

## Decision

Option 2, and `loudness_jobs.rs` moves into `kadr-app-backend` (the desktop
re-exports it, as it does the other shared modules).

- **Sound** (a selected video with sound, or a sound on a sound lane) opens a
  sheet: the volume at the playhead (0 to 200 %, further for a clip set
  louder on the computer; a keyframe is set there when the volume is
  animated), the fade in and out (up to 10 s, or the clip's length), a voice
  preset or none (`applyVoicePreset`, which replaces the clip's effects), the
  clip's effects turned off or removed, *Even out the loudness*, and, for a
  main-track video, *Extract the sound*. A slider's value is sent when the
  finger lifts.
- **Even out the loudness** measures the clip on a thread of the back end,
  with its progress and *Stop*, then sets its volume so it sounds as loud as
  online videos (−14 LUFS), in one undo step, only on the opening it started
  on and only if the clip did not change meanwhile. Opening, creating or
  closing a project stops it, like the other analyses.
- **Extract the sound** moves a main-track video's sound to a sound lane
  (`extractAudio`), selects it there and closes the sheet.
- **Speed** (a selected video or sound; not a photo) opens a sheet: 0.5×, 1×,
  1.5×, 2× and 3× as buttons, a slider for the others (0.1× to 16×, evenly
  spaced in ratios), the five ready-made speed curves or none, *Play
  backwards* (pictures and sound), and whether voices keep their pitch. On the
  main track, the clips after the clip follow its end; on a sound lane, the
  next sounds stay, and a sound made slower that would run into the next one
  is refused, as on the computer.
- The sheets keep the clip and the opening they were opened on, as the blur
  tool does: a project opened meanwhile closes them, and a deleted clip too.

## Consequences

- One gesture is one undo step, the later clips' move included.
- A speed curve's points, the equaliser's bands and the other effects'
  settings stay on the computer; the phone offers presets.
- The words of subtitle cues over a clip whose speed changes are not retimed
  (on the computer neither): the cues after it move with the later clips.
- `RemoveTimeFromTrack` is an ordinary command (checked before any change,
  reverted exactly), refused when a clip runs into the stretch.

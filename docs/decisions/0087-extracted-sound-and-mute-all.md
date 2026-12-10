# 0087. Extracting a video's sound: the same file on an audio track, the video silenced; "mute all" mutes the tracks with sound

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8k asks to "extract the audio" of a video clip, as CapCut does: the sound
becomes a clip of its own on an audio track, in sync, which can then be moved,
cut, faded or muted apart from the picture, in one undo step. It also asks to
mute every track at once.

## Options considered

For the extraction:

1. **Write the sound to a new file** (WAV) and import it. A real file to manage,
   disk space, and a file the project depends on that the user never chose.
2. **A clip of the same video file on an audio track**, playing only its sound:
   same source range and speed, same moment, the video's volume and fades
   carried over; the video's volume set to 0.
3. **Mark the video "sound detached"** and draw the sound separately. A new
   concept in every interface and in the mixers.

For "mute all": a project-level master mute (a new setting in the file), or
muting every track that plays sound with one command.

## Decision

- Extraction is option 2, the command `ExtractClipSound`: the new clip goes on
  the lowest audio track free over the clip's time, or on a new audio track
  ("Audio N") added on top; it copies the video's content (file, range, speed),
  its volume curve and its fades; the video gets a constant volume of 0 and no
  fades. One undo step brings everything back. It is refused for a clip on an
  audio track, without sound or picture, or already silent everywhere (its
  sound extracted before: extracting again would make a silent copy).
- A video on an audio track **shows no picture**: `validation.rs` treats it as
  sound only, so it takes no transition or picture effect, and every interface
  shows it as a sound clip (the desktop app's view gives it the kind `audio`, so
  the timeline's placement rules, `placement.ts`, need no change; Claude's views
  call it `audio`). The mixers already play any clip with sound on any track.
- "Mute all" is `SetTracksMuted` on the tracks that play sound
  (`Project::track_ids_with_sound`: audio tracks, and video tracks holding a
  video with sound), one undo step; nothing new in the file. Unmuting all is the
  same command. The desktop app also has a **preview-only** volume and mute,
  kept in the app's preferences, which never change the project.

## Consequences

- No new file, no format change for the extraction: a project with extracted
  sound opens in any Kadr of format 8.
- The extracted sound and the picture stay in sync only until one of them is
  moved: clips have no links between tracks (decision 0051 noted the same).
- Analyses that look for pictures (blur, stabilisation) must keep ignoring
  clips on audio tracks; they ask whether a clip shows a picture, not its
  file's kind.

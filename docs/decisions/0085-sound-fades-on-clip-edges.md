# 0085. Sound fades: two lengths stored on the clip, multiplying its volume

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8k asks for one-click fades: the sound of a clip rises from silence at its
start and falls to silence at its end. Kadr could already do it by hand with
volume keyframes (phase 8d), but a fade made of keyframes has three problems:

- it does not stay at the clip's edge: trimming the clip's start cuts into the
  fade-in or leaves it in the middle, and splitting puts half a fade on each part;
- it replaces the clip's own volume curve: a clip whose volume is already
  animated (music ducked under a voice) cannot also fade;
- it is hard to show and change as "a fade of 2 s": the interface and Claude
  would have to recognise a pattern of keyframes.

The export mixer (`export/audio_mixer.rs`) and the preview's mixer
(`TimelineSoundMixer`) must play fades identically, and the mixer is shared by
Android, so the rule must live in the engine, not in an interface.

## Options considered

1. **Generate volume keyframes** when the user asks for a fade. No format
   change, but every problem above.
2. **A fade effect** in the clip's effect list. Effects are for pictures today;
   ordering and enabling rules would have to be invented for sound.
3. **Two lengths on the clip** (`Clip::sound_fades`: `fade_in`, `fade_out`), like
   transitions at clip edges (decision 0050): a gain from 0 to 1 over the first
   `fade_in`, from 1 to 0 over the last `fade_out`, multiplied with the volume.

## Decision

Option 3.

- `SoundFades { fade_in, fade_out }` (`kadr-core/src/sound_fades.rs`), both
  `TimeSpan`s, zero meaning no fade, at most 60 s each (the transitions' limit).
  Only clips with sound may have them (`validation.rs`); removing fades is
  allowed on any clip.
- Fades are **linear in amplitude** and **multiply the volume curve** (constant
  or keyframed). Fades longer than the clip together are shortened in
  proportion when played (`fitted_edge_durations`, as transitions), so trimming
  is never refused because of them.
- Fades belong to the **edges**: a trim keeps them at the new edges, a split gives
  the first part the fade-in and the second the fade-out, `RemoveClipParts`
  keeps them on the outer pieces.
- One function, `SoundFades::gain_curve`, is used by `clip_gain`, which both
  mixers already share: the preview plays exactly what the export writes
  (`timeline_sound.rs` tests compare them).
- File format 7 adds `sound_fades` to every clip; older files get none.
- `SetSoundFades` sets both lengths in one undo step. The desktop app sends only
  the fade that changed (`changes`), Claude's `set_sound_fades` likewise.

## Consequences

- One click (or one tool call) makes a fade that survives editing, and
  `get_clip`, the inspector and the timeline show it as two numbers.
- A volume keyframe at the clip's start and a fade-in both apply: the user sees
  the volume curve and the fade ramp separately.
- Fades are linear; an equal-power or logarithmic curve would be a new field
  (and a format change) if users ask for it.

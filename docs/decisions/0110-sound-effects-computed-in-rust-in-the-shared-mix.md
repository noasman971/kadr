# 0110. Sound effects: clip effects computed in Rust, in the mix both outputs share

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8p asks for sound effects on clips: an equaliser, an echo, a reverb, a
pitch shift that keeps the clip's length, and ready-made voices (deeper,
higher, robot, telephone, radio). Each must be heard the same way in the
preview, in the export and on Android, and can be turned off without losing
its settings.

The export decodes a clip's sound with FFmpeg's filter graph (`atrim`,
`atempo`); the preview's `TimelineSoundMixer` and the export's mixer then share
`clip_gain` for the volume and fades (decision 0085). Android has no FFmpeg
(decision 0040): its backend decodes with MediaCodec.

## Options considered

1. **FFmpeg filters** (`equalizer`, `aecho`, `afreqshift`, `rubberband`…) in the
   decoding graph. Little code, but Android cannot run them, the preview would
   need the same graph for every seek, and some filters (`rubberband`) are not in
   every FFmpeg build.
2. **A separate effect pass per output** (export and preview each). Two
   implementations that drift apart: what CLAUDE.md warns about for volumes.
3. **Plain Rust DSP in `kadr-media::sound_processing`**, applied to each clip's
   decoded sound by one recipe (`kadr-engine/src/clip_sound.rs`) that the
   export, the preview's mixer and the loudness measure all use.

## Decision

Option 3.

- The effects are `EffectKind` variants (`Equalizer`, `Echo`, `Reverb`,
  `PitchShift`, `kadr-core/src/sound_effect.rs`) in the clip's effect list, like
  the picture effects: an id, `is_enabled`, undo through the existing effect
  commands. A clip has at most one of each kind (`validation.rs`), and only a
  clip with sound may have them.
- They apply in a **fixed order**, whatever the list's order: pitch shift,
  equaliser, echo, reverb (`SoundEffectChain`). A voice preset is a list of
  effects (`VoicePreset::effects`); `SetSoundEffects` replaces the clip's sound
  effects with it in one undo step, and the effects stay editable afterwards.
- The DSP: RBJ biquads (shelves, a peak, fourth-order Butterworth cuts) for the
  equaliser, a delay line with feedback for the echo, Freeverb (8 combs, 4
  all-passes, the right channel's lines 23 samples longer) for the reverb, and
  WSOLA plus a windowed-sinc resampler for the pitch shift. Everything works on interleaved
  stereo `f32` at the mix's rate and is deterministic.
- `ClipSoundRecipe` describes a clip's sound before its volume: what to decode,
  whether to stretch it (decision 0111) and the effect chain. The export mixer
  and `TimelineSoundMixer` render a clip's sound from it, and so does the
  loudness measure when the recipe processes the sound. Effects need the sound
  before them (an echo repeats what came earlier), so a processed clip's sound
  is always made **whole, from its start**; the preview keeps it by recipe, so a
  seek inside the clip reuses it.
- The effects are cut at the clip's end: an echo or reverb tail does not ring
  past it (the next clip's sound is not touched).

## Consequences

- The preview plays exactly what the export writes, on every platform, and
  normalising the loudness measures the sound with its effects.
- A processed clip's sound is decoded and processed whole before it plays: a
  long clip with effects takes a moment to start in the preview, once.
- New sound effects go in `SoundEffectChain` at a fixed place in the order,
  with their limits in `validation.rs` and a format version bump (CLAUDE.md).

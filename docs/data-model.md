# Data model

This is a guided tour of `kadr-core`: what a project is made of, how it changes, and
how it is saved. Every type mentioned here is documented in detail by
`cargo doc -p kadr-core --open`.

## The big picture

```mermaid
flowchart TD
    session[EditSession<br/>undo / redo] -->|owns| project[Project]
    project --> settings[ProjectSettings<br/>canvas, frame rate, audio rate, background]
    project --> assets[MediaAsset list<br/>imported files]
    project --> timeline[Timeline]
    project --> allocator[IdAllocator]
    timeline --> tracks[Tracks, bottom to top]
    tracks --> clips[Clips, sorted, never overlapping]
    tracks --> subtitle_style[SubtitleStyle<br/>subtitle tracks only]
    clips --> content[ClipContent<br/>MediaSegment, TextContent or SubtitleCue]
    clips --> properties[Volume, opacity, position, scale, rotation<br/>AnimatedValue with keyframes]
    clips --> crop[Crop]
    clips --> effects[Effects<br/>colour adjustment, colour LUT, chroma key,<br/>sharpening, vignette, tracked blur, stabilisation]
    clips --> compositing[Blend mode, background fill]
    clips --> transitions[Entry and exit transitions<br/>videos and images]
    content --> animations[Entry and exit animations<br/>texts]
```

## Time

Video editing needs exact time. Kadr counts time in integer **ticks**:
1 second = 705 600 000 ticks (one tick is a *flick*). Frame durations of every common
frame rate (24, 25, 30, 50, 60, 120 fps, NTSC 30000/1001…) and sample durations of
every common audio rate (44.1 kHz, 48 kHz…) are whole numbers of ticks, so cuts land
exactly on frames.

| Type | Meaning |
|---|---|
| `Timestamp` | A point in time, on the timeline or in a source file |
| `TimeSpan` | A length of time |
| `FrameRate` | An exact fraction, e.g. `30000/1001`; converts frame numbers ↔ timestamps |

Floating-point seconds only appear at the edges: reading input from a person or from
Claude (`Timestamp::from_seconds(2.5)`), and displaying values (`12.345 s`).

## Identifiers

Every media file, track, clip and effect gets a number from a **single counter**
(`IdAllocator`) stored in the project. Numbers are never shared between two objects,
even of different kinds, so "object 12" is never ambiguous. Each kind has its own type
(`ClipId`, `TrackId`, `MediaAssetId`, `EffectId`), so they cannot be mixed up.

## Media assets

A `MediaAsset` describes an imported file: path, display name, kind (video, audio,
image), duration, picture size, frame rate and audio format. Still images have no
duration and can be shown for any length of time. `kadr-media` fills these
descriptions in when importing (phase 2).

## Timeline, tracks and clips

- Tracks are stacked **bottom to top**: for video, track 0 is drawn first and each
  following track on top of it.
- A **video track** holds videos, images and texts. A video clip also plays its sound.
- An **audio track** holds anything with sound (music, voice-over, or the sound of a
  video). A video on an audio track plays **only its sound**: it shows no picture
  and takes no transition or picture effect (an extracted sound, decision 0087).
- A **subtitle track** holds subtitle cues only, all drawn with the track's
  `SubtitleStyle` (font, size, colour, outline or box, position). It sits in the same
  stack as video tracks. See [subtitles.md](subtitles.md).
- On one track, clips are sorted by start time and **never overlap**.

A `Clip` has:

| Field | Meaning |
|---|---|
| `content` | `Media(MediaSegment)`: a range of a source file (`source_start`–`source_end`) played at a `PlaybackSpeed` or along a `SpeedRamp`, in a `PlaybackDirection`, its sound keeping its pitch or not at one speed (`keeps_pitch`, decision 0111; a speed curve always keeps it); `Text(TextContent)`: words, duration and style; `Subtitle(SubtitleCue)`: words (with `<i>`, `<b>` and line breaks) and duration, styled by the track; or `FrozenFrame(FrozenFrame)`: one moment of a video (`source_time`) held for a `duration`, with no sound (a freeze frame, decision record 0097) |
| `timeline_start` | Where the clip starts on the timeline |
| `volume_multiplier`, `opacity` | Animatable values |
| `sound_fades` | `fade_in` and `fade_out` lengths (zero: none, at most 60 s): the sound rises from silence and falls back to it at the clip's edges, multiplying the volume. Only on clips with sound; kept at the edges by trims and splits (decision 0085) |
| `transform` | Position (from the canvas centre), scale (1 = fits the canvas), rotation, crop, and since format 9 `is_flipped_horizontally` and `is_flipped_vertically` (mirroring the cropped picture around its centre, before scale and rotation; crop and blur regions stay in the source's pixels, decision record 0098) |
| `effects` | Picture effects, applied in a fixed order, and sound effects (see [Effects](#effects)) |
| `beat_markers` | The beats found in the clip's sound, or none: the part of the file analysed, the tempo in beats per minute (the file's; none without a steady tempo) and each beat's **source time** and strength (0 to 1). In source time, they follow moves, trims, splits, speed changes, speed curves and playing backwards; `Clip::beats_on_timeline` places them, in timeline order. Replacing the clip's media drops them; a freeze frame has none (decision 0112) |
| `entry_transition`, `exit_transition` | How a video or image enters and leaves the picture: a style (33 kinds, some with a direction, `transition_style.rs`) and a duration |
| `lent_to_transition` | How much earlier the clip ends to lend its last pictures to the transition at the cut after it (zero for most; left out of the file then, decision 0154). Set with `SetLentPictures`; only the phone's edits lend. Making the end longer uses it up, a split keeps it on the last part |
| `blend_mode` | How its picture combines with what is below: `normal` (default), `multiply`, `screen`, `overlay`, `add`, `darken`, `lighten`, `soft_light`, `difference` (format 10, decision record 0105). Videos, images and texts |
| `background_fill` | `None`, or what fills the canvas around a video or image that does not cover it: `{"type": "blurred_copy", "blur_strength": 0–1}` or `{"type": "color", "color": …}` (format 10, decision record 0106) |

A text's `TextStyle` holds its font, size, colour and alignment, and since format 7
(phase 8l, decision record 0090) `is_bold`, `is_italic`, `is_underlined`,
`letter_case` (`as_typed`, `uppercase`, `lowercase`, `title_case`: shown, never
applied to the stored words), `letter_spacing_in_pixels`, `line_spacing` (a multiple
of the usual distance), and four optional effects: `outline` (colour, width), `shadow`
(colour, offsets, softness), `glow` (colour, radius, strength) and `background` (a box:
colour, padding, corner radius). `None` means off. `SubtitleStyle` shares the italics,
case, letter spacing, shadow and glow. `TextStyleChanges` describes a change to part of
a style (each field optional, each effect removed or changed); the app and Claude's
tools both read their requests into it. Named looks (`TitleStylePreset`, decision
record 0091) are copied into a title, never referenced.

A text's content also holds its `entry_animation`, its `exit_animation` (28 styles) and
since format 15 its `loop_animation` (12 styles, each with a `period`). They are explained
in [transitions-and-text-animations.md](transitions-and-text-animations.md).

The duration of a media clip is computed, not stored: source range ÷ speed. Speeds are
exact fractions too (1.5× is stored as 3/2). A freeze frame's duration is stored, like
a text's; its source time never changes with the timeline time, so everything that
decodes its picture reads that one moment. Code that needs a clip's file, whatever its
content, asks `Clip::media_asset_id` (media clips and freeze frames).

### Speed curves and playing backwards (phase 8q)

A media clip can follow a **speed curve** instead of one speed
(`MediaSegment::speed_ramp`, decision record 0115): speed keyframes in *curve time*,
whole thousandths from 0.1× to 16×, linear, eased or held between them (the curves
of decision record 0054 whose integral is a polynomial; no Bézier). The clip shows a
window of its curve (`SpeedRamp { curve, curve_time_at_clip_start,
timeline_duration }`), so splitting a clip gives both parts the same curve with
different windows. The moment of the file shown is the **exact integral** of the
speed since the curve's start, computed with integers of any size and rounded down
to a tick once; the clip's length is the last moment whose integral stays within its
range. Before the first keyframe the first speed applies, after the last one the
last speed (a trimmed-longer clip continues its curve).

Interfaces give curves as shapes, points placed by their share of the clip
(`SpeedShapePoint`, 0 to 1), fitted to the clip by `speed_curve_fitting`; the
presets (`SpeedRampPreset`: montage, hero, bullet, flash in, flash out) are shapes.
When a curve changes a clip's length, **its start stays and its end follows**; later
clips do not move, and a clip that would overlap the next one is refused (Claude's
tools can move the later clips by the same amount, `shift_later_clips`).

A clip also has a **direction** (`PlaybackDirection`: `Forward`, `Reversed`,
`ReversedWithoutSound`; decision record 0116). Reversed, the clip's start shows the
end of its range: at clip time τ it shows `source_end − 1 tick − played(τ)`, where
`played` is the constant-speed or curve mapping. Its handles flip (before the start
the file continues later, after the end earlier). Keyframes, crop and transforms
stay in clip time; blur regions and stabilisation stay by source time.

Code mapping a clip's time to its file must go through
`MediaSegment::source_time_continued_at` / `Clip::source_time_at`, and from the file
back to the timeline through `Clip::timeline_range_showing_source`, never
`source_start + speed × t`.

## Animation

An `AnimatedValue` is either a constant or a curve defined by `Keyframe`s. Keyframe
times are measured **from the start of the clip**, so moving a clip moves its
animation. Between two keyframes the value follows the first keyframe's
`Interpolation` (decision record 0054):

| Curve | Shape (p: share of the time between the keyframes) |
|---|---|
| `Linear` | p |
| `EaseIn` | p²: starts slowly |
| `EaseOut` | 1 − (1 − p)²: slows down as it arrives |
| `EaseInOut` | 3p² − 2p³ (smoothstep) |
| `Hold` | keeps the value, then jumps to the next one |
| `CubicBezier` | a curve shaped by two handles, as CSS `cubic-bezier(x1, y1, x2, y2)` |

- A Bézier curve's handles (`BezierHandle { time_fraction, progress_fraction }`) are
  from 0 to 1 on both axes: the curve never goes back in time, and **every value
  stays between its two keyframes**, so the rule on keyframe values covers every
  moment. Its value is found by Newton's method, then bisection, in `f64`; preview
  and export both call `AnimatedValue::value_at`.
- `Interpolation::as_bezier_curve` gives the Bézier shape of each preset (handles at
  ⅓ and ⅔), so a curve editor can start from it without changing anything.
- Splitting a clip splits its animations: each part gets a keyframe at the cut, so
  linear and hold animations look exactly the same afterwards; an eased or Bézier
  stretch containing the cut follows the same curve again over each shorter part.
- Trimming the start shifts the keyframes so the animation stays aligned with the
  picture.
- Changing the speed, the speed curve or the direction keeps keyframes where they are
  on the timeline (clip time).
- Setting a constant value on an animated property is refused: set a keyframe instead.

## Effects

| Effect | What it stores |
|---|---|
| `ColorAdjustment` | Exposure (stops), contrast, saturation, temperature, and since format 10 tint, hue (degrees, ±180), highlights and shadows (±1) |
| `ChromaKey` | The key colour, similarity, softness and spill suppression, each 0 to 1 (format 10, decision record 0107). At most one per clip |
| `Sharpen` | An amount from 0 to 1 (format 10). At most one per clip |
| `Vignette` | An amount and a softness from 0 to 1 (format 10). At most one per clip |
| `ColorLut` | The path of a `.cube` file and a strength from 0 to 1. Only the path is stored, never the table; the rules check only that it names a `.cube` file, never that it exists (a moved LUT must not make the project impossible to open). Reading it is the engine's job ([rendering.md](rendering.md#colour-luts), decision record 0052) |
| `TrackedBlur` | Style (gaussian, pixelate, solid fill), shape (rectangle, ellipse), margin, edge softness, and `RegionSample`s: where the hidden region is, **indexed by source time** so the blur stays on the face after trims and splits, with the tracker's confidence (confident, uncertain, lost) and who placed it (user, tracker, manual correction); boxes placed by hand (`HandPlacedBox`, a frame's source time and a region), which pin the drawn path, and stretches without blur (`BlurOffStretch`, source times, the end open or excluded), where it hides nothing (decision 0130) |
| `Stabilization` | The smoothing (seconds of the source file, 0.1 to 10, 0.5 by default), the zoom that keeps the moving edges outside the frame (1 to 1.2, derived from the path by the engine), the picture size the path was measured in, and the camera's **raw measured path**: one `CameraPathSample` per analysed frame, **indexed by source time** (shift in pixels, clockwise rotation in degrees and scale since the path's first frame, and whether the motion from the previous frame was measured). The path is smoothed when the clip is drawn, so a new smoothing needs no new analysis and a split or trim never changes a frame's correction. It is kept as an `Arc<[CameraPathSample]>`: splits, undo records and smoothing changes share one path instead of copying it |

Whatever the order of a clip's effects list, they apply in a fixed order (decision
record 0108): tracked blurs on the source picture, then the stabilisation (it moves
the picture inside the layer's window), the sharpening, the chroma key, the colour
adjustments (in list order), the colour LUT and the vignette; then the clip's opacity
and its blend mode.

Sound effects (phase 8p, decision 0110) are effects of the same list, on clips with
sound only, one of each kind per clip, applied to the sound in a fixed order too:

| Effect | What it stores |
|---|---|
| `PitchShift` | Semitones (−12 to 12, fractions allowed); the length does not change |
| `Equalizer` | Low, middle and high gains (±24 dB) and their frequencies (20 Hz to 20 kHz), an optional low cut and high cut |
| `Echo` | Delay (0.001 to 2 s), feedback (0 to 0.9), the first repeat's volume (0 to 1) |
| `Reverb` | Room size, damping and mix, each 0 to 1 |

A `VoicePreset` (deeper, higher, robot, telephone, radio) is not stored: it is a list
of these effects, which `SetSoundEffects` puts on the clip in place of its sound
effects.

A stabilisation's lookups all follow the decoder's rule, the last sample at or before
a time, and never interpolate: `sample_index_at` finds the sample whose frame shows
at a source time, `frame_time_for` gives the moment to decode (the sample's own time
inside the analysed part, so the rendered frame is exactly the measured one, even in
files with uneven frame spacing), `analysed_range` and `covers` say which part of the
file was analysed (the clip and a margin around it), and `unmeasured_ranges` lists
the moments the motion could not be measured (cuts, frames that could not be
followed).

## Commands and undo

A project can be read freely but **only changed through commands**. Each command is
a small struct implementing `EditCommand`:

- `apply` either succeeds or fails **without changing anything**;
- `revert` restores the project exactly, including the identifier counter, so redo
  gives back the same identifiers.

| Area | Commands |
|---|---|
| Project | `ChangeProjectSettings` |
| Media | `ImportMedia`, `RemoveMedia` (refused while clips use it) |
| Tracks | `AddTrack`, `RemoveTrack`, `SetTrackMuted`, `SetTrackHidden`, `SetTracksMuted` (many tracks, one step: "mute all") |
| Clips | `AddClip`, `RemoveClip`, `MoveClip`, `TrimClip`, `SplitClip`, `RemoveClipParts` (cut ranges out and close the gaps on the clip's track and on the subtitle tracks: silence removal), `SetClipSpeed`, `SetClipSpeedRamp`, `SetClipDirection`, `SetClipPropertyValue`, `SetClipCrop`, `SetClipFlip`, `SetClipText`, `SetClipBlendMode`, `SetClipBackgroundFill` |
| Clip operations (phase 8m) | `DuplicateClip` (everything copied with new identifiers, on the same track at the first free place from the original's end, decision record 0095), `ReplaceClipMedia` (same place and settings; `MediaReplacement::plan` says beforehand which analyses go and whether the clip gets shorter, decision record 0096), `FreezeFrame` (cut, insert a `FrozenFrame`, push the rest of the track and the subtitles, decision record 0097), `RemoveClipsAndCloseGaps` (ripple delete, decision record 0099) |
| Subtitles | `AddSubtitleCues`, `SetSubtitleStyle`, `SetSubtitleCueText`, `SetSubtitleCueTiming`, `MergeSubtitleCues`, `RemoveTimeFromSubtitleTracks` (cues follow the timeline; `SplitClip` shares a cue's words) |
| Keyframes | `SetKeyframe` (add, or replace the one at that moment), `MoveKeyframe` (keeps its value and curve; may pass others, never lands on one), `RemoveKeyframe` (`.keeping_the_value_when_last()` keeps the last keyframe's value instead of the value from before the animation) |
| Effects | `AddEffect`, `RemoveEffect`, `ReplaceEffect`, `SetEffectEnabled` |
| Transitions | `SetClipTransition`, `SetTransitionsAtCuts`, `RemoveTransitions`, `SetLentPictures`, `SetTextAnimation` |
| Sound | `SetSoundFades`, `ExtractClipSound` (the video's sound on an audio track, the video silenced), `ScaleClipVolume` (multiplies the volume curve, keeping its shape: loudness normalisation) |

### The edit session

`EditSession` owns the project and the history:

- `execute(command)` applies one command as one undo step;
- `transaction(label, |transaction| …)` applies several commands as **one** undo step,
  all or nothing — a request from Claude that changes ten things is undone with a
  single Ctrl+Z;
- `execute_all(label, commands)` does the same for a ready-made list and says which
  step failed;
- `undo()`, `redo()`, `next_undo_label()`, `undo_history_labels()`.

After every command, the session runs `validate_project`. If a rule is broken, the
command is reverted and refused with `EditError::WouldMakeProjectInvalid`, whose
message names the objects involved, for example:

> the change was refused: clips 4 and 7 overlap on track 2 between 6.000 s and 8.000 s

## The rules (validation)

`validate_project` is the single place where every rule lives. It runs after every
command and on every loaded file.

- Settings: canvas sides between 16 and 8192 pixels and **even** (required by H.264),
  frame rate up to 240 fps, a standard audio sample rate.
- Identifiers: unique, and all smaller than the counter's next value.
- Media descriptions consistent with their kind.
- Clips: on a track of the right kind, showing an existing media file, inside the
  file's duration, not empty, not overlapping. A freeze frame holds a moment inside a
  video's duration, on a video track.
- Texts: not empty, a font name, a size between 1 and 2000 pixels; letter spacing
  within ±1000 pixels, line spacing from 0.5 to 4; an outline 0.1–200 pixels wide, a
  shadow's offsets within ±1000 and softness 0–500, a glow's radius 0.5–500 and
  strength 0–1, a box's padding and corners 0–1000 (`find_title_style_problem`, also
  used for saved looks). Subtitle styles share the letter spacing, shadow and glow
  rules.
- Subtitles: a subtitle track has a style, other tracks none; cues only on subtitle
  tracks, which hold nothing else; a cue has words (tags aside) and no placement,
  opacity, crop, effect or transition of its own; the style's font size (1–2000),
  margin (0–8192), outline width (0.1–100) and widest line (20–100 % of the canvas)
  are in range.
- Properties: inside their ranges (opacity 0–1, volume 0–4, scale 0.01–100…),
  keyframes in strictly increasing time order, Bézier handles from 0 to 1.
- Crop: each edge from 0 to below 1, opposite edges not removing the whole picture.
- Effects: picture effects only on clips with a picture, tracked blur and
  stabilisation only on media clips, settings in range, region samples sorted and
  well formed. A chroma key, sharpening or vignette only on videos and images, at
  most one of each per clip.
- Compositing: a blend mode other than normal only on a clip with a picture (never a
  subtitle cue); a background fill only on a video or image, its blur strength from
  0 to 1. A stabilisation's camera path is not empty, in strictly increasing
  time order, with finite values and a scale from 0.25 to 4; its analysed picture
  size is not zero. A clip has **at most one stabilisation** (two would correct the
  shake twice); the rule also settles a race between the user and Claude.
- Transitions only on videos and images, text animations only on texts; both last
  more than zero and at most 60 s (longer than the clip is fine: they are shortened
  to fit when drawn).
- Sound fades only on clips with sound, each at most 60 s (longer than the clip
  together is fine: they are shortened in proportion when played).

## The project file

A `.kadr` file is indented JSON:

```json
{
  "format_version": 14,
  "project": {
    "settings": { "canvas_size": { "width_in_pixels": 1080, "height_in_pixels": 1920 }, … },
    "media_assets": [ … ],
    "timeline": { "tracks": [ … ] },
    "id_allocator": { "next_raw_id": 17 }
  }
}
```

Times are stored as integer ticks. Colours are written `#RRGGBBAA`. A complete example
is kept as a snapshot test in
`crates/kadr-core/tests/snapshots/editing_scenarios__vertical_interview_project_file.snap`.

- `save_project_to_json` writes the file text; `load_project_from_json` reads it.
- When the format changes, `CURRENT_FORMAT_VERSION` goes up and a `Migration` is added;
  older files are upgraded step by step when loaded.

  | Version | Change |
  |---|---|
  | 1 | First format (phase 1) |
  | 2 | `entry_transition` and `exit_transition` on clips, `entry_animation` and `exit_animation` on texts (phase 8) |
  | 3 | The `color_lut` effect (phase 8c). Nothing to convert: the new number makes an older Kadr say "newer version" instead of "damaged file" |
  | 4 | The keyframe curves `ease_in`, `ease_out` and `{"cubic_bezier": {…}}` (phase 8e). Nothing to convert, for the same reason |
  | 5 | Subtitle tracks (`"kind": "subtitle"`) with their `subtitle_style`, subtitle cues (`"type": "subtitle"`) (phase 8g). Every track gets `"subtitle_style": null` |
  | 6 | The `stabilization` effect (phase 8d). Nothing to convert, for the same reason |
  | 7 | Title styling (phase 8l): every text style gets `is_bold`, `is_italic`, `is_underlined`, `letter_case`, `letter_spacing_in_pixels`, `line_spacing` and `outline`, `shadow`, `glow`, `background` (all off); every subtitle style gets `is_italic`, `letter_case`, `letter_spacing_in_pixels`, `shadow`, `glow` (off) |
  | 8 | `sound_fades` on every clip (phase 8k). Older clips get no fades |
  | 9 | Clip operations (phase 8m): every clip transform gets `is_flipped_horizontally` and `is_flipped_vertically` (off); freeze frames (`"type": "frozen_frame"`) |
  | 10 | Picture (phase 8o): every clip gets `"blend_mode": "normal"` and `"background_fill": null`, every colour adjustment `tint_shift`, `hue_shift_in_degrees`, `highlights_shift`, `shadows_shift` (0); the `chroma_key`, `sharpen` and `vignette` effects |
  | 11 | `direction` and `speed_ramp` on every media clip (phase 8q, decision records 0115 and 0116). Older clips play forwards, without a speed curve |
  | 12 | Sound effects (`equalizer`, `echo`, `reverb`, `pitch_shift` effects), `keeps_pitch` on media segments (true: older clips keep their pitch) and `beat_markers` on every clip (none) (phase 8p) |
  | 13 | `hand_placed_boxes` and `off_stretches` in tracked blurs, left out when empty (nothing to rewrite) (decision 0130) |
  | 14 | Thirty more transition styles, and `lent_to_transition` on clips, left out when zero. Nothing to convert (decision 0154) |
  | 15 | `loop_animation` on every text (none) and the new text animation styles (decision 0155) |

  The snapshots of versions 1 to 14 are kept as
  `crates/kadr-core/tests/fixtures/vertical_interview_format_1.kadr` to
  `…_format_14.kadr`; tests check they still open as the same project.
- `kadr_core::srt` reads and writes `.srt` subtitle files (text to cues and back);
  reading them from disk is `kadr_engine::subtitle_files`.
- A file from a **newer** Kadr is refused with a message asking to update, rather than
  losing data.
- Every loaded project is validated: a damaged file never reaches the editor.
- Writing to disk is left to `kadr-engine` (phase 2).

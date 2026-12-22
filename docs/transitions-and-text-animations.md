# Transitions and text animations

How videos and images enter and leave the picture, and how texts appear and
disappear. Code: `kadr-core` (`transition.rs`, `text_animation.rs`,
`transition_style.rs`, `cuts.rs`, the `SetClipTransition`, `SetTransitionsAtCuts`,
`RemoveTransitions`, `SetLentPictures` and `SetTextAnimation` commands),
`kadr-render` (`transitions.rs`, `transition_combining/`, `text.rs`),
`kadr-engine` (`export/clip_layers.rs`), `kadr-app-backend`
(`editing/transitions.rs`, `editing/cut_transitions.rs`). Why it works this way:
decision records [0050](decisions/0050-transitions-at-clip-edges.md),
[0058](decisions/0058-transitions-at-every-cut.md) (every cut at once) and
[0154](decisions/0154-many-transitions-and-borrowed-pictures.md) (thirty more
styles, pictures borrowed by a transition).

## Transitions belong to clip edges

Every video or image clip has an optional **entry transition**, played over its
first moments, and an optional **exit transition**, played over its last moments.
They stay inside the clip's own time range: adding one never moves a clip nor
changes the length of the timeline.

What a transition does depends on what touches that edge **on the same track**:

| Touching the edge | Entry transition | Exit transition |
|---|---|---|
| Nothing | The clip appears over what is below it (lower tracks or the background colour): a fade from black, a slide in… | The clip disappears the same way |
| Another clip | That clip keeps showing **underneath** while this one comes in: a fade becomes a dissolve, a slide pushes it out | The next clip shows underneath while this one leaves |

So "a dissolve from clip 4 to clip 7" is an entry fade on clip 7. The renderer would
also play an exit fade on clip 4, but the app, Claude's tools and the commands
below keep **one transition per cut**, the entry of the clip after it: setting a
transition at a cut clears the exit of the clip before (decision record 0058).

### Cuts

A **cut** is where a clip ends and another one starts, at the same moment, on the
same video track (`cuts::find_cuts`). A cut takes a transition when the clip after
it is a video or an image; a cut into a text (which takes an animation) or a
sound-only clip is skipped.

When the clip before a cut has no picture left past it (it already runs to the end
of its file, or it is an image), its **last frame is held** for the rest of the
transition. Nothing is refused or shortened; `Cut::held_frame_duration` says how
long, and Claude's answers and the app's inspector and toast report it. The phone's
transitions borrow pictures instead ([below](#transitions-without-held-pictures)).

### The styles

| Style | Entering picture | Leaving picture | Touching clip |
|---|---|---|---|
| `fade` | Fades in | Fades out | Stays put: a dissolve |
| `slide` (`left`, `right`, `up`, `down`) | Comes in from one canvas away, moving that way | Goes out one canvas away, same way | Pushed along: the two pictures stay edge to edge |
| `zoom` `in` | Grows from half size while fading in | Grows to twice its size while fading out | Grows too, without fading |
| `zoom` `out` | Shrinks from twice its size while fading in | Shrinks to half size while fading out | Shrinks too, without fading |

For these three, positions and sizes follow an ease-in-out curve; opacity changes
linearly. The transition multiplies the clip's own (possibly keyframed) opacity and
scale and adds to its position, so it combines with any animation.

The thirty others combine two whole pictures, the **leaving** one (the clip before
the cut) and the **arriving** one (the clip after it), each drawn with everything it
has, tracked blurs included. Where nothing touches the edge, the missing side is
empty: what is below shows there.

| Category | Style | Directions | What happens |
|---|---|---|---|
| Basic | `dip_to_black`, `dip_to_white` | | Through a plain colour |
| Movement | `cover` | `left`, `right`, `up`, `down` | The arriving picture slides over the leaving one, with a shadow |
| | `reveal` | `left`, `right`, `up`, `down` | The leaving picture slides away and uncovers the arriving one |
| | `stretch` | `left`, `right`, `up`, `down` | The leaving picture is pulled out like rubber, the arriving one springs back |
| | `spin` | | Both turn, blurred by the turn |
| | `shrink` | | The leaving picture shrinks away over the arriving one, with a soft shadow |
| Blur | `blur_dissolve` | | A dissolve through a blur |
| | `zoom_blur` | `in`, `out` | A fast zoom, blurred along its way |
| | `whip_pan` | `left`, `right`, `up`, `down` | A quick turn of the camera, blurred along its way |
| Light | `white_flash` | | A short burst of white |
| | `light_fade` | | The highlights bloom over the cut |
| | `film_burn` | | A warm light sweeps over the picture |
| Shapes | `wipe` | `left`, `right`, `up`, `down` | A soft edge crosses the picture |
| | `diagonal_wipe` | `left`, `right`, `up`, `down` | The same from corner to corner, an eighth of a turn clockwise from the direction |
| | `circle_open`, `circle_close`, `diamond`, `clock_wipe` | | The arriving picture opens in that shape (`circle_close`: the leaving one closes) |
| | `blinds` | `horizontal`, `vertical` | Slats turn over one after the other |
| | `split_doors` | `horizontal`, `vertical` | The leaving picture splits in two halves that slide apart |
| | `slices` | | Strips slide away, every other one the opposite way |
| | `blink` | | Eyelids close and open |
| Effects | `pixelate` | | Squares grow, then shrink |
| | `glitch` | | The colours split and bands jump |
| | `noise_dissolve` | | The arriving picture grows in patches |
| | `vapour_wipe` | `left`, `right`, `up`, `down` | A wide edge of mist crosses the picture |
| | `wave` | `left`, `right`, `up`, `down` | A rippling edge crosses the picture |
| | `heat_haze` | | The air trembles during a dissolve |
| | `shake` | | The camera shakes, and the cut happens in the middle |

The default direction is the first one. Their easing is part of each style. How
they are drawn: [rendering.md](rendering.md#combined-transitions).

### The touching clip continues past its cut

During the transition, the touching clip is drawn as it looks at its own edge (its
keyframes held there), but its **picture keeps playing**: after the end of a clip,
the source file continues beyond the trimmed range; before the start of a clip, the
file is read from a little earlier. Professional editors call this spare material
"handles". Where the file has no more pictures, its last (or first) frame is held,
and the mapping the interfaces use holds it too (`clip_geometry`): the preview's
blur boxes, Claude's `get_frame` and `blur_region` with the clip's id, and the
moments to check go on there. Tracked blurs still apply there, using the source time, and their analysis covers
the handles the clip's neighbours show (`RegionTrackingRequest::for_clip`, from
`timeline_range_showing` in `export/clip_layers.rs`), so the blur keeps following
the face past the cut. A blur analysed before such a transition was set, or before
the clips were put end to end, holds its region from its first or last sample there,
whatever the face does: the timeline and Claude list those frames as **lost**
moments to check (`kadr_engine::tracked_blur_ranges_to_check`, computed when asked,
nothing stored), and the preview and the render treat them as lost frames
(`TrackedBlur::region_shown_at`: a dashed box, the wider margin). Correcting the
blur on one of them analyses them: the correction
runs on to the end of the handles, and there it always takes the new analysis.

### Durations

- A transition lasts more than zero and at most 60 seconds.
- If a clip is shorter than its two transitions together, both are **shortened in
  proportion** when drawn, so that trimming or splitting a clip is never refused
  because of its transitions.
- Splitting a clip keeps the entry transition on the first part and the exit
  transition on the second part.
- Sound is not changed by transitions; volume keyframes fade it.

### Transitions without held pictures

The phone's requests (`setTransitionAtCut`, `removeTransitionAtCut`,
`applyTransitionAtEveryCut`, `removeTransitionsAtEveryCut`;
`editing/cut_transitions.rs`) never freeze a picture. When the file of the clip
before the cut has too few pictures left after it, on the main track (the bottom
video track), that clip **lends** its last ones: it ends earlier by the missing time,
and the later clips and the subtitles close up, as for a trim. Its last pictures then
play under the entering clip instead of alone before it, and the edit gets shorter by
as much.

- The clip remembers the loan (`Clip::lent_to_transition`). Changing the duration
  gives back or borrows the difference, and removing the transition gives everything
  back; what its file no longer has (it was trimmed meanwhile) is left out.
- The duration is shortened to the longest one that shows only real pictures, in the
  project view as `transitions.longestTransitionTicks`: at most the entering clip,
  5 s, and what the clip before has after the cut plus what it can lend. A clip that
  lends keeps 0.1 s between its own two transitions. A photo or a freeze frame has no
  limit of its own.
- Other tracks never close up: a transition there is as long as the file goes on past
  the cut, and holds the last picture only when nothing is left.

On the computer and with Claude's tools a transition never moves a clip.

## Text animations

Text clips take **text animations** instead of transitions: an **entry** and an
**exit**, with the same timing rules, and since format 15 (decision record 0155) a
**loop** that plays for as long as the title stays between them. They act on the
letters themselves and move by distances that follow the font size.

Each entry has its unit: the whole title, its lines, its words or its letters. An
exit plays its entry backwards (a typed text is erased from its last letter); a
slide is the exception and goes on the same way.

| Moves | Styles |
|---|---|
| The whole title | `fade`; `slide` (`up`, `down`, `left`, `right`: 1.5 font sizes, fading in); `pop` (grows from nothing, 10 % too large, settles); `zoom_in`; `zoom_out` (shrinks into place); `blur_in`; `glow_in` (a bright light calms down); `wipe` (uncovered from the left behind a soft edge); `swing` (a hanging sign coming to rest); `spin_in`; `stamp` (falls from a large size, then shakes) |
| Line by line | `line_reveal` (each line rises out of a hidden edge under it) |
| Word by word | `word_by_word` (fades in); `word_pop`; `elastic_slide` (shoots in and springs back) |
| Letter by letter | `type_on`; `cursor_typing` (with a blinking cursor); `rise_by_letter`; `drop_by_letter` (falls and bounces); `wave_in`; `bounce_by_letter`; `blur_by_letter`; `rotate_in`; `flip` (turns over like a card); `random_letters` (fades in, in no order); `neon_flicker`; `stretch` and `tracking_expand` (the letters close in, or spread from the middle) |

| Loop | What the title does, once every *period* |
|---|---|
| `pulse`, `float`, `swing`, `shake`, `blink`, `slow_zoom` | The whole title grows a little, drifts, rocks, trembles, goes out, or comes slowly closer |
| `wave`, `bounce`, `jelly` | The letters ride a wave, hop one after another, or squash and stretch |
| `neon_flicker`, `glow_pulse`, `rainbow` | Letters go out for an instant; the glow breathes; the colours of the rainbow run through the letters |

A loop's **period** is its speed, 0.2 to 60 seconds; each style starts with its own
(`TextLoopStyle::default_period`, 0.6 s for *shake* to 8 s for *slow zoom*). It gathers
strength once the entry is over and rests before the exit starts, so that neither
begins with a jump. The entry, the loop and the exit never play at the same time.

The text is always laid out whole, so letters already visible never move while
others appear. The letter (or word) being revealed fades in rather than popping.
Line breaks start a new word. The outline, the shadow and the glow follow the
letters; the box does not: it stays whole, and fades with the text.

Since phase 8j they are set from the app and by Claude:

- **In the app**, the title inspector's *Animation* section
  (`TextAnimationInspector.svelte`, its edits in `state/textAnimationEdits.ts`, back
  end `editing/text_animations.rs`): for the entry and the exit, a kind, a direction
  for a slide and a duration. Each change is one `setTextAnimation` request naming
  only what changes (`{ kind: "pop" }` keeps the duration); a new animation is a
  0.8-second fade (or slide up). `removeTextAnimation` removes one edge. *In
  between* chooses the loop and its period (`setTextLoop { changes: { kind,
  periodTicks } }`, `removeTextLoop`): another kind starts at its own speed unless
  a period is given.
- **By Claude**, `add_text` and `edit_text`'s `entry_animation` and
  `exit_animation` (`{ "style", "direction", "duration_in_seconds" }`, `"none"`
  removes) and `loop_animation` (`{ "style", "period_in_seconds" }`), in the same
  undo step as the text's other changes; see
  [mcp-server.md](mcp-server.md), "Content". `add_transition` on a text is refused
  with a pointer to them.
- **With a template** or a saved look, all three at once (below).

## Templates, letterings and fonts

Decision record 0155. What a title tool offers comes from one list, shared by both
apps (`kadr-app-backend`'s `text_library.rs`):

- **Templates** (`kadr-engine/src/text_templates.rs`, 33 in seven categories): a font,
  a look, a size, a place, an entry, a loop and an exit, written as plain data. The
  size is a fraction of the canvas's shorter side, made smaller when a line would be
  wider than 88 % of the canvas. Applying one (`applyTextTemplate`) keeps the words
  and the timing, and the place too once the user has moved the title; `addTextTemplate`
  adds a title made from one. One undo step each. A title keeps no link to its
  template: it holds plain values, like any other.
- **Letterings** ("effects"): the 23 built-in title styles
  (`kadr-core/src/built_in_title_styles.rs`), a look without animations
  (`applyTextEffect`, `addTextEffect`).
- **Saved looks** (decision record 0091) also keep the animations of the title they
  were saved from. A look saved from a still title changes no animation.
- **Fonts**: 34 families are part of Kadr ([rendering.md](rendering.md), "Fonts").
- **Tiles**: `draw_text_tiles` draws small moving pictures of any of them, with the
  export's own code, in one binary message (`decodeRgbaPictures`): a front end asks
  again with a later time to make them move.

To look at all of them after a change, draw contact sheets:

```powershell
cargo run --release -p kadr-engine --example text_contact_sheets -- <folder>
```

## Commands

| Command | Does |
|---|---|
| `SetClipTransition::new(clip_id, ClipEdge::Start or ClipEdge::End, Some(transition))` | Sets or replaces a transition (`None` removes it) |
| `SetTransitionsAtCuts::new(selection, transition)` | Sets the same transition at every cut of a `TransitionSelection`, clearing the exit of each clip before: `WholeTimeline`, `Tracks`, `Clips` (both edges of each) or `ClipStarts` (the cut before each clip, or its own start when nothing touches it). Refused when no cut there takes a transition |
| `RemoveTransitions::new(selection)` | Removes every transition of the selection (for `Clips`, also the touching edges of their neighbours). Refused when there is none |
| `SetLentPictures::new(clip_id, lent)` | Writes how much a clip lent to the transition after it. Moves nothing by itself |
| `SetTextAnimation::new(clip_id, ClipEdge::Start or ClipEdge::End, Some(animation))` | Sets or replaces a text animation (`None` removes it) |
| `SetTextLoopAnimation::new(clip_id, Some(loop_animation))` | Sets or replaces what a text does while it stays (`None` removes it) |

All are undoable like every command, one step each. Validation refuses transitions on text clips
(use a text animation) and on sound-only clips, and durations of zero or over 60 s.

## In the file

Since format version 2; the styles other than fade, slide and zoom, and a clip's
`"lent_to_transition"` (in ticks, left out when zero), since version 14:

```json
"entry_transition": { "style": { "type": "slide", "direction": "left" }, "duration": 282240000 },
"exit_transition": null,
```

and, inside a text's content:

```json
"entry_animation": { "style": { "type": "type_on" }, "duration": 564480000 },
"loop_animation": { "style": "wave", "period": 1128960000 },
"exit_animation": null
```

(`loop_animation` since format version 15.)

Durations are in ticks (705 600 000 per second).

## How it is drawn

1. For each video track, `kadr-engine` finds the clip under the playhead and, during
   one of its transitions, the clip touching that edge (`plan_track_layers`).
2. `kadr-render` turns where each clip is in its entry, loop or exit into a
   `LayerMotion` (opacity, offset, scale, turn) — `transition_motion` and
   `text_animation_frame` — and moves the layer's placement with it. A fade, a zoom
   or a drift never draws the letters again.
3. What happens **inside** a text's picture (letters, words or lines moving on their
   own, blurs, light, colours) is a `TextPose`: `TextRasterizer::rasterize_posed`
   draws the letters in it, and the frame composer draws again only when the pose
   changed ([rendering.md](rendering.md), "Animated titles").
4. Both renderers draw the moved layers like any others: no shader is specific to
   transitions, and `gpu_matches_cpu.rs` checks dissolves, pushes, zooms and
   animated texts on both.

Exports, the desktop app's preview and Claude's frames (`get_frame`) all go through
the same frame composer, so they show transitions and text animations the same way.

## Trying it from the command line

```powershell
.\target\release\kadr-cli assemble --output demo.kadr --transition fade --title "Hello" --title-animation type-on clip1.mp4 clip2.mp4
```

```powershell
.\target\release\kadr-cli render demo.kadr demo.mp4
```

`--transition` puts the same entry transition on every video and image of the bottom
track, in one `SetTransitionsAtCuts` over their starts: every style, with its
direction when it has some (`fade`, `dip-to-black`, `slide-left`, `whip-pan-up`,
`blinds-vertical`…; `--help` lists them; `--transition-seconds`, 0.5 by default). `--title` adds a title on a new
top track (`--title-seconds`, 3 by default) that appears and disappears with
`--title-animation` (`fade`, `slide-up`, `pop`, `type-on`, `word-by-word`;
`--title-animation-seconds`, 0.8 by default).

## Known limits

- Only one transition plays on a track at a time: an exit and an entry at the same
  cut play one after the other (which makes a "dip to background").
- The transitioning clip is always drawn above the touching one (fade, slide, zoom).
- Sound is not part of a transition: the clip before a cut stops being heard at the
  cut, also when it lends pictures.
- Custom curves inside transitions are future work. A clip's own keyframes, which
  transitions combine with, have curves and an editor in the app since phase 8e
  (decision record 0054).
- Fades that Claude's `add_transition` made before phase 8i are opacity keyframes.
  They still play and stay keyframes; `remove_transitions` points them out, and
  `set_keyframes` with an empty list removes them.

# 0158. Ready-made looks, computed by Kadr, seen on the user's own picture

- Status: Accepted
- Date: 2026-12-25

## Context

A colour look was only possible with a `.cube` file (decision 0052). Someone who
has never graded a video has no such file and does not know the word. Other phone
editors open on a row of small pictures: the video's own frame, once per look.

A second lack shows at the same moment: a look chosen, or colours set, for one clip
had to be made again on each of the others.

## Options considered

**Where the looks come from**

1. `.cube` files shipped or downloaded: whose licence, how many megabytes, and what
   when the phone is offline.
2. Settings of the existing colour adjustment saved under a name: no file, but a
   colour adjustment can neither tint the shadows alone nor treat greens apart.
3. Colour tables computed by Kadr from a few figures.

**What a project holds**

1. A new kind of effect, or a look's name beside the LUT's path: a new version of the
   file format, and an older Kadr refuses the project.
2. An ordinary LUT whose file has a name of its own.

**What a clip gives the others**

1. A copy of the whole clip's settings: also its crop, its blurs, its speed.
2. One setting at a time, from the place where it is set.

## Decision

**Twelve looks computed in Rust** (`kadr_engine::built_in_looks`), each a recipe of a
few figures: a tone curve, one range of hues treated apart, the saturation, a tint
for the shadows, the mid tones and the highlights. Their table is a 33 × 33 × 33 cube,
as in a usual `.cube` file.

| Look | Id | What it does |
|---|---|---|
| Soft film | `soft-film` | Gentle curve, soft blacks, highlights slightly cream |
| Warm evening | `warm-evening` | Amber highlights, quiet teal shadows |
| Cold morning | `cold-morning` | Cooler, softer, less colour; skin keeps its own |
| Faded | `faded` | Grey blacks, little colour |
| Clear | `clear` | Brighter, mostly in the mid tones |
| Deep | `deep` | More contrast, a little darker |
| Night | `night` | Darker, blue shadows; skin keeps its own |
| Golden skin | `golden-skin` | Skin warmer and brighter, the rest left alone |
| Forest | `forest` | Greens calmer and deeper |
| Vivid | `vivid` | Pale colours stronger, skin held back |
| Black and white | `black-and-white` | Grey, a gentle curve |
| Strong black and white | `strong-black-and-white` | Grey, a strong curve |

They start at 70 %, the two black and white ones at 100 %. The figures were chosen by
eye, one sheet per change (`look_contact_sheet`), on three photographs of landscapes and
on drawings: four faces of different skin tones, a bright room, a street at night. No
photograph of a person was at hand, so the looks are still to be seen on real faces.
At 70 % no skin turned mauve or orange; at 100 %, *Night* leaves a little mauve in the
shadows of the darkest one.

**A project holds an ordinary LUT**, `kadr-look-<id>.cube`. The apps write the file into
their looks folder the first time the look is chosen. No new effect, no new format: an
older Kadr shows the look while the file is there. This one computes the table when the
file is gone, from the name alone, on any computer: a project moved from the phone to
the computer keeps its looks. A look's id and figures are therefore never changed once
released: a better version gets a new id.

**The tiles are the clip's own frame** (`kadr_engine::look_tiles`), at the playhead, with
each look as it starts. Its crop, its mirroring and its colour adjustments are there,
and **its tracked blurs are drawn on every tile**: a face the edit hides is never shown,
not even on 80 pixels. The exact frame is read, never the closest keyframe, where the
blur would be beside the face. One frame is read, small, for the thirteen tiles, from
the video's proxy when it is ready: 4K originals took seconds. They follow the playhead
once it has rested 0.3 s, one question at a time, and the empty tiles breathe until a
clip's first pictures come. The project's view does not say where a blur's box is, so
any change of the project asks again for a clip that has a blur.

**A strength set by hand stays** when another look is chosen; one never touched becomes
the new look's own.

***On every clip*** gives one setting (the colours, the look or the background) to the
clips of the same track that show a video or a picture, in one undo step
(`copySettingsToClips`). They become the same for it: what the clip does not have, they
lose, so *None* can be given too. Nothing else is copied. On the phone the button says
*Apply to every clip of the video*, since that is the main track; it is not offered on a
clip laid over the video. On the computer it says *of the track* as soon as several
tracks show pictures. The notice says how many clips became the same and offers to undo
it, on the phone too. When they all were already, nothing is recorded and no Undo is
offered: it would undo the change before.

**Resetting the colours leaves the look.** They are two choices now, each with its own
*None*; one gesture removed both when a look was a rare `.cube` file.

## Consequences

- No download, no licence, no word to know. 860 KB of file per look used, none otherwise.
- Claude sees a ready look as a LUT. Its tools accept its file outside the allowed
  folders, by its name: its colours are no secret. It has no tool to choose one.
- On the computer the looks take most of the *Colour* tab: they fold, and stay so from
  one clip to the next. Their strength is above them, in view before any scrolling.
- A `.cube` file of the user's named `kadr-look-night.cube` is used as it is while it
  exists, and becomes Kadr's *Night* when it is gone.
- The tiles do not show the sharpening, the vignette, the stabilisation nor the clip's
  place on the canvas, which say nothing about a look.
- Footage in a log profile (S-Log, V-Log) needs its own LUT first, and a clip has one
  LUT: the ready looks are made for ordinary video.
- **To remove it:** revert the merge. Clips that use a ready look keep it as long as
  its file is in the looks folder, then show without a look, as with any missing LUT.

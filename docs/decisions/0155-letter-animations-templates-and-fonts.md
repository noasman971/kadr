# 0155. Titles animated letter by letter, text templates and Kadr's own fonts

- Status: Accepted
- Date: 2026-12-22

## Context

The owner wants titles as rich as those of a popular phone editor: looks that
already move, applied in one tap, many fonts, strong letterings, animations for
the start, the end and the stay of a title, and one's own looks.

Kadr had five text animations, one bundled font (Inter), seven looks and no
template. Three things stood in the way:

- An animated title was drawn as "the first letters, the last one fading": no
  letter could move, turn, grow or blur on its own.
- The computer and the phone do not have the same fonts, so a look relying on
  one of them would not travel with the project.
- A moving title is drawn again on every frame, on a phone too. Laying out and
  outlining the letters each time takes far longer than a frame has.

## Options considered

For the letters:

1. One layer per letter, moved by the renderers: cheap to move, but the outline,
   shadow and glow of neighbours would overlap wrongly, and both renderers would
   need per-letter blurs and colours.
2. **Draw the letters in a pose into the text's picture, on the CPU**, then put
   the effects around them, as decision 0090 does for a still title: both
   renderers agree by construction, and the light follows the letters.

For the fonts:

1. Rely on the system's: free, but different on each device.
2. Download them on demand: small app, but nothing works offline, and Kadr
   downloads nothing without asking.
3. **Bundle them**: about 5 MB in the program, the same look everywhere.

For the templates:

1. Files the app reads, open to anyone's additions: a format to keep compatible
   before there is a need for it.
2. **Plain data in the engine**, applied as ordinary values.

## Decision

**A pose per frame.** `kadr-core` says which animation plays and where it is
(`TextAnimationMoment`). `text_animation_frame` splits it into a `LayerMotion`
(what the whole picture does: the renderers move it, nothing is drawn again) and
a `TextPose` (what moves inside). A pose gives each unit, the whole text, a line,
a word or a letter, its motion, as a pure function in font sizes and degrees.
Exits play entries backwards, so one function serves both.

**The text is laid out once and whole.** `text_layout.rs` shapes it, draws each
glyph's small picture and measures its outline once; `text_drawing.rs` moves
these pictures and blurs the light around them at a reduced size. A letter in
place never moves because another appears. The picture grows by whole steps,
equally on both sides, when letters fly outside, so the title's middle stays
put. The box stays whole and fades with the text.

**Loops** (`loop_animation`, file format 15) play between the entry and the exit
and gather strength after one and rest before the other, so nothing jumps.

**34 bundled font families** (`font_library.rs`), all under the SIL Open Font
License or the Apache License 2.0, with their licences beside them. A bundled
family is drawn from Kadr's files only, even when the computer has a font of
that name, so a title looks the same everywhere. They are read from the
program's own memory; the system's fonts are looked for once per program, and
only when a title needs one or a list asks for them. A family Kadr does not
have, and the computer neither, is drawn in Inter.

**Templates and letterings are data** (`text_templates.rs`,
`built_in_title_styles.rs`) written with the bundled fonts. Applying one copies
its values into the title. A template moves a title only while it stands where
Kadr put it. The saved looks of decision 0091 also keep animations, as optional
fields of the same file.

**One list for every interface** (`kadr-app-backend`'s `text_library.rs`): ids,
which the front ends translate, and tiles drawn by the export's own code. The phone
shows them in one text sheet, which starts at 46 % of the screen and grows to what its
tab shows when pulled up, never leaving less than a 160-pixel preview (decision record
0145): a title is chosen while it is looked at.

## Consequences

- A new animation is a variant in `kadr-core`, its motion in `text_motion.rs`,
  a name in the app's request enum and its words in both languages; tests fail
  until each is there. Claude's tools read the styles from the engine.
- A new font is its file and licence, one line in `font_library.rs` and a row in
  `THIRD_PARTY_LICENSES.md`.
- The program is about 5 MB larger. Its memory grows with the fonts used, not with
  those it has: 8.5 MB after a title in Inter, 21.9 MB after one in each of the 34
  families, in a small program that held 5.1 MB before.
- A title whose letters move costs 7 to 15 ms per frame on the owner's laptop while it
  was busy, and wide blurs more (`blur_in` 21 ms, `glow_in` 30 to 36 ms): the goal of
  well under 10 ms is not shown yet, and phones are not measured (rendering.md).
- A title whose letters have no colour at all (opacity 0) and an outline is hollow: the
  outline goes around the letters. It used to fill them.
- Some bundled fonts have a single weight. `cosmic-text` silently takes another
  *family* when asked for a weight a family lacks, so the weight is chosen among
  those the font has before it is asked (CLAUDE.md).
- A title on a font of the computer still depends on that computer; the font
  lists put Kadr's own first for that reason.
- Projects saved with loops or the new styles need this version of Kadr: format
  15 makes an older one say so.

## Addition of 2026-12-25: the same tiles on the computer

The computer offered the templates and effects as names in the inspector's lists, once
a title was selected. The library's *Text* tab now shows them as the phone does
([ux.md](../ux.md), "Texts as moving tiles").

- **The back end already drew these tiles** for both apps (`get_text_tiles`), with the
  export's own code. The computer only lacked the grid: no new drawing, no new edit.
- **One tile player for both apps**, `apps/desktop/src/lib/titles/tilePlayer.ts`, with
  the phone's limits: only the tiles on the screen, twelve pictures a second, one request
  at a time, a bounded memory, nothing while the project plays.
- **A click adds, or changes the selected title.** One tab does both, as the phone's
  sheet does, rather than a second place for each.
- **The looks saved by the person stay in the inspector**, where they are saved, renamed
  and deleted.

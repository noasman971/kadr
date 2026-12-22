# 0145. One dark look for the mobile editor

- Status: Accepted
- Date: 2026-12-22

## Context

The mobile editor's features came slice by slice (phases 9f to 9r), each with
plain sheets on the desktop's blue-grey colours, following the system's light or
dark theme. Side by side, the screens did not look like one app, a sheet hid most
of the preview it acted on, and the accent marked everything at once: the main
action, what is chosen, what is selected, the play button.

The owner asked for another design on 2026-12-21, and chose "dark, in the manner
of CapCut", made in one pass once the features were there.

## Options considered

1. **Keep the desktop's tokens** and only adjust sizes. Cheapest, but the two
   problems above stay.
2. **A dark look of the phone's own**, on the same tokens: phone video editors
   agree on near-black neutral greys, white for the selection, and tools as icons
   over small words.
3. **Copy an existing editor's screens.** Not an option: Kadr takes the ideas
   phone editors share, never another app's name, drawings or assets.

For the theme: the specification asks for a dark theme by default and a light one.
The desktop app keeps both. On the phone, following the system would show most
people the light one, which the owner did not want.

## Decision

- **Option 2, always dark.** `mobile.css` redefines the colour tokens; every
  component keeps using tokens only. Android's bars and start window are dark
  whatever the system's theme (`MainActivity.kt`, `themes.xml`), so the app does
  not open with a white flash. The background is a step above black (`#0d0d0f`):
  on pure black, a black canvas's edges could not be seen.
- **Three meanings, three colours.** White marks what is chosen (a chip, a
  swatch, a slider) and what is selected on the timeline (its outline and
  handles), as well as the playhead. The accent is kept for a screen's one main
  action, transitions and keyframes. The rest is neutral grey, so the picture
  holds the only other colours.
- **An open sheet makes the preview smaller rather than hide it.**
  `BottomSheet` reports its height (`state/sheetSpace.svelte.ts`) and the editor
  shrinks the preview above it, so a colour, a crop or a title is seen while it
  changes. Sheets that do not act on the preview (export, a project's name, the
  clip menu) darken the screen instead (`dims`). A sheet takes 54 % of the screen at
  most, 80 % when it `dims`. One with grids of tiles (`grows`: transitions, text) starts
  at 46 % and grows to what its tab shows when its top is pulled up, always leaving a
  preview of 160 CSS pixels above it. With a sheet over another one, the preview makes
  room for the tallest.
- **The tool row starts with a way back** to the whole project's tools when
  something is selected; tapping an empty place of the timeline still does it.
- **The home screen shows each project's first picture**: the start of its first
  clip, made by the thumbnail thread (`get_project_cover`). The project file is
  only read, never opened, and nothing new is written in it.
- **Touch targets stay 44 px or more**, even where what is drawn is smaller (the
  *Export* button).

## Consequences

- The light theme is gone from the mobile app; the desktop's tokens still define
  it, so it can come back as a setting.
- A new component gets the look by using the tokens and the shared pieces
  (`BottomSheet`, `ChoiceChips`); one that picks the accent for a chosen state
  would break the rule above.
- A frame asked while a sheet is open has the shrunk preview's size. When the
  preview grows back, or is measured for the first time, the session asks the
  frame again (`previewArea` in `editorSession.svelte.ts`); otherwise it would
  stay blurred until the playhead moves.

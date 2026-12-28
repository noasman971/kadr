# User experience of the desktop app

How the Kadr desktop app is meant to feel and behave, screen by screen. This is the
reference for phase 6 (desktop MVP); phase 7 adds face blur and Claude to the same
layout.

- **Mockups:** open [mockups/index.html](mockups/index.html) in a browser. Its top bar
  switches between screens, dark and light themes, French and English.
- **Visual language** (colours, spacing, type, components):
  [design-system.md](design-system.md).

## Goals

1. **A beginner makes a first edit without a tutorial.** Import, place, cut, export:
   each step is visible on screen, with a hint where the next action happens.
2. **An experienced editor works fast with the keyboard.** Every frequent action has a
   shortcut, shown in its tooltip and in the `?` sheet.
3. **The picture is the star.** The preview and the timeline take most of the window;
   the side panels can be resized and folded, and the layout is remembered.
4. **Nothing is serious.** Every edit can be undone with Ctrl+Z, the project saves
   itself, and nothing on disk is overwritten without asking.

## Screens

```mermaid
flowchart LR
    home[Home<br/>new project, recent projects] --> editor
    editor[Editor<br/>library · preview · inspector · timeline] --> export[Export dialog<br/>settings → progress → done]
    editor --> settings[Settings]
    editor --> shortcuts["Shortcuts sheet (?)"]
    export --> editor
```

### Home

Shown when the app starts, and when the user clicks the Kadr logo in the editor.

- **New project**, with a format choice: *Automatic* (selected by default: the project
  takes the size and frame rate of the first video placed on the timeline),
  *Landscape 16:9* (1920 × 1080), *Vertical 9:16* (1080 × 1920), *Square 1:1*.
- **Open…** a `.kadr` file.
- **Recent projects**: thumbnail, name, last change, length, format. Clicking opens.
- A reminder that videos never leave the computer.

### Editor

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ K  Project name ✓ Saved            ↶ ↷ │ 16:9 · 1920×1080 · 30 fps │ ? ⚙ [Export] │
├──────────────┬────────────────────────────────────────────┬──────────────────┤
│Media│Text│Sons│                                            │ Inspector        │
│ [search]   + │              Preview                       │ (selected clip,  │
│ ▣ ▣          │                                            │  or the project) │
│ ▣ ▣          │                                            │                  │
│ ▣ ▣          │ 00:07:12 / 00:24:00   ⏮ ◀ ▶ ▶ ⏭   quality  │                  │
├──────────────┴────────────────────────────────────────────┴──────────────────┤
│ ✂ 🗑 │ T Add a title                                  🧲 │ − ═══○══ + │ fit    │
│        0:00   0:02   0:04   0:06 ▼ 0:08                                       │
│ T Titles     [ Lisbon, day 1 ]                                                │
│ ▶ Video 1  👁🔊[ tram ][ miradouro ][ pasteis 1.5× ][ logo ]                   │
│ ♪ Music      🔊[ fado-guitar.mp3 ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~ ]            │
└──────────────────────────────────────────────────────────────────────────────┘
```

| Area | Content |
|---|---|
| **Top bar** | Logo (back to Home), project name (rename in place), save state, undo and redo (tooltip names the step: "Undo: split clip"), project format chip (opens the project in the inspector), shortcuts `?`, settings, **Export** |
| **Library** (left) | *Media* tab: imported files as thumbnails with kind icon, length, a check when used in the timeline, and a **+** to add at the end. *Sounds* tab: music and sound effects found on the internet, and the sound of a YouTube video from its link. *Text* tab: title styles, subtitles, and every text template and effect as a moving tile. *Transitions* tab: every transition as a moving tile |
| **Preview** (centre) | The project frame at the playhead, letterboxed to the project format. Transport: timecode, go to start, previous frame, play/pause, next frame, go to end, preview quality |
| **Inspector** (right) | The selected clip's settings, in folding sections; the project's settings when nothing is selected |
| **Timeline** (bottom) | Toolbar (split, delete, add a title, snapping, zoom, fit), ruler, track headers, tracks, playhead |

Minimum window: 1280 × 720. Below 1360 px wide, side panels get narrower; each
panel can be folded to a thin strip, and the timeline height is resizable.

## Main flow: import → edit → export

### 1. Start a project

The user clicks **New project** (format *Automatic* by default). The editor opens
empty:

- the library is one big drop zone: *"Drag your videos here"*, with an **Import
  files** button (Ctrl+I) and the accepted formats;
- the preview says where the picture will appear;
- the timeline shows faint empty tracks and *"Drag a media file here to start your
  edit, or click + on a library thumbnail"*;
- the inspector shows the project format.

The project is saved automatically, from the first change, in
`Documents/Kadr/<project name>.kadr`. **Save as…** moves it elsewhere.

### 2. Import media

- Drag files from the file explorer **anywhere on the window**, or use Import.
- Each file appears at once as a tile with a spinner (*"Reading…"*), then its
  thumbnail and length. Importing never blocks the interface.
- A file Kadr cannot read becomes a red tile: *"Unreadable: notes.txt"*. Its tooltip
  and a notification explain: *"notes.txt is not a video, a picture or a sound Kadr
  can read. Accepted formats: MP4, MOV, MKV, WebM, MP3, WAV, M4A, PNG, JPG."* The
  tile has a remove button.
- Importing the same file twice reuses the existing tile.
- **Heavy videos get a proxy** (decision record
  [0055](decisions/0055-automatic-proxies-for-heavy-videos.md)): a video larger than
  1080p, or slow to decode (HEVC or 10-bit at 1080p60, 1080p120, above 100 Mbit/s),
  unless it is transparent (a copy would lose it), gets a lighter copy in the background, which the preview and the thumbnails show
  instead. The tile says where it stands, next to its kind:
  - *"Proxy…"* (waiting), then *"Proxy 42 %"* with a thin bar along the bottom of the
    thumbnail; × stops it (*"No proxy"*, ↻ makes it again);
  - *"Proxy"* in green once the preview uses it; the tooltip says which copy it shows
    (*"The preview shows a 1920 × 1080 copy of this 3840 × 2160 video, quicker to
    read. The export uses the original."*);
  - *"Proxy failed"* in amber, with the reason in the tooltip and ↻ to try again;
    meanwhile the preview reads the original.
  - Editing goes on while proxies are made. Exports, Claude's pictures and the blur
    analysis always read the original, so nothing changes in the result.

### 3. Put clips on the timeline

Two ways, from simplest to most precise:

- **Click + on a tile**: the clip goes at the end of the first track of the right
  kind (videos and pictures on *Video 1*, sounds on *Audio 1*); the track is created
  if needed.
- **Drag a tile onto the timeline**: a ghost shows where the clip will land and
  snaps to clip edges and the playhead (yellow guide line). Dropping:
  - on a free spot of a track of the right kind → the clip goes there;
  - on a spot that is taken → the ghost is red and says why (*"Overlaps
    tram-28.mp4: drop next to it or on another track"*); releasing does nothing;
  - in the *"new track"* area below the tracks → a new track is created for it;
  - on a clip with **Ctrl** held (phase 8m) → the clip shows that file instead
    (*Replace media*, below): the clip gets a dashed outline and the badge says
    *"Replace the media of « tram-28.mp4 »"*, or why it cannot (the same file, a
    sound on a video clip, a title).

With the *Automatic* format, the first video placed sets the project's size and
frame rate; a notification says so and offers to undo.

### 4. Watch and move around

| Action | Mouse | Keyboard |
|---|---|---|
| Play / pause | Play button | Space |
| Play backwards / pause / forwards | — | J / K / L (press J or L again: 2×, then 4×) |
| One frame back / forward | Arrow buttons | ← / → |
| One second back / forward | — | Shift + ← / → |
| Previous / next cut | — | ↑ / ↓ |
| Jump anywhere | Click or drag on the ruler | Home / End |
| Full screen / leave it | ⛶ button in the transport bar | F / Escape |

Playback plays sound in sync and drops frames rather than slowing down when the
computer cannot keep up. The preview shows exactly what the export will produce:
both use the same renderer.

**Full screen**: the preview (with its transport bar) covers the window and the
window covers the screen; F or the ⛶ button switch it, Escape leaves it, and so
does going back to the projects. It is the same preview: the frame is asked for at
the larger size.

The preview's own **volume** (🔊 and a slider beside the quality menu) sets how loud
playback sounds on this computer only: it is remembered in the app's preferences,
never in the project, and the export is unchanged (phase 8k).

### 5. Cut and arrange

- **Select**: click a clip (it gets a bright outline and edge handles); click an
  empty spot or press Esc to deselect. Shift + click adds clips to the selection.
- **Split** (S or ✂): cuts the selected clip at the playhead; with nothing
  selected, cuts every clip under the playhead.
- **Delete** (Del or 🗑): removes the selected clips and leaves the gap. A
  notification offers *Undo*.
- **Delete and close the gap** (Shift+Del, phase 8m): removes the selected clips
  and moves the later clips of their tracks earlier; subtitle cues lose the same
  moments so the words stay on the voice; other tracks do not move. One undo step
  (decision record 0099).
- **Duplicate** (Ctrl+D, phase 8m): copies the selected clips with everything they
  have (settings, keyframes, effects and their analyses, transitions, a title's
  style). Each copy goes on its own track right after the original, or at the first
  free place after it; nothing moves. The copies are selected (decision record 0095).
- **The clip's menu** (right click on a clip, phase 8m): *Duplicate*, *Freeze
  frame…* (videos, with the playhead on the clip), *Replace media…* (videos,
  pictures, sounds), *Mirror left to right*, *Mirror top to bottom* (anything with
  a picture), *Delete*, *Delete and close the gap*. Arrow keys move in it, Enter
  chooses, Esc closes. Duplicate and the deletes act on the whole selection when the
  clip is part of it.
- **Freeze frame** (phase 8m): holds the picture at the playhead for a length chosen
  in a small dialog (3 s by default). The clip is cut there, a freeze frame (a
  snowflake icon, dashed border) is inserted, and the rest of the clip, the later
  clips of its track and the subtitles move later. The freeze frame is selected; its
  inspector says which moment it holds and sets its length (decision record 0097).
- **Replace media** (phase 8m): the menu's dialog lists the library files that fit
  (pictures for a video clip, sounds for an audio clip). The clip keeps its place
  and settings; a shorter file makes it shorter, and its blurs and stabilisation are
  removed, which a notification says, with *Undo* (decision record 0096).
- **Move**: drag a clip along its track or to another track of the same kind. Same
  ghost, snapping and refusal rules as when dropping from the library. Alt while
  dragging turns snapping off for that gesture.
- **Trim**: drag a selected clip's edge. A bubble shows the new length; the preview
  shows the frame at the edge. A clip cannot be stretched past the end of its file.
- **Snapping** (🧲 or N): to clip edges, beat markers (decision record 0112), the playhead and the start of the timeline,
  within 8 screen pixels. On by default.
- **Zoom**: slider, + / −, Ctrl + mouse wheel (centred on the mouse), *Fit* (Shift+Z).
- **Tracks**: hide a video track (👁), mute any track with sound (🔊). An empty
  track can be removed from its header's menu. *Mute all sound* (🔊 in the
  timeline's toolbar, and in the project inspector) mutes every track with sound
  at once, in one undo step; pressed again, it turns them all back on.
- **Undo / redo**: Ctrl+Z / Ctrl+Y (also Ctrl+Shift+Z), or the top-bar arrows whose
  tooltips name the step.

Clips show what they contain, never by colour alone: an icon and the file name on
every clip; thumbnails along video clips; a waveform along anything with sound; the
speed (*1.5×*, or *0.3–2.5×* for a speed curve), a clip played backwards (a rewind
icon) and a changed volume (*60 %*) as badges; sound fades as ramps over the
waveform (the shaded part is the fade).

### Transitions as moving tiles

What the person wants: to see what a transition does before choosing it, on their own
pictures, without learning the names of thirty-three styles.

The library's *Transitions* tab shows each style as a tile that plays between the two
pictures of one cut, there and back (decision record 0154). The line on top says which
cut: *"Cut at 00:06:00"*. It is the cut at the start of the selected clip, else the one
at its end; without a selection, the cut nearest to the playhead, while the project
plays too. A click moves the playhead a little, maybe nearer to another track's cut: the
tab stays at the same cut until the person moves the playhead, so that styles can be
tried one after the other. Chips keep one category.

- **A click** puts the transition at that cut, plays it once on the preview from a
  little before to a little after, and rests in its middle. One undo step. The length
  the cut's transition had stays; a new one lasts half a second. A click on the style
  already there, which is outlined, only plays it again.
- **Under the tiles**: the *Duration*, *None*, and *At every cut*, which gives every cut
  of that track the same transition, in one undo step too.
- **Without two clips side by side**, the tiles show two plain landscapes and cannot be
  clicked; the line says *"Put two clips side by side to add a transition."*
- The tiles stop while the project plays, so that the preview keeps the computer to
  itself, and when the window is hidden. With the system's *reduce motion*, each
  stands partway through its transition and moves only under the pointer.

The inspector's *Transitions* section stays, for a clip's other edges, the direction and
the edges without a cut.

### 6. Adjust a clip (inspector)

Changes show in the preview immediately; each finished gesture (a slider released, a
value typed) is one undo step.

The sections are grouped in **tabs** under the clip's name, only those the clip
has: *Text* (titles: text, style, animation), *Picture* (picture, freeze frame,
blending and chroma key), *Sound* (sound, sound effects, beats), *Speed*, *Colour*,
*Transitions*, *Stabilise* and *Blur* (videos). The tab chosen stays chosen from
one clip to the next when the next one has it, otherwise the first tab shows; a
new title opens on *Text*, and the blur tool (B) and *Next moment to check*
(Shift + B) open *Blur*. A hidden tab keeps working: a loudness measure goes on
while another tab is shown. ← and → move between tabs.

| Section | Settings | Shown for |
|---|---|---|
| **Picture** | Position X/Y (pixels), scale (%), rotation (°), opacity (%), *Mirror* (left to right, top to bottom: two toggles; the crop and blur boxes stay on the same part of the picture, decision record 0098). *Advanced: crop* (left, top, right, bottom). *Reset* also turns the mirror off | Videos, pictures, freeze frames, titles |
| **Freeze frame** | Which moment of which video it holds, and its length | Freeze frames |
| **Sound** | Volume (0–400 %), *Fade in* and *Fade out* (0–60 s), *Loudness* (*Measure*, a target in LUFS, *Normalise to the target*), *Extract audio* (videos), *Remove silences…* (see [Sound](#sound-phase-8k)) | Clips with sound |
| **Speed** | 0.5×, 1×, 1.5×, 2×, a custom value, or a **curve**: a ready-made one (*Montage*, *Hero*, *Bullet*, *Flash in*, *Flash out*) or points set one by one (where in the clip, the speed there, how it goes to the next point; add and remove points). Then the **direction**: *Forwards*, *Backwards*, or *Backwards, muted* (videos with sound). Voices keep their pitch; the clip's length changes, later clips do not move (a longer clip that would overlap is refused with a message) | Videos and sounds |
| **Colour** | Exposure, contrast, highlights, shadows, saturation, hue (±180°), temperature, tint (green ↔ magenta), sharpen (0–100 %), vignette (0–100 %, then its softness); off until first touched. Above them the **looks** (decision record 0158): the clip's own frame on thirteen tiles, *None* then Kadr's twelve looks, which follow the playhead once it rests (empty tiles breathe until the first pictures come); the chosen one is outlined, and its strength (0–100 %, field and slider) is above them. The section folds, and stays folded from one clip to the next, with the chosen look's name beside its title. *Choose a .cube file…* takes a look made elsewhere (DaVinci Resolve, Premiere…); it is then named there, with *Choose another LUT* and *Remove the LUT*. ***On every clip***, under the looks, under the colours and under the background (*Picture* tab), makes the other clips of the track the same for that setting alone, in one undo step; it says *On every clip of the track* when several tracks show pictures, and is hidden when there is no other clip. When they were the same already, the notice says so and offers no *Undo*. The order is fixed (decision record 0108): sharpening, colour settings, LUT, vignette. *Reset* brings back the colours, the sharpening and the vignette, never the look (its own tile *None* does) nor the chroma key | Videos, pictures and freeze frames |
| **Blending** | *Blend mode*: normal, multiply, screen, overlay, soft light, add, darken, lighten, difference. *Background* (videos, pictures and freeze frames): *None*, *Blurred* (with its blur, 0–100 %) or *Colour* (with its colour): fills the canvas around a clip that does not cover it, under the clip (see [Fill the canvas](#fill-the-canvas-behind-a-clip-phase-8o)) | Videos, pictures, freeze frames, titles |
| **Chroma key** | The key colour (a colour field, or the eyedropper: see [Key out a green screen](#key-out-a-green-screen-phase-8o)), then similarity, softness and spill removal (0–100 %), *Remove the chroma key* | Videos, pictures and freeze frames |
| **Text** | Words, font, size, colour, alignment, duration | Titles |
| **Style** | A ready-made or saved look, *Save this look…*; bold, italic, underline, case, letter and line spacing; outline, shadow, glow and box, each with its settings (see [Style a title](#style-a-title-phase-8l)) | Titles |
| **Animation** | *In between*: a loop and its speed. *Entry* and *Exit*, each: kind (none or one of 28), direction for a slide (up, down, left, right), duration (0.04–60 s), *Remove*. The exit plays its kind backwards. Entry and exit longer than the title together are shortened in proportion when drawn, and the section says so | Titles |
| **Stabilise** | *Stabilise* measures the camera's motion; then the smoothing, the enlargement, on / off, delete, *Analyse again* (see [Steadying a shaky clip](#steadying-a-shaky-clip-phase-8d)) | Videos |
| **Blur** | Each tracked blur: style, strength, shape, margin, on / off, delete; the box at the playhead to place by hand, and where the blur hides nothing; *Add* starts the blur tool (see [Blurring a face](#blurring-a-face-phase-7)) | Videos |

Number fields accept typing, arrow keys (Shift for bigger steps) and dragging
sideways on the field. Each section has a *Reset*.

Position, scale, rotation, opacity and volume can be **animated with keyframes**
(phase 8e, see [Animate a clip](#animate-a-clip-keyframes-phase-8e)).

### Place it on the picture (decision record 0159)

A title, a video or a picture is also placed with the mouse, on the preview itself,
while nothing plays:

- **Click** on it to choose it: the one drawn on top at that point. A click beside
  everything lets the choice go, and so does one on the grey around the picture. What
  is chosen has a thin outline, a square at each corner and a round handle above it
  (inside the picture when there is no room above, as for a video that fills it).
- **Drag** it to move it. A title or an overlay need not be chosen first, even lying on
  the chosen video. A video or a picture that goes from one side of the canvas to the
  other does: the first press only chooses it, so that missing a title by a little never
  moves the video behind.
- **Drag a corner** to resize it around its middle, proportions kept. It holds at its
  own size (100 %).
- **Drag the round handle** to turn it. It holds on the quarter turns.
- **Guides**: while it moves, a thin line shows when its middle or an edge lines up with
  the canvas's, or with another title or clip shown then, and it holds there. What lines
  up is its own place: a title that floats, or that slides in at that moment, is drawn a
  little beside the guide, and is centred when it stands still.
- **Ctrl** or **Alt** held lets everything pass freely. **Shift** keeps a move to one direction, and
  turns by steps of 15°.
- Beside the pointer: the position (pixels from the middle of the canvas, as in the
  inspector), the size or the angle.
- **Escape** during a drag puts it back.
- **Double-click** on a title: its words are ready to be typed over, in the inspector.
- **Arrow keys**, once the preview has been clicked: 1 pixel of the canvas, 10 with
  Shift.

The picture follows the mouse, drawn as the export would write it. Letting go is one
undo step; so are arrow keys pressed less than half a second apart. A value that is
animated gets a keyframe at the playhead. Something always stays in sight on the canvas,
to be taken again.

The outline is not there while the edit plays, in full screen, while the blur tool or the
eyedropper is on, when several clips are selected, nor when the chosen clip does not show
under the playhead. One that is out of the canvas has no outline either: the arrow keys
and the inspector's numbers bring it back. The boxes of a clip's blurs stay above it (a press on one corrects
the blur) and are not drawn while the clip moves, until its new place is known. Subtitles are placed by their track's
style, not here.

With nothing selected, the inspector shows the **project** (phase 8j):

- **Shape**: *16:9 · Landscape*, *9:16 · Vertical*, *1:1 · Square*, *4:5 · Portrait*,
  *4:3 · Classic*, *21:9 · Cinema* (2560 × 1080). A new shape keeps the length of the
  canvas's shorter side (1920 × 1080 becomes 1080 × 1350 in 4:5); a side that would
  pass 8192 pixels is 8192. A size of no listed shape shows *Custom size*.
- **Width** and **Height**: any even size from 16 to 8192 pixels, each field changing
  only its own side (an odd number is rounded to the even one below).
- **Frame rate**: 23.976, 24, 25, 29.97, 30, 50, 59.94 or 60 fps; a rate taken from a
  video that is none of these shows as *"… fps (current)"* until another is chosen.
- **Background**: the colour shown where no clip covers the picture.
- The project's length, media and clip counts.
- **Sound** (phase 8k): *Mute all sound* / *Turn all sound back on*, and
  *Normalise every clip* to the loudness target (see [Sound](#sound-phase-8k)).

Each change is one undo step. Choosing a shape, a size or a frame rate ends the
*automatic* format (the project no longer takes the first video's format). Titles
keep their place on the picture; videos are fitted to the new canvas.

### Key out a green screen (phase 8o)

1. Put the green (or blue) screen clip on a track **above** the new background.
2. In its inspector, *Chroma key* → *Pick the screen's colour…* (or the eyedropper
   next to the colour field). The preview pauses, the cursor becomes a cross and a
   bar says *Click the screen's colour in the picture*; *Cancel* or **Escape** leaves.
3. Click the screen in the preview. Kadr reads the clip's own colour there (the
   average of 5 × 5 pixels of its source picture, whatever is drawn over it), and the
   screen becomes transparent: one undo step (*choose the key colour*). Clicking
   outside the clip's picture says *Click on the clip's picture*; with the playhead
   outside the clip, the bar says to move it onto the clip.
4. Tune: raise **similarity** if bits of the screen remain, lower it if the subject
   gets holes; **softness** softens the edge; **spill removal** takes the screen's
   colour off the subject's edges. The colour field also takes a typed colour.

Picking again changes the colour and keeps the other settings. The key is classic
colour keying (decision record 0107): no AI, nothing downloaded.

### Fill the canvas behind a clip (phase 8o)

A landscape video in a vertical project (or any clip smaller than the canvas) leaves
bands of the project's background colour. In *Blending* → *Background*:

- **Blurred**: the clip itself, enlarged to cover the canvas and blurred (the
  "canvas blur" of phone editors); *Blur* from 0 % (enlarged, sharp) to 100 %.
- **Colour**: a plain colour.
- **None**: back to the project's background (or the tracks below).

The fill covers the whole canvas under its clip, so it hides the tracks below. It
fades and slides with the clip's transitions, and does not move with the clip's
position, scale or rotation. A blurred fill shows what the clip shows (its crop, its
stabilisation, its colour settings and LUT, but not its chroma key, sharpening or
vignette); a colour fill keeps exactly the colour chosen.

### Animate a clip (keyframes, phase 8e)

What the person wants: a title that slides in and fades in, a picture that slowly
zooms, music that fades under a voice; set by mouse, smooth, and exactly as the
export will show it.

Everything happens **at the playhead**, in the inspector:

1. Put the playhead on the clip, where the movement starts, and click the **◇**
   before *Position X* (*Animate Position X: add a keyframe at the playhead*). A
   keyframe holds the current value; the diamond fills in (◆), and a **keyframe lane**
   opens under the setting.
2. Move the playhead to where the movement ends and **type, drag or step the value**:
   an animated value always sets its keyframe at the playhead, adding one there if
   needed. The field shows the value at the playhead, with an accent border.
3. The preview and the export follow the curve between the keyframes.

| Element | What it does |
|---|---|
| ◇ / ◆ before a setting | Adds a keyframe at the playhead (holding the value there), or removes the one there (◆). Disabled, with a tooltip, when the playhead is not on the clip |
| Number field | The value **at the playhead**; changing it sets the keyframe there. Read-only for an animated value while the playhead is off the clip |
| Keyframe lane | The clip's length, its keyframes as diamonds, the playhead, and the stretch the playhead is in. Click: the playhead goes there. Drag a diamond: moves it, snapped to frames (it turns red over another keyframe and is not dropped there). Keyboard: ← / → move the focused keyframe by a frame (Shift: ten), Delete removes it |
| ‹ › | The previous / next keyframe |
| *Curve* | The curve of the stretch the playhead is in, from its keyframe to the next: *Linear*, *Ease in*, *Ease out*, *Ease in and out*, *Hold*, *Custom curve* |
| Curve editor (custom curve) | A square from the keyframe (bottom left) to the next (top right), with two handles. Dragging shows the curve at once and changes it on release; arrows move the focused handle (Shift: finer). Handles stay inside the square: the value never goes past either keyframe |

On the **timeline**, a clip's keyframes show as small diamonds along its bottom edge,
one per moment (whatever the settings keyed there, named in the tooltip). A click
selects the clip and puts the playhead there; a drag moves every keyframe at that
moment.

Removing a setting's last keyframe keeps its value. Each gesture (a keyframe added,
moved, changed or removed, a curve chosen, a handle released) is one undo step.
Keyframes set by Claude (`set_keyframes`, and the fades `add_transition` made before
phase 8i) show and change the same way.

### 7. Add a title

*Add a title* (toolbar), the *Text* tab or **T** adds a title at the playhead, on a
*Titles* track above the videos (created if needed), 3 seconds long, selected, with
the inspector's text field focused. The *Text* tab offers a few ready-made styles
(title, subtitle at the bottom, big centred word), then the templates and effects below.

The inspector's **Animation** section (phase 8j) sets how the title appears and
disappears: choosing a kind starts a 0.8-second animation (a slide goes up), whose
direction and duration can then be changed; *Remove* (or the kind *None*) takes it
away. The kinds are grouped by what moves: the whole title, its lines, its words or
its letters. *In between* (decision record 0155) makes the title move while it stays
(*Pulse*, *Wave*, *Rainbow*…); *Once every* sets its speed. Titles take animations,
never transitions (decision 0050).

The *Font* list (titles and subtitles) starts with the fonts that are part of Kadr, by
kind (*Bold*, *Elegant*, *Handwritten*, *Retro & fun*, *Tech*): they look the same on
every computer and phone. The computer's own follow.

### Texts as moving tiles

Under its three plain titles and the subtitles, the *Text* tab shows the *Templates* and
the *Effects* (decision record 0155) as tiles, each drawn with its font, its colours and
its animation. Templates have categories.

- **With no title selected**, a tile writes its own name, and a click adds a text in that
  look at the playhead, selected, with the caret in its words.
- **With one title selected**, the tiles write its first words, and a click gives it the
  look: its words and its place in time stay. Looks can be tried one after the other,
  each one undo step. A line over the tiles says which of the two a click does.
- The playhead goes to a moment when all the words show: many templates start empty.
- A double click counts as one, and leaves the caret in the new text's words.
- The tiles stop as the transitions' do ("Transitions as moving tiles" above).
- What stands above them is short, so that the first tiles show without scrolling: the
  subtitles are three small buttons in one row (*Import*, *Add*, *Automatic*), whose
  tooltips say the rest.

In both tabs, Tab reaches one tile, the arrows go to the others and Enter chooses. After
a click with the mouse the arrows still step through the frames, as everywhere else.

The inspector's *Template* and *Look* lists stay, with the looks saved by the person.

### Style a title (phase 8l)

What the person wants: a title that reads on any video and looks like the ones of
their channel, set in a few clicks and reused on the next video.

The inspector's **Style** section, under *Text* (decision records 0090 and 0091):

| Element | What it does |
|---|---|
| *Template* | Ready-made titles that already move, by category (*Trending*, *Titles*, *Vlog*, *Social*, *Elegant*, *Retro*, *Fun*). Choosing one changes the font, the look, the size and the animations at once (one undo step) and, unless the title was moved, its place; the words and the timing stay |
| *Look* | A list of Kadr's 23 looks (*Soft shadow*, *Bold outline*, *Sticker*, *Neon sign*, *Gold*…) and, under *Saved*, the user's. Choosing one gives the title that look at once (one undo step), keeping its words, size, alignment, position and animations (a saved look that was made from a moving title brings its animations); the look's sizes follow the title's size |
| *Save this look…* | A name field: *Save* keeps the title's whole look, and its animations if it has some, under that name, offered from then on for every title, in every project (and to Claude). A name already saved shows *Replace* and says so; a built-in look's name, an empty name or one over 60 characters is refused with the reason |
| *Saved looks (n)* | The saved looks, each with a bin to delete it (titles already styled with it keep their look) |
| **B** / *I* / U | Bold, italic, underline. The tooltip says whether the font's own bold or italic is used or Kadr makes it (thickened or slanted letters); a line under the buttons says so too, and when the font is not on this computer |
| *Case* | *As typed*, *UPPERCASE*, *lowercase*, *Title Case*: only what is shown changes, the words stay as typed |
| *Letter spacing*, *Line spacing* | Pixels between letters (negative tightens); lines as a multiple of the usual distance |
| *Outline*, *Shadow*, *Glow*, *Box* | A box each to turn the effect on (with settings suited to the size) or off; when on: colour and opacity, then width (outline), offset right and down and softness (shadow), reach and strength (glow), padding and rounded corners (box) |

Every change is one undo step and shows in the preview at once, as the export will
show it. Subtitle tracks share italic, case, letter spacing, shadow and glow (the
*Style of the track* of a cue).

### 8. Export

**Export** (Ctrl+E) opens a dialog. At its top, **what to export** (phase 8n):
*Video*, *GIF*, *Sound* or *Picture*. The left column, the settings and the file
name's extension follow the choice.

- **Presets** on the left (Video and Picture), in two groups (phase 8j):
  - *In the project's shape*: *Project format* (suggested), then *480p*, *720p · HD*,
    *1080p · Full HD*, *1440p · 2K* and *4K*: the shorter side at that many pixels,
    the other in proportion, rounded to an even number (854 × 480 for a 16:9 project,
    720 × 1280 at 720p for a vertical one). The project's own size is not listed
    twice, and a size whose longer side would pass 8192 pixels is not offered.
  - *Another shape*: the fixed presets *YouTube 1080p*, *YouTube 4K*,
    *TikTok · Reels · Shorts* (1080 × 1920) and *Square*, each only when its shape
    is not the project's. Choosing one shows: *"This preset is vertical; your project
    is horizontal. Kadr will switch the project to vertical and refit the clips. You
    can undo it with Ctrl+Z."*

  A size counts as the project's shape when it matches it to the pixel (decision
  0080): 854 × 480 is 16:9, although 480 × 16 / 9 is 853.3.
- **File name** (the project name) and **folder** (the Videos folder, or the last one
  used), with *Choose…*. The extension (`.mp4`, `.gif`, `.m4a`, `.wav`, `.mp3`,
  `.png`, `.jpg`) is shown after the name. An existing file is never replaced
  without a confirmation.
- **Video**:
  - **Copy what is not edited** (decision record
    [0160](decisions/0160-copying-what-is-not-edited.md)), a switch, off until it is turned
    on, then remembered. Off, a line says what it is for (*"Much quicker, with no loss of
    quality, but the file is as heavy as your videos."*). On, the line says what this
    export would copy: *"The whole video will be copied."*, *"0:42 of 1:00 will be copied;
    the rest is encoded."*, or the main reason why nothing would (every part edited,
    another size, another frame rate, parts too short between the cuts, a kind of video
    Kadr cannot copy). When something is copied, the compression is that of the videos:
    the choice shows it and cannot be changed. The estimated size follows.
  - **Compression**: *H.264* (default, *"plays everywhere"*) or *HEVC · H.265*
    (*"smaller file, recent devices"*). When nothing on this computer
    writes HEVC, it is greyed out, *"Not available on this computer"*, with the
    reason as its tooltip (no hardware HEVC encoder works, and this FFmpeg has
    no libx265). When only the software encoder works, a note says it is slow.
  - **Quality**: *Smaller file*, *Recommended* (default), *Higher quality*,
    *Draft (fast, larger file)* or *Bit rate*, which shows a field in Mb/s (0.1 to
    200).
  - *Advanced*: hardware encoder when possible, or software only.
  - **Frames per second**: *As the project* (default), or 23.976 to 60 for this
    export only; the project keeps its rate. With more frames than the project, a
    hint says that only videos filmed with that many frames per second get
    smoother: the others repeat their frames. With *4K* in a vertical project's
    shape, a phone's 2160 × 3840 at 60 fps is one choice of each.
- **GIF** (decision 0101): the size on the left (*Small*, *Medium*, *Large*: the
  shorter side at 240, 320 or 480 pixels, sizes a small project cannot reach left
  out), the frame rate (10, 15, 20 or 25 per second), and *Whole timeline* or
  *A part*, from and to in seconds (starting at the playhead; a timeline longer
  than 60 seconds starts with *A part*). More than 60 seconds,
  or an empty part, is explained under the fields and the export is disabled. A
  hint says GIFs have no sound and grow fast.
- **Sound** (decision 0102): the format on the left, *M4A · AAC* (default,
  *"small, plays everywhere"*), *WAV* (*"uncompressed, to edit elsewhere"*), *MP3*
  (*"for older players"*).
  MP3 is greyed out when Kadr's FFmpeg has no MP3 encoder, and always on
  Android.
- **Picture**: the size presets on the left, *PNG* (lossless) or *JPEG* (smaller),
  and the moment: the playhead's timecode.
- A summary: length (the part's, for a GIF), estimated size (it follows the codec,
  the quality, the custom rate, the GIF's size and frame rate, the sound format),
  and the format (*MP4 · HEVC · AAC*, *GIF · 256 colours · no sound*, *M4A · AAC · 192 kb/s*,
  *WAV · 16-bit · 48 kHz*, *PNG*).

Then **progress**: percentage, frame count (videos), elapsed and remaining time,
*Cancel export*, and *Keep editing* (the dialog folds into a progress pill in the
top bar; the export uses the project as it was when it started).

Then **done**: *Your video is ready* (or GIF, sound, picture), the
file with its size and export time, how much was copied, the encoder used, *Show in folder*, *Play the
video* (or *Open*). When a sound of the project must be credited, a line says so with
*Copy the credits*. Or a **human error**: what happened, why, what to do (*"The disk is full…
Free some space or pick another folder, then try again. Your previous file was not
touched."*), with *Try again* and *Copy the details*.

## Blurring a face (phase 7)

What the person wants: hide a face (or a licence plate, a screen) through a whole
clip, without drawing it frame by frame, and be sure nothing shows.

### 1. Select the region

1. The playhead is on a frame where the face is clearly visible.
2. **Blur a region** (the preview's toolbar, **B**, or *Add a blur* in the inspector's
   *Blur* section) turns the preview into a drawing surface: the cursor becomes a
   cross, a hint says *"Draw a box around the face to blur"*.
   - The clip blurred is the **selected video clip**, or the top video clip under the
     playhead when none is selected. With no video under the playhead the button is
     disabled and its tooltip says why.
3. The person drags a box over the face. It stays on screen with eight handles and a
   small bar: **Blur and follow** (Enter) and **Cancel** (Escape). Dragging inside the
   box moves it, dragging a handle resizes it. A box too small to follow (24 pixels in
   1080p) shows *"Too small to follow: draw a larger box"* and the button is disabled.

The box is drawn on the canvas, but stored in the source video's pixels: moving,
scaling or cropping the clip later keeps the blur on the face.

### 2. Follow it

**Blur and follow** starts the analysis, forwards and backwards from that frame:

- a card on the preview shows *"Following the face… 42 % · about 6 s left"* with
  **Cancel**; editing goes on meanwhile (the result is added when it ends, as its own
  undo step);
- when it ends, the blur appears on the clip, in the preview at once, and a
  notification says *"Face blurred through the clip"*, or *"Face blurred · 2 moments
  to check"* with **Check** when the tracker was unsure somewhere; its **Undo**
  removes that blur only, and disappears once another step comes on top or another
  project is open;
- an analysis that fails says why (*"The box has no detail to follow: draw it around
  the whole face, hair included"*), with nothing changed; so does one whose clip was
  cut or trimmed meanwhile, or now shows more of its video under a transition than
  was analysed, as when the transition at its end, where the next clip starts and
  the clip goes on underneath, is added or made longer (*"…nothing was added, or the
  face could show where it was not followed. Draw the box again on the clip, and on
  each piece cut from it."*). A transition at the clip's edges removed or shortened
  is fine, and so is one added at its start, which shows the clip before it: the
  analysis covers what still shows.

Only one analysis runs at a time; **Blur a region** is disabled meanwhile, its tooltip
says why.

### 3. See it and adjust it (inspector, *Blur* section)

Shown for videos. One block per blur of the clip (several faces, several blurs):

| Setting | Choices |
|---|---|
| Style | **Blur** (default), **Pixels**, **Mask** (solid colour) |
| Strength | Blur radius or square size, in pixels; colour for the mask |
| Shape | **Ellipse** (faces, default) or **Rectangle** (plates, screens) |
| Margin | Extra hidden space around the box, 0–100 %, default 20 % |
| On / off, Delete | The eye hides the blur without deleting it; delete is undoable |

While the clip is selected and the playhead is inside it, the preview draws each
blur's **box** at that moment: a thin outline, solid where the tracker was sure,
dashed with a ⚠ where it was not, and where the blur never analysed the frame (see
below). The outline never shows in the export; the hidden area is widened, there as
in the export, wherever the box is dashed.

### 4. Check and correct (7c)

- Stretches where the tracker was **uncertain** or **lost** are drawn on the clip in
  the timeline: amber stripes (uncertain) or red stripes (lost), with a ⚠ icon, so the
  information is not carried by colour alone. Their tooltip says *"Check: the tracker
  was unsure from 0:12.4 to 0:13.1"*. A stretch under the transition of the clip
  touching it, past the clip's cut, is drawn at the clip's edge; a click there puts
  the playhead in the stretch itself, with the clip selected, so its box shows on the
  preview and can be corrected there. Frames the blur never analysed (shown since by
  a transition set or made longer at the clip's end, or the clip made longer) are a
  red, lost stretch too: the box stays put there whatever the face does, so it is
  drawn dashed with a ⚠ and hides the wider area of a lost frame. Its tooltip says
  so (*"…the blur covers frames it never analysed (shown since by a transition or a
  longer clip): its box stays put there"*), not that the tracker lost the region.
  When they follow a stretch where the tracker was unsure at the end of what it
  analysed (or come before one at its start), the two make one red stretch, as
  Claude lists them, whose tooltip names both: the tracker unsure or lost on the
  frames it analysed, and frames never analysed beside them.
  A transition change made in the app that shows more of them says so at once in a
  notification naming the blurs (see [Notifications](#notifications)). When Claude
  changes transitions, Claude is told the same in its tool's answer, and the app
  shows only its usual *"Claude: …"* card, with the red stretch on the clip.
- **Next moment to check** (in the *Blur* section, and **Shift+B**) puts the playhead
  in the middle of the next stretch and selects the clip.
- To correct, the person drags the box (or its handles) where the face really is on
  that frame, then **Correct from here** (Enter): the analysis runs again from that
  frame, both ways, up to the neighbouring corrections or the original selection, and
  keeps the surer answer frame by frame. The correction is one undo step. Ten seconds
  are enough for a typical correction: go to the stretch, drag, Enter.
- When nothing is left to check, the *Blur* section says *"Followed with confidence on
  every frame"*.

### 5. Change the box by hand, and end the blur (decision record 0130)

What the person wants, as with keyframes in CapCut: see where the blur is at each
moment, fix it by hand without a new analysis, and make it disappear when the face
has left the picture.

- Paused on the clip, the *Blur* tab shows **the box at the playhead**: its centre
  (X, Y) and its size, in the video's pixels. Typing a value places the box there
  **by hand** on that frame: on the frame the blur is exactly that box, and around
  it the followed path is shifted towards it, little by little, up to the next box
  placed by hand or correction (after the last one the shift stays). Dragging a box
  on the preview offers **Place here** beside **Correct from here**: the first keeps
  the box on this frame only, at once; the second follows the face again from there.
- Boxes placed by hand show as orange dots on the clip in the timeline (a click
  goes to the frame) and as *Placed by hand* in the *Blur* tab, with ‹ › to go from
  one to the next and **Remove this box** to give the followed path back there.
- **Remove the blur from here** makes the blur hide nothing from the frame under
  the playhead on (in the direction the clip plays), up to where it already
  hides nothing; **Blur again from here** turns it back on, up to the end of that
  stretch. **Remove the blur where the face is lost (n)** does it on every red
  stretch at once. A stretch without blur shows as a dashed grey line on the clip,
  its box faint on the preview; it is no longer a moment to check. Each is one
  undo step.
- The box has no angle: blurs are upright ellipses or rectangles.

## Steadying a shaky clip (phase 8d)

What the person wants: a clip filmed by hand or while walking that no longer
shakes, without choosing anything technical.

1. **Stabilise** in the inspector's *Stabilise* section (videos only). The hint says
   what it does and about how long the analysis takes.
2. The camera's motion is measured in the background: *"Measuring the camera's
   motion… 42 % · about 8 s left"* with **Stop**. Editing goes on meanwhile, and the
   progress stays when another clip is selected. One clip is analysed at a time (a
   blur can be followed at the same time). A clip cut or trimmed meanwhile gets
   nothing, even a plain trim, which cannot be told from a cut (*"…so nothing was
   added: the pieces cut from it would stay shaky, and a trim cannot be told from a
   cut. Stabilise the clip again, and each piece cut from it."*). A transition
   changed beside it still lets the result through, but one showing the clip past
   what was analysed (what it showed then, under its neighbours' transitions too,
   and a second more on each side) leaves that part not steadied: the section says
   so, and **Analyse again** steadies it. Going home or opening another project
   stops the analysis.
3. When it ends, the clip is steadied in the preview at once, as one undo step, and a
   notification says *"Clip stabilised · enlarged by 6 %"* with **Undo**, which
   undoes the stabilisation only: it disappears once another step comes on top or
   another project is open. The picture is enlarged just enough to hide the moving
   edges.
4. The section then shows:

| Setting | What it does |
|---|---|
| **Smoothing** | 0.1 to 10 s, default 0.5 s. Larger values steady more but enlarge more and can make the picture float; smaller ones follow the camera more closely. Instant: no new analysis |
| *Enlarged by N %* | Read only: what the smoothing needs |
| On / off, Delete | The eye shows the shaky original without deleting the stabilisation; delete is undoable |
| **Analyse again** | Measures again, keeping the smoothing: after making the clip, or a transition beside it, longer |

Hints say when the clip, or a transition beside it (which shows the clip past its
cut), was made longer than its analysis (*"that part is not steadied"*), and how
many moments the camera could not be followed (a cut, a blurred or uniform
picture): the smoothing starts again there.

Splitting, trimming or changing the speed of a stabilised clip keeps every frame's
correction: both parts of a split stay steadied the same way.

## Subtitles (phase 8g)

The model and the drawing are in [subtitles.md](subtitles.md).

1. **Import.** *Import* under *Subtitles* in the *Text* tab, or drop an `.srt` file
   on the window (the import dialog takes them too). A new subtitle track appears on
   top, named after the file; the first cue is selected, and the notice says how many
   cues came in, with what was fixed to read the file in its details, and offers Undo.
   A broken file changes nothing: the notice names the line to fix.
2. **See.** The preview shows the subtitles as the export will: white letters with a
   black outline, a quarter of the height above the bottom on a vertical project.
   Cues are amber clips with the captions icon on their track: drag, trim, **S** to
   split, Delete, as with any clip, only between subtitle tracks.
3. **Fix a cue** (inspector, *Subtitle*): the words (`<i>` and `<b>` work; Ctrl+Enter
   validates, Esc cancels), *Start* and *End* to the millisecond, *Split at the
   playhead*, *Merge with the next*, *Delete*. *Add a subtitle at the playhead* (the
   timeline's toolbar; *Add* under *Subtitles* in the *Text* tab) adds a two-second cue
   and focuses its words.
4. **Style** (inspector, *Style of the track*, shared by every cue of the track):
   font, size, bold, colour, outline / box / nothing and its colour, outline width,
   bottom or top, margin, widest line. Claude can also set italic, case, letter
   spacing, a shadow and a glow, drawn as on titles (phase 8l).
5. **Export.** The video export burns them in. *Export as .srt…* writes the corrected
   file.

Removing silences also removes the same moments from the subtitles, so they stay on
the voice. A subtitle track can be hidden (eye), not muted.

## Sound (phase 8k)

The model is in decision records 0085 (fades), 0086 (loudness) and 0087
(extracted sound, mute all).

- **Fades.** *Fade in* and *Fade out* in the inspector's *Sound* section: the sound
  rises from silence over the clip's first seconds and falls to silence over its
  last ones, on top of its volume (keyframes included). They stay at the clip's
  edges when it is trimmed; a split gives the fade-in to the first part and the
  fade-out to the second. Fades longer than the clip together play shortened, and
  the section says so. Each change is one undo step; 0 removes a fade.
- **Extract audio** (videos): the video's sound becomes a clip of its own on an
  audio track (the lowest one free at that time, or a new *Audio* track), in sync,
  with the video's volume and fades; the video becomes silent (volume 0). The new
  sound clip is selected: move it, cut it, fade it or mute its track apart from the
  picture. One undo step puts the sound back in the video. A silent video (its sound
  extracted already) cannot be extracted again until its volume is raised.
- **Loudness.** *Measure* shows how loud the clip sounds, in LUFS (EBU R128, what
  YouTube, Spotify and TikTok measure), with its volume and fades. *Normalise to the
  target* measures, then sets the volume so the clip sounds as loud as the target
  (−14 LUFS by default; −16 for podcasts, −23 for broadcast). In the project
  inspector, *Normalise every clip* does it for each clip with sound, each on its own
  (lower the music afterwards if it should sit under a voice). Measuring runs in the
  background with progress and *Stop*; editing goes on. A clip changed meanwhile
  makes the normalisation change nothing, with a message to measure again. One undo
  step; the notice offers *Undo* and says when a clip stays too quiet even at 400 %.
- **Mute all sound**: see [Cut and arrange](#5-cut-and-arrange). The preview's own
  volume and mute: see [Watch and move around](#4-watch-and-move-around).

## Sound effects and beats (phase 8p)

The model is in decision records 0110 (sound effects), 0111 (speed without
keeping the pitch) and 0112 (beats).

- **Sound effects.** The inspector's *Sound effects* section, for clips with
  sound. *Voice* replaces the clip's effects with a ready-made voice (*Deeper*,
  *Higher*, *Robot*, *Telephone*, *Radio*; *No effect* removes them all), which
  stays editable. *Add an effect* offers those the clip does not have yet:
  *Pitch* (semitones, the length unchanged), *Equaliser* (bass, middle and treble
  in dB with their frequencies, a low cut and a high cut; 0 turns a cut off),
  *Echo* (delay, repeats, volume) and *Reverb* (room size, damping, room level).
  Each effect has an eye that turns it off without losing its settings, and a bin.
  They apply in a fixed order (pitch, equaliser, echo, reverb), and the preview
  plays them as the export writes them. Each change is one undo step.
- **Keep the pitch** (the *Speed* section, clips with sound, at one speed): on
  by default, voices sound the same at any speed. Off, the sound plays faster or
  slower as a whole, like a tape: faster is higher, slower is lower. The hint
  under the speed says which. A speed curve always keeps the pitch, so the
  switch is hidden while the clip follows one; the choice comes back with one
  speed.
- **Beats.** *Detect beats* in the *Beats* section finds the beats of the clip's
  music in the background, with progress and *Stop*; editing goes on, and the
  detection goes on when another clip is selected. The section then shows the
  number of beats and the tempo (as the clip plays it), and the clip on the
  timeline gets a thin line at each beat (taller for marked beats) and a tempo
  badge. Dragged edges of other clips snap to the beats (on the frame where the
  beat sounds, since edges fall on frames). The markers belong to
  the clip's sound: they follow it when it is moved, trimmed, split, sped up,
  played backwards or given a speed curve (whose tempo changes, so the section
  says the beats follow the curve instead of giving one). A notice offers *Undo*; the bin removes the markers. If the clip was deleted or
  plays another file by the time the detection ends, nothing is added and a
  message says to detect again.

## Music and sounds found on the internet

Decision record 0156. The library's *Sounds* tab: a genre, a mood or a noise becomes a
clip at the playhead, without leaving Kadr.

- **Searching.** One field (*"Sound or YouTube link"*), two kinds (*Music*, *Sound
  effects*) and a few suggestions that search in one click. Results come as one types,
  in French or in English. Rows are added under those there: none moves under the
  pointer. *More results* goes on.
  When nothing says every word, those Kadr knows are searched alone. When nothing is
  found, the tab proposes other words, not the same for music and for effects.
- **A row** has a round button to listen, the title, the length, one quiet word for the
  licence (*Free*, *Credit needed*) and the author, whose end is cut when it is long.
  While it plays, a thin line shows how far it is; the project's playback pauses. It is
  as loud as the preview: when the preview is muted, nothing is heard and the row says
  why. Space listens to the row that has the focus, Enter adds it, the arrows go from
  row to row.
- **Adding** (**+**) puts the sound at the playhead, on a free audio track. The button
  becomes a ring that fills, and stops the download when clicked (a double click only
  adds). Music longer than the video ends with its last picture, with a one-second fade;
  its edge can be pulled out again. A sound effect is added whole. The sound is selected
  when the person only waited for it. If they went on editing (a field being typed in,
  another clip selected, a blur being drawn), nothing they do is disturbed: a notice
  says that the sound is there, with *Undo*.
- **A download that breaks** is said in the row, and by a notice wherever the person is,
  both with *Continue*: the sound goes where it was asked for. When another search has
  replaced the row, the sounds still coming are listed at the bottom of the tab, with
  the same ring, or with *Continue* and a cross to give up.
- **Credits.** When a licence asks to name the author, a notice says so once. *Copy the
  credits*, at the bottom of the tab and in the export window once the file is ready,
  copies the text to paste under the video, for the sounds the project really uses. The
  export window gives those of the file, whatever changed in the project meanwhile. It
  is absent when nothing is owed.
- **Known songs** cannot be provided, and the list says it, with what to do instead:
  under the results, or first when the words look like the name of a song and nothing is
  found.
- **Limited use.** Sounds whose licence forbids commercial use, or asks to share the
  video the same way, appear only once *Also show sounds with limited use* is ticked,
  with a sentence saying what that means.
- **Privacy.** Before the first search, the tab says which sites receive the words
  typed, and that nothing else is sent.
- **Without a connection**, sound effects are still found (their names come with Kadr),
  as is music searched lately; the tab says that there is no connection.
- *Import my file* opens the usual file chooser.
- **A YouTube link** (decision record 0161), typed or pasted in the field, is not searched:
  a card takes the place of the list, with one button, *Add as MP3*, that puts the video's
  sound at the playhead. Ctrl+V of such a link anywhere in the editor opens the tab on it.
  - The first time, the card says what must be downloaded for that (yt-dlp and QuickJS,
    their size, github.com), and the button says *Download and add*. Enter in the field
    only goes to the button: a download is never started by habit.
  - The card then says what is being done (*Reading the link*, *Downloading the sound*,
    *Converting to MP3*) and how far, with the ring that stops it. Another link or a search
    sends it to the bottom of the tab, where it goes on.
  - One sentence under the card, always, says what it is for: one's own videos and free
    music.
  - Once added, a notice says the title and the folder of the MP3 file, and the field is
    empty again. When the video asks for a credit, it says that instead.
  - A failure is said in the card, in words that tell what to do (*private, deleted or
    limited*, *a live*, *more than two hours*), with *Try again*. When yt-dlp may be too old
    for YouTube, the button is *Update yt-dlp and try again*; when the programs are not
    there, it is *Download and add* again, with the sentence that says what.
  - The link of another site gets one sentence: only YouTube videos can be read here.
  - **On the phone** (decision record 0162), the field of *Music and sounds* does the same.
    A link pasted there puts the keyboard away, for its card to be seen. Nothing has to be
    downloaded first. A video whose sound is on its way keeps a row above the list when a
    search or another link takes the card's place. Once the sheet is closed, the line at the
    top of the editor says how far it is, as for the other sounds.
- **End with the video**, in the menu of a sound that goes on after the last picture,
  ends it there with a fade.

## Claude in the app (phase 7)

What the person wants: talk to Claude in Claude Desktop while the edit is open, and
see what Claude does, as it does it.

- Every change Claude makes shows **at once**: the preview, the timeline and the
  inspector follow, a notification says *"Claude a modifié le projet : Split clip 3 at
  0.5 s"* with **Undo**, and the clips Claude touched are outlined for a moment (a
  steady outline when animations are reduced). That Undo undoes Claude's step only:
  it disappears as soon as another step comes on top (the person's own edit, say).
- Claude's steps are in the **same history**: Ctrl+Z undoes them like any other, and
  the undo button's tooltip reads *"Annuler : Claude : …"*. Claude itself can only
  undo its own steps.
- When Claude opens or creates a project, the window shows it: *"Claude a ouvert
  « … »"*.
- Faces Claude blurs appear when their analysis ends, with the same notification.
- The person keeps editing meanwhile: Claude's calls and the person's gestures take
  turns, never mix.

### Proxies (Settings)

Two rows in the settings, under the interface size:

- **Proxies for heavy videos** (on by default), with one line saying what it does.
  Off, no proxy is made and the preview reads every original; on again, the open
  project's heavy videos get theirs (from the cache when they are still there).
- ***"Proxies on this computer: 1.2 GB"*** and **Delete the proxies**: stops the
  proxy being made, deletes every proxy (a notification says how much space it
  freed), and the preview reads the originals until the videos get proxies again
  (when their project is opened again, or a file is imported).
- Proxies live in the app's cache folder, never next to the project, and the cache
  keeps at most 10 GB, dropping the least recently used.

### Connecting Claude (Settings → Claude)

What the person wants: let Claude Desktop use Kadr without editing any file by hand,
and say which folders Claude may touch.

1. **Settings → Claude → *Connecter à Claude…*** opens a dialog. It says in one
   sentence what Claude can do and that the videos never leave the computer.
2. ***Dossiers que Claude peut utiliser***: the list of allowed folders, each with a
   remove button; a folder that no longer exists is marked *Introuvable*. *Ajouter un
   dossier…* opens the system's folder picker. With no folder yet, the list says to
   add the one holding the videos. Changes apply at Claude's next request.
3. ***Claude Desktop***: the configuration file Kadr found (or *Choisir…* another
   one), and a status line:
   - *Connecté*: Claude Desktop starts this Kadr;
   - *Pas encore connecté*;
   - *another copy of Kadr, or a configuration made by hand*: Connect replaces it;
   - *not valid JSON*: Kadr will not change it, and says how to fix it;
   - *kadr-mcp not found next to the app*: says how to build or reinstall it.
4. **Connecter Kadr à Claude Desktop** (*Reconnecter* when already connected)
   writes the entry, then says to quit Claude Desktop completely and reopen it.
5. ***Claude Code (facultatif)***: the `claude mcp add` command, with *Copier la
   commande* (and a message to copy it by hand if the clipboard refuses).

![The Connect to Claude dialog](screenshots/desktop-connect-to-claude.jpg)

## States every screen handles

| State | What the user sees |
|---|---|
| Empty | An explanation and the next action (drop zone, *"Drag a media file here…"*) |
| Loading | A spinner where the content will be; the rest stays usable |
| Error | What happened, why, what to do; never a raw code. Engine messages are translated for the cases the app knows, and shown as they are otherwise |
| Long text | Names are cut with an ellipsis and shown whole in a tooltip; French, about 20 % longer than English, is the reference for widths |
| Not saved | The top bar says *Saving…* when a save lasts more than a second, and *Not saved* when it failed, with the reason as a tooltip. Going home, or closing the window, waits for the save. When it fails, nothing is left without asking: *"The last changes are not saved"*, with **Save elsewhere…**, **Keep editing** and **Leave without saving** (*Close without saving* for the window) |
| Missing file | A media file moved since the project was saved: its tile and clips are marked *Missing*, the preview shows a placeholder. A LUT file moved: the clip is shown without its look, and the inspector says so under the LUT's name (*"… cannot be found: … Choose the file again."*). Relinking arrives after the MVP |

## Notifications

Small cards at the bottom of the preview, for 5 seconds (longer when they hold an
action), never stacking more than three:

- after destructive or surprising actions, with **Undo**: clip deleted, format changed
  by the first video, format changed for an export preset;
- background work finished: export done (with *Show in folder*), a face blurred
  through a clip (with *Undo*, and how many moments to check);
- a transition change made in the app that makes blurred clips show frames their
  blur never analysed: *"To check: Blur 1 of “interview.mp4” now cover(s) frames
  never analysed, where the box stays put (red stretches, Shift+B)"*, with the
  details of how to correct it; the next one about the same blurs replaces it
  (each arrow key in a transition's length can bring one), while one about other
  blurs shows beside it. Claude's transition changes show the
  *"Claude: …"* card instead, and Claude's answer names those blurs;
- errors that are not tied to a dialog (an unreadable imported file).

The **Undo** of a notification undoes the step it announces only, in its project: it
disappears once another step comes on top (Claude's change, say) or another project
is open, so it never undoes something else.

## Keyboard shortcuts

The full list is also in the app (`?`). Shortcuts do not fire while typing in a field.

| Group | Action | Keys |
|---|---|---|
| Playback | Play / pause | Space |
| | Backwards / pause / forwards (repeat for 2×, 4×) | J / K / L |
| | Previous / next frame | ← / → |
| | One second back / forward | Shift + ← / → |
| | Previous / next cut | ↑ / ↓ |
| | Start / end | Home / End |
| | Preview in full screen (Escape leaves it) | F |
| Editing | Split at the playhead | S |
| | Delete the selection | Delete, Backspace |
| | Delete and close the gap | Shift+Delete |
| | Duplicate the selection | Ctrl+D |
| | Replace a clip's media (while dropping a library file on it) | Ctrl (held) |
| | The clip's menu | Right click |
| | Undo / redo | Ctrl+Z / Ctrl+Y, Ctrl+Shift+Z |
| | Deselect | Esc |
| | Add a title at the playhead | T |
| | Move what is chosen on the preview, once the preview was clicked (Shift: 10 pixels) | ← ↑ ↓ → |
| | Drag on the preview without guides / in one direction, or by steps of 15° | Alt or Ctrl / Shift (held) |
| | Blur a region (draw a box on the preview); then Enter to follow it, Esc to leave, arrows to move the box | B |
| | Next moment of a blur to check | Shift+B |
| Timeline | Zoom in / out | + / − , Ctrl + wheel |
| | Fit the whole edit | Shift+Z |
| | Snapping on / off | N |
| | Drag without snapping | Alt (held) |
| Project | Import files | Ctrl+I |
| | Export | Ctrl+E |
| | Save (automatic anyway) / save as | Ctrl+S / Ctrl+Shift+S |
| | New / open | Ctrl+N / Ctrl+O |
| Help | This list | ? |

Customisable shortcuts are planned after the MVP; the sheet already lists them in
one place.

## Languages

French and English from the start. The language follows Windows (French if Windows
is in French, English otherwise) and can be changed in the settings without
restarting. Every string lives in a translation file, keyed by meaning; numbers,
sizes and dates use the language's conventions (*17,6 Mo* / *17.6 MB*).

## Accessibility

- Contrast at least WCAG AA in both themes (checked token by token in
  [design-system.md](design-system.md)).
- Everything works with the keyboard: logical tab order, visible focus ring, panels
  reachable with F6, the timeline navigable with arrows when focused.
- Icons always have a label (tooltip and `aria-label`); information is never carried
  by colour alone.
- Interface size 80–150 % in the settings; `prefers-reduced-motion` is respected.

## What the MVP leaves for later

| Later | Phase |
|---|---|
| *Connect to Claude* screen | 7 |
| Transitions, keyframe curves, silence removal, stabilisation, subtitles | 8 |
| First-launch tour and sample project; customisable shortcuts; relinking moved files | after the MVP |

The layout keeps room for them: phase 7's blur tools live in the inspector (a
*Blur* section) and on the preview, Claude's status in the top bar.

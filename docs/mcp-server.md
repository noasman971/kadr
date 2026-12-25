# The MCP server: Claude edits videos in Kadr

Kadr ships a local **MCP server**, `kadr-mcp`. The user adds it to Claude Desktop or
Claude Code, describes the edit in their own conversation, and Claude calls Kadr's
tools on their computer. **No API key, no extra cost**: a regular Claude
subscription is enough, and Kadr never talks to Anthropic
([decision 0004](decisions/0004-claude-through-local-mcp-only.md)).

Setup for users is in the [README](../README.md#editing-with-claude). The desktop
app's installer puts `kadr-mcp` next to the app, where its *Connect to Claude* screen
finds it ([decision 0032](decisions/0032-installer-ships-kadr-mcp-as-a-sidecar.md)).
This page is the reference: how the server works, every tool and its rules.

## How it fits together

```mermaid
flowchart LR
    claude[Claude Desktop / Claude Code] -- "MCP over stdin/stdout" --> mcp[kadr-mcp]
    mcp -- "app open: local pipe" --> app[Kadr app<br/>its KadrToolbox, its project]
    mcp -- "app closed" --> toolbox[KadrToolbox<br/>kadr-tools]
    toolbox -- "one transaction per call" --> session[EditSession<br/>kadr-core]
    toolbox -- "pictures, export, files" --> engine[kadr-engine]
    session -- "saved after every change" --> file[(project.kadr)]
    engine --> media[(videos, exports)]
```

- **`kadr-tools`** defines every tool once: name, description written for a
  language model, JSON schema of its parameters (generated with `schemars` from a
  Rust struct), and the code. It has no MCP dependency, so the desktop app can
  reuse it ([decision 0010](decisions/0010-mcp-server-with-rmcp.md)).
- **`kadr-mcp`** serves them with the official Rust SDK, `rmcp`, over stdio. Each
  call runs on a blocking thread, one at a time. Nothing but the protocol is
  written to stdout; logs go to stderr (`KADR_LOG=debug` for more).
- **App mode** (phase 7): when the Kadr app is open, the server passes each call to
  it through a local pipe and the app runs it on the project its window shows, live
  ([decision 0030](decisions/0030-claude-edits-the-open-app-through-a-local-pipe.md),
  see [When the app is open](#when-the-app-is-open)).
- **File mode** (phase 5): when the app is closed, the server edits a `.kadr` file
  directly and saves it after every successful change
  ([decision 0012](decisions/0012-file-mode-saves-every-change.md)).

## Starting the server

```text
kadr-mcp [--allowed-folder <FOLDER>]... [--kadr-settings <FILE>]
```

- `--allowed-folder`: a folder Claude may read and write in; repeat it for several
  ([decision 0011](decisions/0011-allowed-folders-as-server-arguments.md)).
- `--kadr-settings`: the `claude-access.json` file of the app's *Connect to Claude*
  screen. Its folders are allowed too, and the file is **read again before every
  call**, so a folder added or removed on the screen applies to Claude's next
  request without restarting anything
  ([decision 0031](decisions/0031-claude-access-settings-file.md)). The configuration
  the screen writes passes only this option.
- The folders allowed are the union of both. Without any, the server starts but
  every file tool explains how to allow a folder.
- `KADR_LOG=debug` logs more (to stderr); `KADR_APP_LINK_ADDRESS` names another
  pipe for the app link.

## When the app is open

Before every call, `kadr-mcp` tries the app's pipe (`\\.\pipe\kadr-app-<user>` on
Windows, a Unix socket only the user can open elsewhere; `kadr-app-link`):

| The app… | The call |
|---|---|
| answers | runs in the app, on the project its window shows, in its undo history. The user sees each change at once, with *"Claude a modifié le projet : …"*, **Undo**, and the changed clips outlined |
| is closed | runs here, on the project file. The first answer after the app closed says so, and the app's last project is reopened from its file. When it cannot be (outside the allowed folders, for example) or the app had none open, **no project** is open: the project opened here before the app never takes the call |
| is there but the exchange fails | is **not** run again here (it may have been applied in the app): Claude is told to check with `get_timeline` |
| does not prove it is the Kadr app, or cannot be opened | **nothing is sent to it**; the call runs here, on the project file, and the answer starts with a note saying so (see below) |

- The first answer after the app appears starts with *"Note: the Kadr app is open…"*.
- `open_project` and `create_project` open the project **in the app's window**.
- **Undo is shared**: `undo` and `redo` only undo or redo Claude's own steps. When the
  user changed something since, they refuse and say so, so Claude never undoes the
  user's work (the user's Ctrl+Z undoes anything).
- The allowed folders are those of the server's arguments and of the
  `--kadr-settings` file, read before each call; each call carries them to the app,
  which also adds the folders of its own settings.
- Tools that only read run on a copy of the app's project (the window never waits for
  a contact sheet); tools that change it hold the project for the call, so a gesture
  and a call never interleave.
- `blur_region` and `stabilize_clip` analyses run in the app, which adds them to its
  project as soon as they end.
- An analysis (a blur or a stabilisation) or a transcription started on the project
  file before the app answered is **stopped** when calls go to the app: the app may
  have the same project open, and its next save would erase an effect or cues written
  to the file behind its back; its task ids are its own, too. The first answer from
  the app names each one stopped (*"blur-1 (a new blur on clip 3 of …)"*,
  *"stabilize-1 (a stabilisation of clip 3 of …)"*, *"speech-1 (a transcription of
  …)"*) and asks Claude to call `blur_region`, `stabilize_clip` or
  `transcribe_speech` again, and passes on what happened in the background that
  Claude was not told yet.
- `KADR_APP_LINK_ADDRESS` names another pipe (tests, two apps while developing).

**The app proves itself first**
([decision 0071](decisions/0071-the-app-proves-itself-to-kadr-mcp.md)). Pipe names are
shared by every account of a Windows computer, so another account's program could
create the app's pipe while the app is closed. Before sending anything, `kadr-mcp`
sends a random challenge, and the app answers with it signed (HMAC-SHA-256) with a
key only the user can read: `claude-link.key` in the app's local data folder
(`%LOCALAPPDATA%\org.kadr.desktop\` on Windows), written by the app when it starts.

- Nothing listening (the app is closed, or never ran): file mode.
- A wrong proof, no proof within 5 seconds (opening the address included), a damaged
  key file, or a program listening while there is no key file (an older Kadr app):
  nothing is sent, the call runs on the project file, and the answer starts with
  *"Note: a program listens where the Kadr app listens but did not prove it is the
  Kadr app…"*.
- An address that cannot be opened (another account's pipe, an app run as
  administrator) or stays busy: nothing is sent either, and the call runs on the
  file with *"Note: the Kadr app's address could not be opened…"*.
- An older `kadr-mcp` with a newer app (or the reverse): the call runs on the file
  with a note asking to update both. The installer updates both together.
- Nothing to configure: the app and `kadr-mcp` find the key file themselves.

## Rules every tool follows

| Rule | How |
|---|---|
| Units | Times in **seconds** (timeline time unless the name says otherwise, for example `source_start_in_seconds`). Sizes and positions in **pixels**, origin at the **top-left corner**, x to the right, y down. |
| One call = one undo step | Each changing call is one transaction labelled `Claude: …` in the history; `undo` reverts a whole call. |
| Clear errors | Failures are tool results with `isError: true` and a sentence saying what to do, listing the valid choices: *clip 999 does not exist; existing clips: 3, 5, 8*. Unknown or misspelt parameters are reported, not ignored. |
| Allowed folders only | Paths must be absolute and inside a folder given with `--allowed-folder` (checked after resolving links and `..`) — see [decision 0011](decisions/0011-allowed-folders-as-server-arguments.md). Media and colour LUT paths stored in a project are checked too (a LUT file that has gone is accepted: the clip is drawn without its look; so is one of Kadr's own looks, `kadr-look-….cube`, which the apps keep in their own folder, decision record 0158). |
| No silent overwrite | An existing file is only replaced with `"overwrite": true`. A project file changed by another program since Kadr read it is never overwritten, saved over or read from the old copy (pictures, export): the call is refused and Claude reopens it. |
| No deletion | No tool deletes a file. Removing clips, tracks or media only changes the project. |
| Pictures for Claude | JPEG, longest side at most **1024 pixels**, with the original size and the factor to convert measured positions back to original pixels. |
| Long tasks | `export`, `blur_region` and `stabilize_clip` answer at once with a task id (`export-1`, `blur-1`, `stabilize-1`); `get_export_status`, `get_blur_status` and `get_stabilization_status` follow them, `cancel_export`, `cancel_blur` and `cancel_stabilization` stop them. |
| Snapping | A clip edge given within half a frame of another clip's edge on the same track snaps onto it, so a time copied with rounding (`1.999999`) does not overlap by a microsecond. |

## The tools

### Project

| Tool | What it does |
|---|---|
| `get_project_info` | Open project (file, size, frame rate, duration, counts), what undo/redo would do, recent history, allowed folders. Works without a project: call it first. |
| `create_project` | New `.kadr` file, opened at once. `canvas`: `vertical_1080x1920`, `landscape_1920x1080` (default), `landscape_3840x2160`, `square_1080x1080`, or `width_in_pixels` + `height_in_pixels`; `frames_per_second`; `overwrite`. |
| `open_project` | Opens a `.kadr` file (warns about media outside the allowed folders). |
| `save_project` | Saved already after every change; with `file_path`, "save as" and continue in the copy. |
| `set_project_settings` | Canvas size (preset or custom), frame rate, background colour. |
| `undo`, `redo` | One whole tool call at a time. |

### Media

| Tool | What it does |
|---|---|
| `find_media_files` | Searches the allowed folders (or one `folder`) for videos, sounds and images; `name_contains`, `kind`, `include_subfolders`, `maximum_results`. Says which files are already imported. `kind` `color_lut` lists colour LUT files (`.cube`) instead, `kind` `subtitles` subtitle files (`.srt`); they are never listed otherwise. |
| `probe_media` | Kind, duration, picture size, frame rate, sound, without importing. |
| `import_media` | Imports `file_paths` in one undo step; a file already imported returns its existing `media_id`. A `.cube` file is refused with a pointer to `add_color_lut`, an `.srt` file with one to `import_subtitles`. |
| `list_media` | The project's media and the clips using each. |

### Timeline

| Tool | What it does |
|---|---|
| `get_timeline` | Canvas, duration, tracks from the bottom up with a line per clip. |
| `get_clip` | Everything about one clip: times, source range, speed (or `speed_curve`: its slowest and fastest speeds and its points, each with `position`, `time_in_clip_in_seconds`, `speed` and `curve`), `direction` when it plays backwards, volume, `sound_fades` (when set), opacity, placement (`center_x_in_pixels`/`center_y_in_pixels` on the canvas, `scale`, rotation, crop), text style, animations, effects. A value animated with keyframes is `null` there and listed under `animations`: each keyframe's `time_in_clip_in_seconds`, `value` (in the same unit as the tool parameter: positions on the canvas from the top-left corner), `curve` and, for `bezier`, `bezier_handles`. |
| `add_track` / `remove_track` | `kind` video or audio, `name`, `position` top or bottom. Removing a track removes its clips (undoable). |
| `set_track` | Mutes or unmutes (`muted`), hides or shows (`hidden`) a `track_id`, both in one undo step (phase 8j). A muted track is not heard, a hidden one not drawn, in the preview and the export; its clips stay. Muting a subtitle track (no sound) or hiding an audio track (no picture) is refused with the way forward; a call that changes nothing says so and adds no undo step. `get_timeline` shows `is_muted` and `is_hidden` for each track. |
| `add_clip` | Places a media: whole file by default, or `source_start_in_seconds`–`source_end_in_seconds`; at the end of the first track of the right kind (created if needed) or at `start_time_in_seconds` / on `track_id`; `duration_in_seconds` for still images (default 5). |
| `remove_clip` | With `close_gap`, later clips of the same track move earlier (ripple delete) and subtitle tracks lose the same moment, one undo step (`RemoveClipsAndCloseGaps`, decision record 0099). |
| `move_clip` | New start, optionally another track. |
| `trim_clip` | New start and/or end on the timeline; moving the start also moves the source start, so the picture stays in sync. |
| `split_clip` | Cuts at a timeline time; the second part gets a new `clip_id`. |
| `duplicate_clip` | Copies a clip with everything it has (placement, crop, flips, keyframes, speed, volume, colour, LUT, blurs and stabilisation with their analyses, transitions, a text's words and style), with new ids, on the same track: right after the original when free, otherwise at the first free place after it; nothing else moves. The answer says which rule applied. Decision record 0095 (phase 8m). |
| `replace_clip_media` | Makes a video, image or sound clip show another imported `media_id` (from its start, or `source_start_in_seconds`), keeping its place, settings and transitions. A shorter media makes the clip shorter (its end moves earlier); tracked blurs and stabilisations are removed and listed in the answer. A video track takes anything with a picture, an audio track anything with sound; the same media, a text, a subtitle or a freeze frame is refused. Decision record 0096. |
| `freeze_frame` | Holds the picture a video clip shows at `time_in_seconds` (inside it, or its end for its last picture) for `duration_in_seconds`: the clip is cut there, a freeze frame clip (kind `freeze_frame`, `holds_source_time_in_seconds`) is inserted, and the rest of the clip, the later clips of its track and the subtitle cues move later. The still keeps the clip's look at that moment, has no sound, and takes no blur or stabilisation analysis. One undo step. Decision record 0097. |

### Clip properties

| Tool | What it does |
|---|---|
| `set_clip_speed` | 0.1× to 16×, sound keeps its pitch; `shift_later_clips` moves the following clips along. `keeps_pitch: false` plays the sound faster or slower as a whole, its pitch following the speed like a tape (decision record 0111); `get_clip` shows `pitch_follows_speed`. Replaces a speed curve. |
| `set_speed_curve` | Makes the speed change along the clip (decision record 0115): a `preset` (`montage`, `hero`, `bullet`, `flash_in`, `flash_out`), or `points` (`position` 0 to 1 in the clip, `speed`, `curve` to the next point: `linear`, `ease_in`, `ease_out`, `ease_in_out`, `hold`), or `remove: true` (normal speed). Exactly one of the three. The sound keeps its pitch along a curve. The clip's start stays and its end follows; a clip that would overlap the next one is refused unless `shift_later_clips` moves the later clips of the track along. |
| `set_clip_direction` | `forwards`, `backwards` (pictures and sound) or `backwards_without_sound` (decision record 0116). Blurs and stabilisation keep following the file's frames; keyframes stay in clip time. |
| `set_clip_volume` | Multiplier 0 to 4. An animated volume keeps its shape, scaled; sound fades (`set_sound_fades`) multiply it and stay as they are. |
| `set_transform` | Centre on the canvas, `scale` (1 = fits inside), `fit` `fit_inside` / `fill_canvas` (computes the covering scale, for example a landscape video in a vertical project), rotation, opacity, crop fractions, and `flip_horizontally` / `flip_vertically` (mirror the picture; the crop and blur rectangles stay in source pixels, so they follow the flip; decision record 0098). An animated position, scale or rotation is refused there: use `set_keyframes`. |

### Keyframes

| Tool | What it does |
|---|---|
| `set_keyframes` | Replaces the keyframes of one `property` of a clip (`center_x_in_pixels`, `center_y_in_pixels`, `scale`, `rotation_in_degrees`, `opacity`, `volume`) with a list, in any order. Each keyframe: `time_in_clip_in_seconds` (from the clip's start, rounded to the nearest frame, at most the clip's duration), `value` in the property's unit, `curve` to the next keyframe (`linear` by default, `ease_in`, `ease_out`, `ease_in_out`, `hold`, or `bezier` with `bezier_handles` `[x1, y1, x2, y2]` from 0 to 1, as CSS `cubic-bezier()`). Moving or changing a keyframe is sending the list again; an empty list removes the animation, keeping the last keyframe's value (as the app does). Refuses a sound property on a title or a picture property on a sound, two keyframes on one frame, a value out of range, a keyframe past the clip's end. One undo step. Decision record 0054. |

### Content

| Tool | What it does |
|---|---|
| `add_text` | A text from `start_time_in_seconds` for `duration_in_seconds`, on a "Texts" track above the videos; size (default canvas height ÷ 16), colour, font, alignment, centre position, `entry_animation`, `exit_animation` and `loop_animation` (below), and its look: a `template` (a ready-made moving title from `list_title_styles`), a `preset` (a named look from the same list) and/or a `style` object (below). |
| `edit_text` | Words, style, look (`template`, `preset`, `style`) and animations of a text clip; only what is given changes, in one undo step. |
| `list_title_styles` | `templates`: Kadr's 33 moving titles, each with its category and a one-line description. `styles`: the named looks, Kadr's 23 with a one-line description, then those the user saved in the app, each with its whole style at the size it was made for (`moves` when it brings animations). `fonts`: the 34 families that are part of Kadr, by category. Decision records 0091 and 0155. |
| `add_color_adjustment` | Exposure (stops), contrast, `highlights` and `shadows` (−1 to 1), saturation, `hue_in_degrees` (−180 to 180), temperature, `tint` (−1 green to 1 magenta); with `effect_id`, changes an existing one. Applied after sharpening and the chroma key, before the LUT and the vignette (decision record 0108). |
| `add_color_lut` | The look of a `.cube` file (`lut_file_path`), at a `strength` from 0 to 1, applied after the colour adjustments. The file must be inside the allowed folders and named `.cube`; it is read before the project changes, so a wrong file is reported with its line number. One per clip: with `effect_id`, changes the file or the strength. A clip may already hold one of Kadr's own looks, chosen in the app (`kadr-look-….cube`): its strength changes the same way, without naming its file. Answers the LUT's title and size. |
| `remove_effect` | Removes one effect (colour adjustment, colour LUT, chroma key, sharpening, vignette, blur or stabilisation). |

Text animations (phase 8j, model in
[transitions-and-text-animations.md](transitions-and-text-animations.md)):
`entry_animation` and `exit_animation` are each `{ "style", "direction",
"duration_in_seconds" }`. `style` is one of the 28 styles (`fade`, `slide`,
`type_on`, `rise_by_letter`…, read from the engine, so a new one is offered at
once), or `none` to remove it; `direction`, for a slide only, `up` (default), `down`, `left` or `right`; `duration_in_seconds` more than 0
and at most 60. What is left out keeps the text's current value (a new animation
is a 0.8-second fade). The exit plays its style backwards. A direction on another
style, or `none` with a direction or duration, is refused with the parameter named.
`loop_animation` is `{ "style", "period_in_seconds" }`: one of the 12 loops or
`none`, and how long it takes once (0.2 to 60 s; a new style starts at its own
speed). `get_clip` and `get_timeline` show a text's `entry_animation`,
`loop_animation` and `exit_animation`.
`add_transition` on a text is refused with a pointer to these parameters: texts
take animations, never transitions.

**Title styles** (phase 8l, decision records 0090 and 0091). `style` is a nested
object (`serde`'s `flatten` does not work with `deny_unknown_fields`, which reports a
misspelt setting to Claude):

| `style` value | Meaning |
|---|---|
| `bold`, `italic`, `underline` | `true` / `false`. Bold and italic use the font's own face when it has one; otherwise Kadr thickens or slants the letters. `get_clip` says which (`bold_drawn_with`, `italic_drawn_with`) and notes a font the computer does not have (`font_note`). |
| `case` | `as_typed` (default), `uppercase`, `lowercase`, `title_case`: how the letters are shown; the words stay as typed. |
| `letter_spacing_in_pixels`, `line_spacing` | Extra space between letters (negative tightens, ±1000); distance between lines as a multiple of the usual one (0.5 to 4). |
| `outline` | `color`, `width_in_pixels` (0.1 to 200). |
| `shadow` | `color`, `offset_x_in_pixels`, `offset_y_in_pixels` (±1000), `softness_in_pixels` (0 = hard, up to 500). |
| `glow` | `color` (default the letters'), `radius_in_pixels` (0.5 to 500), `strength` (0 to 1). |
| `background` | A box behind the lines: `color`, `padding_in_pixels`, `corner_radius_in_pixels` (0 to 1000). |

An effect object with `"enabled": false` removes the effect (with no other setting, or
it is refused); any other value turns it on, with defaults suited to the font size for
what is left out (outline 6 % of the size, black; shadow 60 % black, 4 % down, 8 %
soft; glow 25 % of the size at strength 0.6; box 60 % black, padding 25 %, corners
15 %). Colours are `#RRGGBB` or `#RRGGBBAA`.

`template` is applied before everything else: it sets the font, the size (or takes the
`font_size_in_pixels` given), the look, the three animations and, for `edit_text`
only while the text was never moved, the place.
`preset` takes a built-in id or a saved name, in any case. It is applied next, then
the other values given: the text keeps its own size (or the `font_size_in_pixels`
given) and alignment, and the preset's lengths are scaled from the size it was made
for. The user's saved looks are in `title-style-presets.json` next to
`claude-access.json`; `kadr-mcp` finds it next to its `--kadr-settings` file, and the
app gives its own to the calls it runs. Without one (tests, a bare `kadr-mcp`), only
Kadr's looks are offered.

### Compositing and picture effects (phase 8o)

| Tool | What it does |
|---|---|
| `set_blend_mode` | `blend_mode` of a video, image or text clip: `normal`, `multiply`, `screen`, `overlay`, `add`, `darken`, `lighten`, `soft_light`, `difference` (decision record 0105). `get_clip` shows `blend_mode` unless it is normal. |
| `set_background_fill` | `kind`: `blurred_copy` (with `blur_strength`, 0 to 1, default 0.5 or the current value), `color` (with `color`, `#RRGGBB`, default black or the current colour) or `none`, for a video or image clip that does not cover the canvas (decision record 0106). `get_clip` shows `background_fill` when there is one. |
| `set_chroma_key` | Makes a colour of a video or image transparent (decision record 0107): `key_color` (`#RRGGBB`) or `pick_color_at` (`x_in_pixels`, `y_in_pixels` in the clip's source picture as `get_frame` with `clip_id` shows it, and `time_in_seconds` on the timeline; the 5 × 5 pixels around are averaged), then `similarity` (default 0.2), `softness` (0.1), `spill_suppression` (0.5). One per clip: calling again changes it, without a colour it keeps the current one; giving both a colour and a point, or neither on a clip without a key, is refused. |
| `set_sharpening` | `amount` from 0 to 1 (0 removes it): an unsharp mask on brightness. |
| `set_vignette` | `amount` from 0 to 1 (0 removes it) and `softness` (0 sharp ring to 1 gradual, default 0.5 or the current value), relative to the clip's window. |

Each is one undo step and answers the clip's details (or its effects), with a pointer
to `get_frame` without `clip_id` to look at the result. `get_clip` lists the effects
`chroma_key` (`key_color`, `similarity`, `softness`, `spill_suppression`), `sharpening`
(`amount`) and `vignette` (`amount`, `softness`), and colour adjustments with their
`highlights`, `shadows`, `hue_in_degrees` and `tint`.

### Transitions

Edge transitions (decision records 0050 and 0058, model in
[transitions-and-text-animations.md](transitions-and-text-animations.md)): `style`
`fade` (default) or one of the 32 others ([the
list](transitions-and-text-animations.md#the-styles), decision record 0154), named
as in project files (`dip_to_black`, `whip_pan`…); `direction` for the styles that
have some, the first of the list by default (`left`, `in` or `horizontal`);
`duration_in_seconds` 0.5 by default, at most 60. A cut has one transition, the
start of the clip after it. Claude's tools never move a clip for a transition: they
do not lend pictures as the phone does, and say where a last frame is held.

| Tool | What it does |
|---|---|
| `add_transition` | One transition at `edge` `start` (default) or `end` of a video or image `clip_id`. At a cut, the clip before keeps showing underneath (a fade is a dissolve, a slide pushes it out); `end` at a cut sets the next clip's start. With nothing touching, the clip appears from (or goes into) what is below it. A direction that does not fit the style (a fade with a direction, a wipe going `in`) is refused, with the ones that do. |
| `add_transitions_at_cuts` | The same transition at every cut of the timeline, of `track_ids`, or at both edges of `clip_ids`, one undo step (`SetTransitionsAtCuts`). Cuts into a text are skipped. The answer counts the cuts and names those where the clip before has no video left, whose last frame is held, and for how long. Like those of `add_transition` and `remove_transitions`, it also names the tracked blurs the change made show frames they never analysed, to check and correct with `blur_region` (see [Blurring a face](#blurring-a-face)). |
| `remove_transitions` | The transitions of one `clip_id` (both edges, or `edge`; at a cut also the neighbour's touching edge), of `track_ids`, or of the whole timeline (`everywhere: true`), one undo step. Fades made by the old `add_transition` (before phase 8i) are opacity keyframes: the answer points them out, to remove with `set_keyframes`. |

`get_timeline` shows each clip's `start_transition` and `end_transition` (style,
direction, duration). Transitions change the picture only: Claude fades the sound
with volume keyframes (`set_keyframes`).

### Subtitles

Decision record 0056; the model, the `.srt` reader and the drawing are in
[subtitles.md](subtitles.md).

| Tool | What it does |
|---|---|
| `import_subtitles` | Reads an `.srt` file (`file_path`, inside the allowed folders) and adds its cues on a new subtitle track on top, in the canvas's default style (a black outline, centred, a quarter of the height above the bottom on vertical canvases) or with `style` changes. `start_time_in_seconds` moves every cue later; `track_name`. A broken file is reported with its line number and nothing changes. Answers the track, the cue count, the warnings (cues shortened, codes removed…) and the first cues. One undo step. |
| `list_subtitles` | Cues with `clip_id`, start, end (seconds) and text, and their track's style; `track_id`, a time window (`start_time_in_seconds` / `end_time_in_seconds`), `text_contains`, `maximum_cues` (default 200). |
| `edit_subtitles` | A list of `changes`, applied in order as **one** undo step, all or nothing: `edit` (text, start, end), `add` (on `track_id`, the only subtitle track, or a new one), `remove`, `split` (at `time_in_seconds`, the words shared or given as `first_text` / `second_text`), `merge` (with `next_clip_id`). Edges within half a frame of a neighbour snap onto it. Answers the new cues' ids. |
| `set_subtitle_style` | `style` changes for a subtitle track: `font_family`, `font_size_in_pixels`, `bold`, `italic`, `case`, `letter_spacing_in_pixels`, `text_color`, `backdrop` (`outline`, `box`, `none`), `backdrop_color`, `outline_width_in_pixels`, `position` (`bottom`, `top`), `margin_in_pixels`, `maximum_line_width_percent`, and the `shadow` and `glow` objects of titles' `style` (`"enabled": false` removes them). |
| `export_subtitles` | Writes a subtitle track to an `.srt` file (`file_path`, `.srt` added if missing, `overwrite`). |
| `transcribe_speech` | Starts recognising the speech of the timeline **on this computer** (decision record 0057) and answers at once with a task id (`speech-1`). The cues are added when it finishes, as one undo step, on a new subtitle track, or in place of `track_id`'s cues over the range (that track must still be there then, and its cues edited meanwhile over the range are replaced too: the description says to leave them), to the same opening of the project only (`EditableProject::opening_identity`, recorded when it starts: a project renamed or saved under another name meanwhile keeps them, one closed, opened again or replaced by `create_project` fails with the reason); if the sound heard moved meanwhile (`SoundLayout`: a clip with sound, on a track that is not muted, moved, cut, trimmed, added, removed or given another speed, or a track holding such clips muted or unmuted, by Claude or by the user in the app, undo and redo included), nothing is added and the task fails, asking to transcribe again. The description lists these changes for Claude. `language` (`fr`, `en`…, detected otherwise), `model` (`fast` 60 MB, `balanced` 190 MB, `accurate` 574 MB), `start_time_in_seconds` / `end_time_in_seconds`, `maximum_characters_per_cue` (10–200). Refused while another transcription runs; when that one belongs to a project closed or opened again since, whose cues can never be added, the refusal says to cancel it rather than wait. When the model is not on the computer, it refuses and names its size and source: Claude must ask the user, then call again with `allow_model_download: true`. |
| `get_transcription_status` | Every transcription's stage (downloading the model, loading it, mixing the sound, recognising), its progress, then the track and cue count, the language and how long it took, or why it failed. |
| `cancel_transcription` | Stops a transcription (`task_id`); nothing is added. A model download stopped with it keeps what it received, which the next download of that model continues. |

- `get_timeline` lists a subtitle track's cue count and time span instead of every cue
  (`subtitles`, with a pointer to `list_subtitles`).
- `add_track` takes `kind` `subtitle`; `get_clip`, `move_clip`, `trim_clip`,
  `split_clip` and `remove_clip` work on cues.
- Cues follow the timeline. `remove_silences` and `remove_clip` with `close_gap` remove
  the same moments from the subtitle tracks, so subtitles stay on the voice.
- `get_frame` shows the subtitles burned in, as the export does.
- A finished transcription is added to the project before the next tool runs, and
  told in a "Meanwhile, in the background" note, like blur analyses.

### Seeing the video

| Tool | What it does |
|---|---|
| `get_frame` | Without ids: the **finished timeline picture** (what the export shows). With `clip_id`: the clip's **source picture** at a timeline time, tracked blurs applied, not steadied, before placement — positions on it are source pixels, the coordinates of a blur rectangle. With `media_id`: a file's picture at a time into the file. |
| `get_contact_sheet` | 2 to 48 thumbnails (default 12) evenly spread over a media file, a clip or the finished timeline, each labelled with its time, in one picture of at most 1024 pixels. |

Single pictures are drawn with the CPU renderer: starting the GPU takes longer than
drawing a frame. The pixel work is in `kadr_engine::still_frames`.

### Blurring a face

| Tool | What it does |
|---|---|
| `blur_region` | Hides what is inside a rectangle (a face, a plate, a screen) through a whole video clip. The rectangle is given on **one** frame: `clip_id`, `time_in_seconds` (timeline time, as for `get_frame` with `clip_id`), `left_in_pixels`, `top_in_pixels`, `width_in_pixels`, `height_in_pixels` in the clip's **source** pixels. Optional `style` (`gaussian_blur`, `pixelate`, `solid_fill`), `strength_in_pixels`, `fill_color`, `shape` (`ellipse` or `rectangle`), `margin_in_percent`. Answers at once with a task id (`blur-1`). With `effect_id`, **corrects** that blur instead: the rectangle is where the region really is at that time, and tracking restarts from there. |
| `get_blur_status` | With `task_id`: running (percent, time left), finished (the blur's `effect_id`, frame counts, **ranges to check**), failed (why) or cancelled. With `clip_id`: the clip's tracked blurs and their ranges to check. Without either: everything. |
| `cancel_blur` | Stops a running analysis; nothing is added. |

How Claude uses them:

1. `get_frame` with the `clip_id` at a time where the face is clearly visible; Claude
   measures the face on the picture and converts it to source pixels with the factor
   the answer gives.
2. `blur_region` with that rectangle; `get_blur_status` every few seconds (a minute of
   1080p takes about 10 s).
3. When the analysis ends, **the toolbox adds the tracked blur to the project** as one
   undo step labelled `Claude: Blur a region on clip 4`. It does so at the start of the
   next tool call, and `kadr-mcp` also does it every second between calls, so the file
   is saved even if the conversation stops there, unless a program listens where the
   Kadr app does: the app may have the file open, so the result waits for the next
   call, or for that program to be gone (the address is asked again every 15 seconds,
   `LISTENER_CHECK_INTERVAL`; a file the app changed meanwhile is never saved over:
   the blur then fails with the reason). See
   [When the app is open](#when-the-app-is-open). The answer of the next
   call (other than `get_blur_status`) ends with *"Meanwhile, in the background:
   blur-1 finished…"*.
4. The status lists the **ranges to check**: stretches where the tracker was
   *uncertain* (it probably followed the region; the hidden area was widened) or
   *lost* (hidden, out of the picture; the blur stays where the region was last
   seen), in timeline seconds, each with a `look_at_time_in_seconds`. Frames the
   clip shows that the blur never analysed (shown since by a transition showing the
   clip further past its cut, or by the clip made longer) are listed as *lost*
   too (`kadr_engine::tracked_blur_ranges_to_check`, the same list as the app's).
   A clip's view (`get_clip`, and the answers of the tools that change a clip)
   counts its blur's frames the same way, among those the clip shows:
   `tracked_frame_count` (analysed), `uncertain_frame_count` and `lost_frame_count`
   (`kadr_engine::tracked_blur_frame_counts`). The answers of `add_transition`,
   `add_transitions_at_cuts` and `remove_transitions` say at once which tracked
   blurs the change made show more frames they never analysed, by clip and blur
   with their times on the timeline, and point to `blur_region`'s correction
   (`kadr_engine::FramesNeverAnalysedByBlur`, taken before the change).
   Claude looks at them with `get_frame` (blurs are applied on its pictures). A
   range may lie just
   outside the clip, where the transition of the clip touching it shows it
   underneath, past its cut (its handles): `get_frame` and `blur_region` with that
   clip's id accept those times too.
5. Where the face shows, `blur_region` with the blur's `effect_id`, a time in the range
   and the rectangle there: the analysis runs again from that frame up to the
   neighbouring anchors, and only replaces what it does better (see
   [tracking-and-blur.md](tracking-and-blur.md#correcting-a-tracked-blur)). One undo
   step: `Claude: Correct blur 7 on clip 4`.

Mistakes are refused before anything runs: a rectangle outside the picture or too
small (the sizes are given in the video's pixels), a clip that is not on screen at
that time, a strength out of range, an unknown blur. An analysis that ends after its
project was closed or opened again, or whose clip was removed meanwhile, fails with
the reason and changes nothing. A project renamed or saved under another name
meanwhile keeps the result: the toolbox recognises the project by its opening
(`EditableProject::opening_identity`), not by its file.

The result is also refused when the clip no longer shows what was analysed
(`kadr_engine::ClipFootage`, recorded when the analysis starts): cut or trimmed
meanwhile (`split_clip`, `trim_clip`, `remove_silences`, by Claude or in the app),
more of it shown under a transition, or its video described again. A blur added to the
first piece only would leave the face visible in the others, which were cut before
the blur existed and so hold no copy of it. The reason asks Claude to call
`blur_region` again on the clip and on every piece cut from it. The rule on
transitions is on what shows: the result is refused when the part of the file drawn
for the clip, its handles under the transitions of the clips touching it included
(`timeline_range_showing` in `export/clip_layers.rs`), reaches past the part
analysed. A cut's transition is the start of the clip after it
(`edge_holding_transition`), under which the clip before goes on past its end. So
that happens when the transition at the cut after the clip is added or made longer
(`add_transition` with edge `end` on the clip or `start` on the next one,
`add_transitions_at_cuts`, or the user in the app), when the clip is sped up next
to one (`set_clip_speed`: a handle covers more of the file at a higher speed), when
a clip starting with a transition comes right after it, or one ending with a
transition right before it (`move_clip`, `remove_clip` with `close_gap`), or when
a clip right before or after it, shorter than its two transitions, which are then
drawn shortened in proportion, changes so that its transition at the clip's cut is
drawn longer (its other transition removed or shortened, it made longer, or it cut
into pieces by `split_clip` or `remove_silences`, the piece touching the clip
losing its other transition: `Clip::split_at`). Those frames were not
analysed, and `blur_region`'s description lists these changes for Claude to avoid
while the analysis runs. A change that shows no more of the clip keeps the result:
a transition at its edges removed or shortened, the clip moved away from one, or
the transition at the clip's own start added or changed, which shows the clip
before it. The app's own blur tool makes the same check when its analysis ends
(`ClipFootage::change_since`).

### Steadying a shaky clip

| Tool | What it does |
|---|---|
| `stabilize_clip` | Steadies a video clip (`clip_id`): Kadr measures the camera's motion in the background (classic computer vision, decision record 0053), smooths it over `smoothing_in_seconds` (0.1 to 10, default 0.5) and moves each frame to follow the smooth motion, enlarging the picture just enough to hide the moving edges. Answers at once with a task id (`stabilize-1`). On a clip already stabilised, a new `smoothing_in_seconds` applies **at once**, with no new analysis; `analyse_again` measures the motion again (after the clip, or a transition beside it, was made longer: `covers_whole_clip` is then false), keeping the smoothing the clip has when it ends unless `smoothing_in_seconds` is given. |
| `get_stabilization_status` | With `task_id`: running (percent, time left), finished (`effect_id`, `zoom_in_percent`, largest shift and rotation, frames only partly steadied, whether the analysis covers the whole clip (`covers_whole_clip`, the frames its neighbours' transitions show past its cuts included), **moments not followed** in timeline seconds, including those under the transition of a clip touching it, past its cut, as the app lists them), failed or cancelled. With `clip_id`: that clip's stabilisation. Without either: everything. |
| `cancel_stabilization` | Stops a running analysis; nothing is added. |

The finished analysis is added to the project the same way as a tracked blur (one
undo step, `Claude: Stabilise clip 4`, at the next call or within a second), to the
same opening of the project only (`EditableProject::opening_identity`, recorded
when the analysis starts): a project renamed or saved under another name meanwhile
keeps the result, one closed or opened again fails with the reason. The clip's
footage is checked too (`ClipFootage::change_since`), and each refusal gives its own
reason. A clip cut meanwhile (`split_clip`, `remove_silences`, by Claude or in the
app) gets nothing, since the stabilisation would steady its first piece only and
the others, cut before it existed, would stay shaky; a clip only trimmed
(`trim_clip`) is refused too, as `ClipFootage` cannot tell a trim from a cut. The
reason asks Claude to call `stabilize_clip` again on the clip and on every piece cut
from it, with `analyse_again` when the clip already had a stabilisation (the pieces
keep that one). A clip whose video was described again gets nothing either, as the
motion was measured in other pixels; one moved to an audio track meanwhile is
refused in `stabilize_clip`'s own words. Changed transitions beside the clip keep
the result, even one showing more of it than was analysed, which a blur refuses:
the camera's path is stored by source time and the clip shows the same part of its
file, so the result is the one a transition changed just after the analysis would
give, and frames shown past what was analysed make `covers_whole_clip` false. The
app's own stabilisation makes the same checks. While an analysis runs, a second one
of the same clip is refused, but not one of the clip of the same id in another
project or in the same file opened again. Claude
checks the result with `get_frame` **without** `clip_id`: the timeline's pictures are
steadied, a clip's own source pictures are not (blur rectangles stay in source
pixels). If the picture floats or is enlarged too much, a smaller smoothing; if shake
is left, a larger one. `remove_effect` removes it.

### Sound

| Tool | What it does |
|---|---|
| `detect_silences` | The silent parts of a file (`media_id`, times into the file) or of a clip (`clip_id`, times in the file and on the timeline): quieter than `threshold_in_decibels` (default −40 dBFS) for at least `minimum_silence_in_seconds` (default 0.5). Changes nothing; `remove_silences` cuts them. |
| `remove_silences` | Shortens every silence of a clip (same settings, plus `kept_pause_in_seconds`, default 0.2) to a short pause, in one undoable step (`RemoveClipParts`): the clip becomes pieces end to end (the first keeps the `clip_id`), later clips of its track move earlier, other tracks do not move. Reports the cuts, the pieces and how far later clips moved. Decision record 0051. |

| `set_sound_fades` | `fade_in_seconds` and/or `fade_out_seconds` (0 to 60; only those given change, 0 removes one): the sound rises from silence at the clip's start and falls to silence at its end, multiplying the volume. They stay at the edges when the clip is trimmed; a split gives the fade-in to the first part and the fade-out to the second. Clips with sound only; one undo step. Decision record 0085. |
| `extract_audio` | Detaches a video clip's sound: a sound clip of the same file, range and speed goes on the lowest audio track free at that time (or a new one), with the video's volume and fades; the video's volume becomes 0. Answers `sound_clip_id`, `track_id`, `track_was_added`. `get_clip` calls the new clip `audio` (a video on an audio track plays only its sound, and takes no transition or picture effect). Refused for a clip on an audio track, without sound or picture, or silent everywhere (extracted already). One undo step. Decision record 0087. |
| `set_all_tracks_muted` | `muted` true or false for every track that plays sound (audio tracks, and video tracks holding a video with sound), in one undo step; a call that changes nothing says so. One track: `set_track`. |
| `measure_loudness` | Integrated loudness in LUFS (EBU R128) of `clip_ids`, or of every clip with sound when left out, as heard: with each clip's volume and fades, not its track's mute. Silent clips (or shorter than 0.4 s) are `silent`. Changes nothing. |
| `normalize_loudness` | Measures, then multiplies each clip's volume (its whole curve, keeping its shape) so it sounds as loud as `target_lufs` (−40 to −5, default −14), in one undo step. Each clip is brought to the target on its own. The volume stops at 4: a clip still too quiet is reported (`limited_by_maximum_volume`). Answers each clip's loudness before and after and the factor. Decision record 0086. |
| `set_sound_effects` | A clip's sound effects, in one undo step: `voice_preset` (`deeper`, `higher`, `robot`, `telephone`, `radio`) replaces them all with a ready-made voice, applied first; `equalizer` (`low_cut_hz`, `low_gain_db`, `low_frequency_hz`, `mid_gain_db`, `mid_frequency_hz`, `high_gain_db`, `high_frequency_hz`, `high_cut_hz`; gains ±24 dB, a cut of 0 removes it), `echo` (`delay_seconds` 0.001 to 2, `feedback` 0 to 0.9, `volume` 0 to 1), `reverb` (`room_size`, `damping`, `mix`, 0 to 1) and `pitch_shift` (`semitones`, ±12, keeping the length) change only the fields given (defaults for a new effect); `"enabled": false` turns one off without losing its settings; `remove` deletes some (`"all"`). One of each per clip, applied in the order pitch shift, equaliser, echo, reverb. `get_clip` lists them. Decision record 0110. |
| `detect_beats` | Finds the beats of a clip's sound (onset detection, no AI) and keeps them on the clip as beat markers, in its file's time: they stay on the same notes when the clip is moved, trimmed, split, sped up, played backwards or along a speed curve. Answers the tempo (as played, the clip's speed included; none without a steady tempo or along a speed curve) and the beats as `get_beats` does. Analysing again replaces them; one undo step. Decision record 0112. |
| `get_beats` | The beat markers as timeline times, for one clip or every clip with some: `timeline_seconds`, `source_seconds` and `strength` (0 to 1, the clip's strongest is 1), `from_seconds` / `to_seconds` to keep a part, `min_strength` for the marked beats only. At most 400 per answer (`more_from_seconds`). Changes nothing. Cut on them with `split_clip`. |
| `remove_beats` | Forgets a clip's beat markers (one undo step). |

The silence loudness is the RMS level of 10 ms windows, computed by
`kadr_vision::silence_detection` on the sound decoded piece by piece at 16 kHz by
`kadr_engine::silence_analysis`. The integrated loudness of `measure_loudness` is
ITU-R BS.1770-4 (K-weighting, 400 ms blocks, absolute and relative gates), computed
in Rust by `kadr_engine::loudness` on the sound decoded at 48 kHz, so it works
without FFmpeg (Android); a clip with sound effects or a pitch that follows its
speed is measured as it is heard, effects included.

Sound effects and speeds that let the pitch follow are computed in Rust
(`kadr_media::sound_processing`) in the clip sound recipe the export, the
preview and Android share (`kadr_engine`'s `clip_sound.rs`). Beats come from
`kadr_vision::beat_detection` (spectral flux, a tempo from its autocorrelation,
beats by dynamic programming) on the clip's sound decoded at 16 kHz by
`kadr_engine::beat_analysis`.

### Export

| Tool | What it does |
|---|---|
| `get_export_formats` | What `export` can write on this computer (phase 8n, decision 0100): `video` (H.264 and HEVC, each `available` with its working `encoders`, hardware first, or an `unavailable_reason`), `quality_levels`, the custom bit rate's bounds (0.1–200 Mb/s), the `gif` limits (sizes 240/320/480, 64–480; 10/15/20/25 fps, up to 50; 60 s at most), `sound` (m4a, wav, mp3, each `available` or why not) and `picture` (png, jpeg). Its first sentence lists what is not available. |
| `export` | In the background; answers with a task id. **`format`**, or the extension of `output_path` (`.mp4` added when there is none): `mp4` (video, default), `gif` (animated, no sound), `m4a`, `wav`, `mp3` (the sound alone), `png`, `jpeg` (the picture at `time_in_seconds`, default 0). MP4: `video_codec` `h264` (default) or `hevc` (refused with the reason where nothing writes it); `quality` `recommended` (default), `smaller`, `higher` or `draft` (the old `balanced` and `fast` still work), or `bit_rate_in_megabits_per_second`; `copy_unchanged_parts` (default false) copies the parts of the videos nothing changes instead of encoding them again (decision 0160): quicker, a file as heavy as the videos, in their compression format whatever `video_codec` says. GIF: `gif_size` (its shorter side), `frames_per_second`, and `start_time_in_seconds` / `end_time_in_seconds` (the whole timeline when left out). Settings of another format are refused, naming what applies (*"video_codec (only for mp4) does not apply to a gif export: leave it out"*). MP4, PNG, JPEG: `preset`: `project` (default, the project's size); `480p`, `720p`, `1080p`, `1440p` or `4k` (phase 8j: the project's shape, its shorter side at that many pixels, the other in proportion rounded to an even number, so 854×480 for a 16:9 project and 720×1280 at `720p` for a vertical one; refused when the longer side would pass 8192); `tiktok_reels_shorts` (1080×1920), `youtube_1080p`, `youtube_4k`, `custom` (`width_in_pixels`, `height_in_pixels`). `overwrite`. A timeline with no audible sound is refused for a sound export, a time after the end for a picture. |
| `get_export_status` | Running (percent, estimated time left), finished (path, `duration_in_seconds`, `video_codec` as written, `encoder`, renderer, `copied_percent` when parts were copied, warnings), failed (reason) or cancelled; without `task_id`, every export. |
| `cancel_export` | Stops an export; its file is not created. |

A preset of the **same shape** as the project but another size scales the whole
project for the export (positions and text sizes, which are in canvas pixels; video
scales are relative to the canvas, blur regions are in source pixels, crops are
fractions). A preset of **another shape** is refused with the way forward: change
the project with `set_project_settings`, check the framing with `get_frame`, then
export. Changing the shape silently would export something Claude never looked at.
A size has the project's shape when it matches it to the pixel (decision 0080):
854×480 is accepted for a 1920×1080 project, 856×480 is not.

## Examples of conversations

> **User:** In my Videos folder there is an interview. Make a 30-second vertical
> clip of the best part with a title, and export it for TikTok.
>
> **Claude:** `get_project_info` → `create_project` (vertical_1080x1920) →
> `find_media_files` (name_contains "interview") → `import_media` →
> `get_contact_sheet` → `add_clip` (source range) → `set_transform` (fill_canvas)
> → `add_text` → `get_frame` to check → `export` (tiktok_reels_shorts) →
> `get_export_status` until finished.

> **User:** Cut the part from 1:12 to 1:20 and fade out the end.
>
> **Claude:** `get_timeline` → `split_clip` at 72 → `split_clip` at 80 →
> `remove_clip` (close_gap) → `add_transition` (edge "end", fade) on the last clip,
> plus `set_sound_fades` (fade_out_seconds) on it to fade the sound.

> **User:** Keep the speech of the first shot under the next two, fade the music in,
> and make everything as loud as YouTube wants.
>
> **Claude:** `get_timeline` → `extract_audio` (the first shot) → `trim_clip` (the
> sound clip's end, later) → `set_sound_fades` (music, fade_in_seconds 2) →
> `normalize_loudness` (target_lufs −14) → `set_clip_volume` (music, lower, so it
> sits under the speech) → `measure_loudness` to report.

> **User:** Cut the video to the beat of the music, and make my voice sound like
> it's on the phone in the intro.
>
> **Claude:** `get_timeline` → `detect_beats` (the music clip) → `get_beats`
> (min_strength 0.8, the strong beats) → `split_clip` at the beats → `remove_clip`
> of the parts to drop → `set_sound_effects` (the intro, voice_preset "telephone").

> **User:** Put a short dissolve between all the shots.
>
> **Claude:** `add_transitions_at_cuts` (fade, 0.4 s) → reads which cuts hold a
> frame → `get_frame` inside one transition to check.

> **User:** Cut the silences of the interview.
>
> **Claude:** `remove_silences` (clip_id) → `get_contact_sheet` around a few cuts to
> check that no word was clipped.

> **User:** Blur the face of the person on the left in the interview, then export
> for TikTok.
>
> **Claude:** `get_timeline` → `get_frame` (clip_id, a time where the face is
> visible) → `blur_region` (the rectangle in source pixels) → `get_blur_status`
> until finished → `get_frame` in each range to check → `blur_region` with
> `effect_id` where the face shows → `set_project_settings` (vertical_1080x1920) →
> `set_transform` (fill_canvas, centre on the people) → `get_frame` to check →
> `export` (tiktok_reels_shorts) → `get_export_status` until finished.

> **User:** Give the interview the teal and orange look from my LUTs folder, not too
> strong.
>
> **Claude:** `find_media_files` (kind "color_lut", name_contains "teal") →
> `get_timeline` → `add_color_lut` (clip_id, lut_file_path, strength 0.7) →
> `get_frame` **without** clip_id to see the graded picture.

> **User:** Here are the subtitles of the interview (interview.srt): fix the typos,
> put them in a box, and give me the corrected file.
>
> **Claude:** `import_subtitles` → `list_subtitles` → `edit_subtitles` (every fix in one
> call) → `set_subtitle_style` (`backdrop` `box`) → `get_frame` at a cue's time →
> `export_subtitles` → `export` for the video with the subtitles burned in.

> **User:** Undo that last change.
>
> **Claude:** `undo` — the whole previous call is reverted.

More requests to try are in the README.

## Testing

`crates/kadr-mcp/tests/` drive the server **through an MCP client** (`rmcp`'s
client over an in-memory pipe), as Claude Desktop would:

- `tool_list.rs`: identity, instructions, every required tool with a schema,
  annotations and described parameters (units in seconds);
- `tracks_and_titles.rs`: a track muted and hidden in one undo step, a repeated
  call adding none, sound refused on a subtitle track and picture on an audio
  track; a title's animations from `add_text` and `edit_text` (a new style keeping
  the duration, `none`, undo), wrong ones refused with nothing changed, and
  `add_transition` on a text refused;
- `editing_session.rs`: a whole edit, one undo step per call, the project file
  following every change, errors listing valid ids;
- `pictures.rs`: `get_frame` in its three modes (scaled to 1024 pixels with the
  original size stated) and contact sheets;
- `silences.rs`: silences of a file and of a clip, one cut out by hand, then all of
  them removed with `remove_silences` and undone;
- `file_safety.rs`: allowed folders, `..`, relative paths, no overwrite without
  `overwrite`, no deletion, a project changed by another program;
- `export_task.rs`: export in the background, status until finished, scaled
  export, cancellation; `get_export_formats`; a GIF of a range, the sound alone
  and a PNG at a preset, each checked on disk; settings of another format refused;
- `app_relay.rs`: a fake app on its own pipe (and with its own key file) takes the
  calls, then disappears: the next call says so and reopens the project from its
  file; a program on the pipe that does not know the key (or listens while there is
  no key file) gets no call, and a pipe that cannot be opened leaves the calls on
  the file; each request names the project of the previous calls; a blur started on
  the file is not written to it once the app has it open, and the app's first answer
  says it was stopped;
- `blur.rs`: a blur on a synthetic scene with an obstacle (known true position):
  the analysis, the range to check, a correction with another style, undo, mistakes
  refused before anything runs, cancellation;
- `subtitles.rs`: an `.srt` file with a byte-order mark, Windows line endings, a dot
  before the milliseconds and a numbering gap imported, listed, seen on a frame,
  fixed in one call (a typo, a timing, a split, a new cue) and one undo step, restyled
  (a box at the top, seen on a frame), exported (no overwrite without `overwrite`),
  undone; a broken file, a file that is not `.srt` and an overlapping cue refused
  with nothing changed (an overlap cancels the whole call);
- `color_luts.rs`: LUT files found only when asked for, applied, seen on the
  timeline, changed, a second one refused, removed and undone; wrong files refused
  before the project changes (outside the folders, relative, not `.cube`, a broken
  line, a strength above 1, another effect's id); a LUT path pointed outside the
  folders by another program refused by `get_frame` and `export`, and a missing one
  drawn without its look; one of Kadr's own looks used wherever its file is;
- `stdio_binary.rs`: the real `kadr-mcp` program as a child process — the test
  fails if anything but the protocol reaches stdout.

To try the server by hand without Claude, the official
[MCP Inspector](https://github.com/modelcontextprotocol/inspector) works:
`npx @modelcontextprotocol/inspector target\release\kadr-mcp.exe --allowed-folder C:\Users\you\Videos`.

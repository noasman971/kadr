# Subtitles

How subtitles are imported from `.srt` files or made from the speech, edited, drawn
into the video and written back. Code:

- `kadr-core`: `subtitle.rs` (cues, style, `<i>`/`<b>` markup), `srt.rs` (the file
  format), `commands/subtitle_commands.rs`;
- `kadr-render`: `subtitles.rs` (drawing a cue);
- `kadr-engine`: `subtitle_files.rs` (files on disk, an import as one undo step) and
  `export/frame_composer.rs`;
- `kadr-speech`: speech recognition with whisper.cpp and the model files;
- `kadr-engine`: `automatic_subtitles.rs` (the timeline's speech turned into cues);
- `kadr-tools`: `tools/subtitle_tools.rs` and `tools/speech_tools.rs` (Claude);
- the desktop app: `editing/subtitles.rs`, `speech_jobs.rs`,
  `SubtitleInspector.svelte` and `AutomaticSubtitlesDialog.svelte`;
- `kadr-cli`: `subtitles.rs` and `transcription.rs`.

Why it works this way: [decision record 0056](decisions/0056-subtitle-tracks-following-the-timeline.md)
for subtitle tracks, [0057](decisions/0057-automatic-subtitles-with-local-whisper.md)
for automatic subtitles. Subtitles come from an `.srt` file, from the speech
(recognised on the computer), or are typed.

## Subtitle tracks and cues

A **subtitle track** holds **cues**: words shown from a moment of the timeline for
some time. It holds nothing else, and cues go nowhere else.

- Cues never overlap on a track (like any clips). Two people talking at once need two
  subtitle tracks, one at the top for example.
- Every cue of a track looks the same: the track has **one style**. Restyling 400 cues
  is one change.
- A cue has no position, size, opacity, effect or transition of its own: the rules
  refuse them and point to the track's style.
- Subtitle tracks are drawn where they are in the stack, like video tracks. A new
  one goes on top, so subtitles cover the videos and titles below.

### The words

A cue's text keeps the light markup of `.srt` files:

| Written | Shown |
|---|---|
| a line break | a new line |
| `<i>words</i>` | italic (Inter has no italic face: the letters are slanted) |
| `<b>words</b>` | bold (black when the whole style is bold) |

Only these four tags are tags, in any case. Anything else is shown as it is written:
`1 < 2` stays `1 < 2`. An unclosed `<i>` runs to the end of the cue.

### The style

| Setting | Default |
|---|---|
| Font | Inter (bundled; any installed font works) |
| Size | 1/18 of the canvas's shorter side: 60 px in 1080p, landscape or vertical |
| Bold | On for vertical canvases, off otherwise |
| Letters' colour | White |
| Behind the letters | A black **outline** (8 % of the font size), a **box** behind each line (black, 70 % opaque by default), or nothing |
| Position | Bottom (or top) |
| Margin | From that edge of the canvas to the nearest line: **25 % of the height on vertical canvases**, which keeps subtitles clear of the captions and buttons TikTok, Reels and Shorts draw over the bottom fifth; 8 % on landscape and square ones (inside television's title-safe area) |
| Widest line | 80 % of the canvas width; longer lines wrap between words. Lines are centred |
| Italic, case, letter spacing | Off, as typed, none: the whole track in italics, UPPERCASE (or lowercase, Title Case) shown without changing the words, extra space between letters (phase 8l) |
| Shadow, glow | None: the same effects as titles' (decision record 0090), drawn under the outline or over the box |

The margin is measured to the lines' full height, so a cue with descenders
("jumping") sits exactly where one without ("ABC") does.

When the canvas changes (an export size of the same shape, or a new format in the app),
the style follows: size, outline and margin keep their proportion to the new canvas's
defaults, and the letter spacing, shadow and glow follow the font size. A landscape project turned vertical moves its subtitles up, clear of the
apps' buttons.

## Time: subtitles follow the timeline

A cue at 12 s shows at 12 s of the edit, like the times of an `.srt` file.

| Edit | Subtitles |
|---|---|
| Split, trim or move a video | Do not move |
| Remove silences (or other parts of a clip, closing the gaps) | Lose the same moments: a cue inside a removed part disappears, a cue overlapping one gets shorter, later cues move earlier. The words stay under the voice |
| Claude's `remove_clip` with `close_gap` | The same, for the removed clip's time |
| Remove a clip without closing the gap | Do not move |

So the usual order is free: import the `.srt` of the interview, then remove its
silences; or remove the silences first and import subtitles made for the shorter
video. A video moved by hand leaves its subtitles behind: move the cues too.

## Editing cues

| Change | Command | In the app | Claude |
|---|---|---|---|
| Words | `SetSubtitleCueText` | Inspector's text field | `edit_subtitles`, action `edit` |
| Start and end | `SetSubtitleCueTiming` | Inspector's *Start* / *End*, or drag and trim on the timeline | `edit` |
| Add | `AddSubtitleCues` | *Add a subtitle at the playhead* (2 s, less if the next cue comes sooner) | `add` |
| Split | `SplitClip` | S, or *Split at the playhead* | `split` |
| Merge with the next | `MergeSubtitleCues` | *Merge with the next* | `merge` |
| Delete | `RemoveClip` | Delete | `remove` |
| Style | `SetSubtitleStyle` | Inspector's *Style of the track* | `set_subtitle_style` |

Splitting a cue shares its words: the cut falls at the space or line break nearest
to the cut's share of the cue's letters, and tags open at the cut are closed and
opened again. A single word cannot be cut: both parts keep it. Merging joins the
words with a space, from the first cue's start to the second's end.

Every change is one undo step. Claude's `edit_subtitles` takes a list of changes and
applies them as **one** step: fixing ten typos is one undo.

## `.srt` files

### Reading

`kadr_core::srt::parse_srt` is forgiving where files in the wild differ:

- a byte-order mark; Windows (`\r\n`), Unix or old Mac (`\r`) line endings;
- `,` or `.` before the milliseconds, one to three digits of them (`01,5` is 1.5 s),
  hours left out (`01:02,500`), position coordinates after the times (ignored);
- missing numbers, numbers with gaps or out of order (numbers are ignored);
- blank lines inside a cue's text (the text goes on until the next number or timing
  line);
- arrows in a cue's text (`Paris --> Lyon`, `10:30 -> late`): after a cue, a line
  that looks like a timing line but cannot be read is text, unless it starts with a
  time (`00:00:01,000 -> 00:00:02,000` is a timing line written wrong, and reported);
- cues out of order (sorted), overlapping cues (the earlier one ends when the next
  starts), cues starting together (combined, one under the other);
- empty cues and cues lasting no time (left out);
- `<u>`, `<s>`, `<font …>` and `{\an8}` codes (removed: the style sets the look).

Every change is listed in warnings, shown by the app and Claude's answer.

It is precise where a file cannot be read. Errors give the line, never quote it:

```text
line 6: this timing line cannot be read: the two times must be separated by "-->", as in 00:00:01,000 --> 00:00:03,500
line 2: this subtitle ends (00:00:02,000) before it starts (00:00:05,000)
line 1: expected a subtitle number or a timing line such as 00:00:01,000 --> 00:00:03,500, but found text
```

Files are decoded by `decode_subtitle_file_bytes`:

- UTF-8 with or without a byte-order mark;
- UTF-16 with one;
- otherwise Windows-1252, the usual encoding of older French, Spanish or German
  files, with a warning.

`kadr_engine::subtitle_files::read_subtitle_file` refuses files over 16 MB.

### Writing

`write_srt` numbers cues from 1, writes `HH:MM:SS,mmm` (rounded to the millisecond,
never less than one millisecond long), Windows line endings, UTF-8 without a mark.
Files are written atomically (a temporary file renamed over the target).

Times are exact: a file imported then exported gives the same milliseconds back.

Kadr reads back every file it writes, with the same words. A text line it would take
for a timing line (`00:00:05,000 --> 00:00:06,000` typed as a subtitle), or a number
just before an arrow line, is written after an empty `<b></b>`: players show nothing
for it, and reading removes it.

## Automatic subtitles

Decision record 0057. The speech of the timeline is recognised **on the computer**
by [whisper.cpp](https://github.com/ggml-org/whisper.cpp) (through the `whisper-rs`
binding) and becomes cues. Nothing is sent anywhere; the only network access of
this feature is downloading a model once, after the user agreed.

### Models

| Name | File | Size | For |
|---|---|---|---|
| `fast` | `ggml-base-q5_1.bin` | 60 MB | a quick draft |
| `balanced` (default) | `ggml-small-q5_1.bin` | 190 MB | most videos |
| `accurate` | `ggml-large-v3-turbo-q5_0.bin` | 574 MB | difficult sound, rarer languages |

- All are multilingual, from `huggingface.co/ggerganov/whisper.cpp`, and never
  shipped with Kadr.
- `SpeechModelStore` downloads a model to `<file>.part`, checks its size and
  SHA-256 (written in `models.rs`), then renames it into place.
- A download stopped (*Stop*, the project closed or replaced, Claude's calls gone
  to the app) or cut by the network keeps its `.part` file: the model is the same
  for every project. The next download of that model hashes what was kept and asks
  for the rest with an HTTP `Range` request; a server that ignores it sends the
  whole file, received again from the start. A `.part` file longer than the model,
  or whose checksum is wrong once whole, is deleted. So is one that no download
  will continue (`remove_leftover_downloads`, run whenever a transcription looks
  for its model, of any model): its model is in place (put there by another Kadr
  program, or copied by hand), or nothing wrote to it for 30 days (the user
  stopped it and chose another model). A `.part` file a running download holds
  is never deleted.
- One download of a model at a time writes its `.part` file: it holds a lock on
  `<file>.lock` (released by the system if Kadr is killed; the file stays). The app
  may download a model for its dialog and for Claude, and `kadr-mcp` in another
  process: a download that finds the lock taken waits five seconds, then fails
  with "already being downloaded" (`speechModelBeingDownloaded` in the app). A
  stopped download lets go at once while it waits for the server's answer (the
  request runs on a thread of its own, asked every 0.1 s whether it is still
  wanted; connecting may take 30 s, the answer 60 s more), and once its next piece
  arrives while it receives the file: *Stop* then *Download and start* again works
  on a slow connection. `.part` files of earlier builds
  (`<file>.<process>-<counter>.part`, one per download) are deleted once nothing
  wrote to them for ten minutes.
- Models are kept in:
  - `%LOCALAPPDATA%\Kadr\speech-models` on Windows;
  - `~/Library/Application Support/Kadr/speech-models` on macOS;
  - `$XDG_DATA_HOME/kadr/speech-models` (or `~/.local/share/kadr/speech-models`)
    elsewhere.

  `KADR_SPEECH_MODELS_FOLDER` overrides the folder.

### From speech to cues

`kadr_engine::automatic_subtitles::transcribe_timeline`:

1. Loads the model (whisper.cpp on the processor, up to 8 threads).
2. Mixes the timeline's sound over the range (the whole timeline by default) at
   16 kHz mono, with the same mixer as playback: volumes, mutes and speed changes
   count, and the times found are timeline times. The range is mixed in 30 s
   pieces; each clip is decoded once, kept while the pieces cross it and forgotten
   after its end (`TimelineSoundMixer::without_cache_limit`), so long clips heard
   together are not decoded again for every piece.
3. Stops there with no cue when the range is silent (quieter than −45 dB over every
   100 ms), because recognition invents words on silence.
4. Recognises the speech in the language given, or detects it. whisper.cpp ends a
   segment at a word boundary once it reaches the longest cue: 84 characters on a
   landscape canvas, 42 on a vertical one (about two lines).
5. Turns segments into cues: sound descriptions (`[Music]`, `(applause)`, `♪`) are
   removed, cues are put in order without overlaps, made at least half a second
   long when there is room, and kept inside the range.

`add_transcript_to_project` then adds the cues in **one undo step**, either:

- on a new subtitle track named *Transcription (fr)*, in the canvas's default
  style;
- or in place of an existing track's cues over the transcribed range
  (`ReplaceSubtitleCues`), so transcribing again replaces the earlier attempt
  instead of piling up.

Every step reports its progress and can be stopped; a stopped transcription changes
nothing.

### The timeline may change meanwhile

A transcription works on a copy of the project, while the user or Claude may keep
editing, and its cues are timeline times. Interfaces keep the `SoundLayout` of the
copy (every clip heard: its place, its file, the part of it it plays and its
speed, on tracks that are not muted) and add the cues only if the project's is
still the same. Otherwise nothing is added and the user or Claude is told to
transcribe again (`TimelineChangedWhileTranscribing`): after a ripple delete of the
first 20 s, every cue would be 20 s late. The file counts as well as the ids, which
undo gives back: another take put in the same place after an undo gets the same
media and clip ids. Volumes, pictures, titles and subtitles do not count, except the
track whose cues the transcription replaces: it must still be there when the cues
are added (or adding them fails), and its cues over the range edited meanwhile are
replaced with the others.

The cues also go only to the opening of the project that was transcribed,
recorded when it starts (`EditableProject::opening_identity` for Claude's
`transcribe_speech`, the view's `openingIdentity` in the app): a project renamed or
saved under another name meanwhile keeps them, one closed or opened again does not,
even when its sound is laid out the same (its track ids are another project's).
The app also stops its transcription when the project is closed or replaced.

### Where to use it

- **The app:** *Automatic* under *Subtitles* in the Text tab. Choose the language, the
  accuracy and where the cues go. A missing model is named with its size and source
  on the start button (*Download (190 MB) and start*): nothing is downloaded before
  that click.
- **Claude:** `transcribe_speech` (see below).
- **Command line:** `kadr-cli transcribe` (see below).

### Tests

The recognition tests (`kadr-speech/tests/recognition_with_a_model.rs`,
`kadr-engine/tests/automatic_subtitles.rs`) need a model:

- `KADR_SPEECH_TEST_MODEL` names one; otherwise they use `ggml-tiny-q5_1.bin` (31 MB)
  in the model folder.
- Without a model they are skipped; `KADR_REQUIRE_SPEECH_MODEL=1` turns the skip into
  a failure. CI downloads and caches the tiny model, checking its SHA-256.
- CI builds whisper.cpp with `GGML_NATIVE=OFF`, for any processor rather than the
  runner's: its build cache moves between runners, and a native build crashed one
  with an illegal instruction. The variable is part of the cache key.

The spoken clip is `tests/fixtures/speech/jfk.ogg`: 11 s of John F. Kennedy's 1961
inaugural address, public domain. The test checks:

- the language is detected (`en`);
- the words *ask not what your country can do for you* are found;
- the cues start where the clip is on the timeline, two seconds in.

## How cues are drawn

1. For each subtitle track, the frame composer finds the cue under the playhead.
2. `TextRasterizer::rasterize_subtitle` lays it out with `cosmic-text`: wrapped at the
   widest line, centred, italic and bold runs from the markup.
3. The backdrop is drawn behind the letters:
   - **outline**: an exact Euclidean distance transform of the letters' ink, giving
     an anti-aliased disc of the outline's width around every pixel of ink;
   - **box**: a rectangle behind each line, the lines' boxes touching;
   - then the **shadow** and **glow**, from the letters with their outline, as for
     titles ([rendering.md](rendering.md), "Title styling").
4. The picture is placed on whole pixels, centred, at the margin.
5. Both renderers only copy it. The GPU and the CPU show the same subtitles
   (`gpu_matches_cpu`, `subtitles_export`).

Only the pictures of the cues on screen are kept, so a film with a thousand cues does
not keep a thousand pictures. Exports, the app's preview and Claude's `get_frame` all
go through the same composer.

## Claude

Tools, in [mcp-server.md](mcp-server.md#subtitles):

- `import_subtitles`;
- `list_subtitles`;
- `edit_subtitles`;
- `set_subtitle_style`;
- `export_subtitles`;
- `transcribe_speech`, `get_transcription_status`, `cancel_transcription`.

> **User:** Add the subtitles in my Videos folder to the interview, fix the typos, put
> them in a box, and give me the corrected file.
>
> **Claude:** `find_media_files` (`kind` `subtitles`) → `import_subtitles` → `list_subtitles` → `edit_subtitles` (all the fixes in
> one call) → `set_subtitle_style` (`backdrop` `box`) → `get_frame` at a cue's time to
> check → `export_subtitles` → `export` for the video with the subtitles burned in.

> **User:** Subtitle my interview in French.
>
> **Claude:** `transcribe_speech` (`language` `fr`) → the `balanced` model is not
> downloaded: Claude asks *"Kadr needs to download its speech model once (190 MB, from
> huggingface.co). OK?"* → on yes, `transcribe_speech` with `allow_model_download`
> → `get_transcription_status` until it is done → `list_subtitles` to read the cues
> and fix names → `edit_subtitles`.

## Command line

```powershell
.\target\release\kadr-cli import-subtitles edit.kadr interview.srt --backdrop box
```

```powershell
.\target\release\kadr-cli render edit.kadr edit.mp4
```

```powershell
.\target\release\kadr-cli export-subtitles edit.kadr interview.corrected.srt
```

```powershell
.\target\release\kadr-cli transcribe edit.kadr --language fr --download-model
```

`import-subtitles` changes the project file in place; options:

- `--offset <seconds>` moves every cue later;
- `--backdrop outline|box|none`;
- `--position bottom|top`.

`export-subtitles` takes `--track <id>` when the project has several subtitle tracks.

`transcribe` adds a subtitle track made from the speech and changes the project file
in place:

- `--language <code>` (`fr`, `en`…), detected otherwise;
- `--model fast|balanced|accurate`;
- `--download-model` agrees to download the model if it is missing (its size and
  source are printed).

Progress goes to the error stream.

## Known limits

- One cue at a time per track (overlapping cues of a file are shortened).
- Not kept from files:
  - per-cue positions (`{\an8}`);
  - colours and fonts written in the file;
  - karaoke timing.
- WebVTT, `.ass` and `.ssa` are not read.
- Cues do not follow a video moved by hand.
- Subtitles are always burned in: an MP4 subtitle stream (soft subtitles) is not
  written. For platforms that show subtitles themselves, export the `.srt` file.
- Automatic subtitles:
  - recognition runs on the processor only: a minute of speech takes roughly 10 to
    20 s with `balanced` on a recent laptop;
  - per-word times are not kept, so there is no word-by-word highlighting;
  - two people speaking at once come out as one cue;
  - names and rare words need checking.

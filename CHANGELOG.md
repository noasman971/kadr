# Changelog

All notable changes to Kadr are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
project uses [Semantic Versioning](https://semver.org/). Each validated phase is tagged
(`v0.1.0` for phase 0, `v0.2.0` for phase 1, and so on).

## [Unreleased]

### Added (the sound of a YouTube video)

- On the computer, paste the link of a YouTube video in the *Sounds* tab, or press Ctrl+V
  anywhere in the editor: one button adds its sound at the playhead, as an MP3 file beside
  the project. For your own videos and free music: YouTube forbids downloading anything
  else (decision record 0161).
- The first time, Kadr asks before it downloads yt-dlp and QuickJS from github.com, the free
  programs that read these links. When YouTube changes and a video is no longer read, a
  button updates yt-dlp.
- On the phone, the same link in the field of *Music* (decision record 0162). Kadr reads it
  by itself, with the free library NewPipeExtractor: nothing more to download.

### Added (exports that copy what is not edited)

- *Copy what is not edited*, in the export window on the computer and in the export panel
  on the phone: the parts of the videos that nothing changes are copied into the file
  instead of being encoded again. The export is quicker and those parts lose nothing,
  but the file is as heavy as the videos. Before the export, a line says how much will be
  copied, or why nothing can be. Off until it is turned on (decision record 0160).
- The same for Claude (`copy_unchanged_parts` of the `export` tool) and on the command
  line (`kadr-cli render --copy-unchanged`).

### Changed (exports)

- Each keyframe of an exported video now stands alone: players jump to it more surely, and
  a later edit of the file can copy its parts.

### Changed (videos read faster)

- The sound of a video is read many times faster, for playback and waveforms (decision
  record 0078).
- Stepping back frame by frame in the preview no longer decodes from the last keyframe at
  each step.
- Dragging the playhead shows a picture sooner in a video without its proxy, and moving
  forwards is quicker with one.
- Proxies are decoded, made smaller and encoded at the same time; the files are the same.
- Until its proxy is ready, a video larger than Full HD is previewed at the proxy's size.
  With proxies turned off, it is shown with all its pixels.

### Fixed (old and unusual videos)

- Exporting or playing a clip cut in an MPEG-PS video (`.mpg`, `.vob`) with sound failed
  with "Invalid data found". A damaged piece of sound no longer stops an export either:
  silence stands for it.
- Jumping to the moment just before a keyframe showed the keyframe instead of the frame
  before it.
- Jumps in MPEG-TS files could show a later frame.
- AVI and MPEG-PS files whose frames are stored out of order stayed on their last picture
  once read to the end, and an export skipped the frames just before it.

### Changed (faster exports)

- Exports are faster, with the same pictures and sound: frames are prepared, drawn and
  compressed at the same time, and the clips' sounds are made ahead (decision record
  0075).
- Edits cut into many pieces of one video export much faster: the video is no longer
  opened again at each cut.
- Blurring a region takes about a third of the time, in the preview and in exports, with
  the same picture.
- Exports and still pictures start sooner: the graphics card is found faster, and shared
  with the preview when it is open.
- Cancelling an export, or stopping a loudness measure, no longer waits for a long sound
  to be decoded to its end.

### Fixed (exports)

- In edits of MPEG-TS and MPEG-PS videos (`.ts`, `.mpg`), fewer cuts show a wrong or
  frozen picture.
- On some NVIDIA drivers, a program could crash when a renderer opened as another one
  closed.

### Added (ready-made looks)

- Twelve ready-made looks (Soft film, Warm evening, Cold morning, Faded, Clear, Deep,
  Night, Golden skin, Forest, Vivid, Black and white, Strong black and white), shown on
  the clip's own picture and with a strength, on the computer (*Color*) and on the phone
  (*Look*). Kadr computes them: nothing to download (decision record 0158).
- *On every clip* gives a clip's colours, look or background to the other clips of its
  track in one undo step; on the phone, to the clips of the main video, with an *Undo* in
  the notice.

### Changed (looks)

- Resetting a clip's colours no longer removes its look, which has its own *None*.

### Changed (the phone waits less)

- Play starts sooner after a pause: the phone's sound output stays awake for 15 seconds
  instead of stopping at once. It still rests as soon as the app is hidden or the project
  closed (decision record 0127).
- The phone's timeline is drawn faster on long projects: with 300 clips and 800
  subtitles, one movement takes about 0.5 ms instead of 12 ms (measured in a browser on
  the computer).
- Pictures are handed to the phone's video encoder in whole rows, about 7 times quicker
  for that step. No gain was seen yet on a whole export.
- The phone's log has one line per export and per proxy, with the time spent drawing,
  encoding and mixing.

### Changed (faster stabilisation and face tracking)

- Stabilising a clip is faster: about 3 to 7 times on ordinary 1080p videos, 1.1 to 1.3
  times on 4K and very heavy ones, measured on a busy computer. The result is the same to
  the bit (decision record 0079).
- Following a face to blur it is up to 1.8 times faster, most of all when the face is
  selected late in the clip or often gets lost.
- The preview keeps its share of the processor while a clip is stabilised or a face is
  followed.
- The progress of a blur's analysis moves while frames are read, and reaches 100 % only
  when the analysis is done.

### Added (placing with the mouse on the computer's preview)

- On the computer, titles, overlays and videos are placed with the mouse on the preview:
  click to choose, drag to move, a corner to resize, a round handle to turn, with guides,
  arrow keys, and one undo step per gesture. The picture follows the mouse (decision
  record 0159).
- A double-click on a title in the preview opens its words.

### Fixed (the computer's preview and long dialogs)

- The preview could stop following the playhead or an edit when a change came while a
  picture was still being drawn.
- At a large interface size, long dialogs went past the window and hid their title and
  close button.

### Added (transitions and texts as moving tiles, on the computer)

- The library has a *Transitions* tab. Every transition plays on the two pictures of your
  cut; a click sets it and shows it on the preview, and *At every cut* gives it to the
  whole track.
- The *Text* tab shows every text template and effect as a moving tile. A click adds a
  text in that look, or changes the selected title and keeps its words.
- The library's tabs have their icon above their name, and the subtitles' three buttons
  stand in one row, so that everything fits in a narrow window.

### Added (music and sounds on the phone)

- On the phone, *Music* and the empty sound lane open *Music and sounds*: a sound of the
  phone as before, or music and sound effects found on the internet by a genre, a mood or
  a noise. A tap on a line plays it, the plus adds it at the playhead, and music ends with
  the video.
- A sound downloads while editing goes on: its ring stops it, and a download that was cut
  can be continued. The export's sheet says when a sound on its way will be left out.
- *End with the video*, among a selected sound's tools on the phone, cuts it where the
  video ends.
- Once an export is finished on the phone, its sheet gives the credits its sounds owe,
  ready to copy.

### Changed (the speaker of the phone's timeline)

- The speaker on the phone's timeline silences the videos and leaves the music playing;
  it used to mute every sound. In a project where another sound was muted that way, the
  first tap turns every sound back on.
- A found sound whose moment was cut out of the video while it was downloading starts
  with the video, on the computer and on the phone.

### Changed (nothing is made twice)

- Changing a setting in *Remove silences* now shows the new cuts at once: the clip's
  sound is read once, not at every change (decision record 0077).
- A project opened again shows its thumbnails and waveforms without reading its files
  again, on the computer and on the phone. They are kept in the app's cache folder (500
  MB at most, 100 MB on a phone), and made again when a file changes.
- Zoomed in on the timeline, a clip's thumbnails come several times sooner the first
  time.
- Proxies made in an earlier session are used at once, even while another one is being
  made, and the videos under the playhead get theirs first.
- Play starts sooner: the sound under the playhead is made ready while it rests.
- Dragging the playhead over a large video without a proxy shows a picture a little
  before first, then the exact one.

### Added (music and sounds found on the internet)

- The library has a *Sounds* tab: type a genre, a mood or a noise, in French or in
  English, listen, and add the sound at the playhead in one click. Music comes from
  Incompetech and the Internet Archive, sound effects from the USC library and Wikimedia
  Commons, without an account or a key (decision record 0156).
- Each sound says what its licence asks. *Copy the credits*, in the tab and once an
  export is finished, gives the text to paste under the video for the sounds it really
  uses. Sounds of limited use stay hidden unless asked for.
- Music longer than the video ends with its last picture, with a one-second fade. *End
  with the video*, in a sound's menu, does the same for any sound.
- Editing goes on while a sound downloads. A download that was cut says so wherever you
  are, and goes on from where it stopped.
- Sound effects are found without a connection: the names of 3,799 of them come with
  Kadr. Only the words typed are sent, to those sites; nothing about the project or the
  computer.

### Added (videos and photos over the video, on the phone)

- On the phone, *Overlay* lays videos and photos over the main video from the playhead,
  at half its size. Fingers move, pinch and turn them on the preview; on the timeline
  they have their own lanes, where they are moved and trimmed (decision record 0157).
- *Move on top* takes a clip out of the main video and lays it over the others; *Move to
  the video* puts an overlay back into it.
- An overlay stops with the main video: added near its end, it comes back to end with it.
  Made slower, it goes to a lane above when the next one is in the way.
- Videos and photos that the computer placed above the main video can now be selected and
  edited on the phone.

### Changed (edits answered at once)

- Edits are answered at once, whatever the project's length: the project is saved just
  after the answer instead of before it, and its description is built in one pass
  (decision record 0076). With 500 clips, the computer's part of an edit went from about
  20 to 55 ms to under 3 ms; with 5,000 clips, from about half a second to 30 ms.
- On the computer, only the clips an edit changed are drawn again, and only the clips on
  screen are drawn.
- Opening a project of many videos is several times quicker: its files are checked
  several at a time.
- A project whose files are on a sleeping or network disk no longer freezes at each
  edit; a file that disappears may be marked missing a moment later than before.
- On the computer, going home or closing the window waits for the last save. When the
  project cannot be saved, Kadr asks what to do (save it elsewhere, keep editing, leave
  without saving) instead of closing, and Claude cannot replace such a project.

### Added (edges that hold on the phone's timeline)

- On the phone's timeline, the edge of a clip, a title, a subtitle or a sound lands on
  the edges of the others, on the playhead and on the beats, and is held there until the
  finger is clearly further: a yellow line crosses the lanes and the phone clicks. A
  title that lands on the end of the video ends exactly with it (decision record 0148).
- What is placed on the preview is held on its guides in the same way.

### Added (the phone's preview seen closer)

- While a box to blur is placed, two fingers zoom into the preview, up to 8 times, and
  move the picture, so that the box fits a small face. The button in the corner goes
  closer on the box, then shows the whole picture again (decision record 0149).

### Fixed (small titles on the phone's preview)

- A finger on the middle of a small title moves it: the buttons at its corners covered
  it, and the finger turned the title instead.

### Fixed (vibrations that were not felt)

- The phone's vibrations were too faint to be felt on some phones: Kadr now plays
  Android's own clicks on the vibrator, a light one for a step and a firm one for what
  lands. The app has the `VIBRATE` permission, which Android grants without asking; a
  phone set to give no touch feedback stays still.

### Fixed (waiting and grain on a phone)

- Large videos play and scrub at once on a phone, without waiting for their small copies:
  the phone's GPU reads the decoder's pictures where they are, about three times faster
  than before for 4K HDR at 60 frames per second (decision record 0074). *Preparing 42%*
  now shows only on a phone whose GPU cannot do it.
- The preview no longer has a kind of grain once a video is prepared: the small copies
  keep a whole picture every 8 frames instead of every frame, and are much sharper at the
  same size. Those made before are made again by themselves.
- Sliding fast over the timeline shows a close picture first, then the exact one.
- Colours are no longer scrambled in files written with Android 17's software video
  encoder.

### Fixed (large videos on a phone)

- Videos in 4K, HDR or at 60 frames per second no longer have each picture copied whole
  to be shown small: the preview and the thumbnails read them at the size they need, and
  a jump no longer reads every picture on its way (decision record 0073).
- A decoder that Android takes back in the middle of a video is replaced, instead of
  ending playback with an error. Kadr also keeps fewer videos open, and closes them when
  it is left.
- The small copies that make the preview quick are made faster, and one that fails is
  tried again.
- A frame that cannot be shown during playback no longer covers the preview with a raw
  message in English.

### Added (large videos on a phone)

- The mobile editor says how far its videos are prepared ("Preparing 42%"), and keeps
  the screen on until they are.

### Added (the phone's export panel)

- The mobile editor's export sheet has four tabs (*Video*, *GIF*, *Sound only*,
  *Picture*), and sliders with named steps for the resolution, the frames per second
  and the bit rate, which starts on *Auto*, the one Kadr recommends. The size to
  expect and the *Export* button stay in sight.
- An export that fails because of a file names it: "This phone could not read “…”.
  Replace or delete the clip that uses it, then export again."

### Changed (the phone's export panel)

- The bit rate, from 5 to 100 Mbit/s, replaces the three qualities (smaller,
  recommended, sharper).
- While an export runs, a touch beside the sheet or the back button no longer stops
  it: *Cancel* does.

### Added (reading a phone's videos)

- A video the phone's decoder gives no picture of is read with Android's own software
  decoder, when it has one for that codec (decision record 0072). It is slower, and
  only used for the videos that need it.
- On Android, Kadr writes one line per video it opens in the phone's log
  (`adb logcat -s Kadr`): its codec and colours, the decoder used and how its pictures
  were read. It never holds a file's name.

### Changed (the phone's editor, second pass)

- The screen stays on only while Kadr plays, loads, exports, analyses or measures.
  The rest of the time, the phone's own timeout applies.
- Proxies wait while a video or a GIF is exported, and use two or three threads of
  their own, so the preview does not wait behind them.
- The transitions' and the text's sheets start under half of the screen and grow to
  what they show when pulled up. A preview that can still be used stays above them.
- Sliders tick at each step when their steps are far enough apart to be felt.
- While a project plays, the sound that comes next is prepared ahead.
- Leaving a project closes its videos and frees its sounds, and starting a video or a
  GIF export does the same for the preview: the phone's few decoders go to the export.
- Thumbnails scrolled past on a fast-moving timeline are no longer all made: those in
  sight come first.

### Fixed (the phone's editor, second pass)

- The page no longer goes under the status bar, the navigation bar or the keyboard on
  phones with an older web view.
- Another font size, display size or language no longer starts the page again. When
  Android does start it again, the open project and the export under way are shown
  again, and a finished export still reaches the gallery.
- Scrolling a sheet with a finger on a slider no longer changes the slider. A slider
  stays where it was let go, and a quick correction is kept.
- The words typed for a title are kept when it is moved, when its style changes, when
  an import ends and when the project is left.
- Two quick taps on *Turn* or *Mirror* count as two, and the speed curve *None* keeps
  the clip's speed.
- The *Picture*, *Sound* and *Speed* sheets bring the playhead onto their clip, so
  that what they change is seen. A colour picked for the key goes to its clip only.
- Added files go where the playhead was at the tap, and no longer take the selection
  from an open sheet. Trimming or moving a clip while they are on their way changes
  the clip under the finger, not the one just added.
- Two quick taps on *Undo* or *Redo* each name the step they undo or redo.
- The preview follows a second drag of the same slider or title while the first
  change is still being made.
- Choosing a file for *Replace*, a look or an `.srt` no longer holds back the other
  edits, and a copy that failed is told.
- Leaving a project stops the copies under way and deletes them. Files left half
  written are deleted the next time the app starts. When Android closed Kadr while
  files were being chosen, Kadr says so.
- Large photos stored on their side are made smaller instead of filling the memory,
  and transparent pictures stay transparent.
- Names keep their accents, alphabets and emoji, and a sound called "01" keeps its
  name. When the gallery refuses an export's name, the date and time are added to it.
- A second tap on *Export*, a very short export and *Cancel* while an export starts
  no longer confuse the export sheet, which also forgets a frame rate or a sound the
  project does not have.
- Thumbnails and waveforms that could not be made are asked for again, and pictures
  no longer shown give their memory back.
- "This picture could not be shown." goes away once another frame shows, and messages
  no longer follow the user to the home screen.
- *Add a subtitle here* opens the subtitle already there, instead of refusing.
- When the phone has no space left for the files chosen, Kadr says so, with how many are
  missing for that reason. The message naming missing files stays until it is closed,
  and the others no longer fade while Kadr is in the background.
- When a finished export cannot be put in the gallery, the export sheet says that Kadr
  will try again the next time it starts, instead of "The export did not finish".
- A new export starts at once while an earlier one is still being put in the gallery.
- Extracting a clip's sound stops the search for its beats, which would have added a
  step after it.
- The preview keeps its place when a sheet opened over another one closes, another
  family of transitions opens at its top, and long names take two lines.
- Messages count properly ("1 video", "2 videos"), in English and in French.

### Fixed (videos and sounds on Android)

- "The codec stopped responding" no longer appears after Android froze the app in the
  background, and a decoder the phone refuses because it is busy is asked for again
  for about a second.
- A decoder that stopped working is closed and replaced once by a new one, instead of
  leaving its clip without pictures. The decoders of clips no longer shown close
  before new ones open.
- Playing a long clip starts at once: its sound is decoded in parts of ten seconds
  around the playhead instead of whole.
- The sound of an MP3 cut in its middle is in its place: it could come a fraction of a
  second early or late.
- Videos that do not say their colours are read as BT.709 from 1280 pixels wide, not
  only from 720 lines, on the computer too: a wide film had slightly wrong colours.
- Proxies made by an older version of Kadr are deleted.
- On a nearly full phone, the proxies of other projects are deleted to make room for
  the open project's, which got none.
- The waveform of a long sound is given up when its project is left, instead of holding
  back the next project's.
- A look is applied in its turn among the edits, and a chosen file that is not a look
  is not kept.
- Turning or folding the phone with the text sheet open no longer makes the page act as
  if the keyboard were up.
- An HDR video opened while the phone is busy no longer makes the next ones lose their
  10-bit colours until Kadr is closed, and a 4K 10-bit video without colour tags has the
  same colours as on the computer.

### Fixed (the sound of trimmed clips on the computer)

- The sound of a clip that does not start at the beginning of its file could come early,
  in the preview and in exports: by up to 22 ms in the AAC files measured at 44.1 and
  48 kHz, and 62 ms at 16 kHz, as in voice recordings. It now starts on the exact sample.
- The first 7 to 56 ms of a trimmed MP3 were damaged. They are the file's own sound now.
- A video whose sound stops for a while (a screen recording, a saved live stream) keeps
  its sound in time: what is missing is silent, and what follows no longer comes early.

### Changed (playing long clips on the computer)

- Pressing Play on a long clip no longer decodes its whole sound first, but ten seconds
  at a time around the playhead, as on the phone: about 0.15 s instead of 20 s on an
  hour-long video, and at most ten minutes of sound kept in memory. A clip with sound
  effects or another speed is still decoded whole.

### Added (placing and seeing on the phone)

- Alignment guides on the mobile editor's preview (decision record 0147): a title
  or a clip moved with a finger lands on the middle or the edges of the picture, or
  in line with what else is shown, with a yellow line and a tick of the phone.
- The preview follows the finger: a title or a clip being placed, the words being
  typed, and the sliders of a clip's picture, of a blur, of a title's style and of the
  subtitles' style show their effect before it is made. It is still one undo step,
  made when the finger lifts.
- A selected title has buttons at its corners: delete, change its words, duplicate,
  and a handle that turns and resizes it with one finger. A tap on the preview
  selects the title or the clip under it.
- Sounds show their waveforms on the touch timeline, a tap on a keyframe's mark
  takes the playhead there, and the selected clip says how long it is.
- The preview can take the whole screen, with a slider to move through the project.
- Short vibrations, following the phone's own touch feedback setting: on a guide, a
  cut, a keyframe, a new place while reordering, a slider's middle or steps, a long
  press.
- The phone's back button closes what is open one thing at a time (a sheet, the
  selection, the project) before it leaves the app.

### Changed (the phone's editor and home screen)

- The mobile editor is calmer: no violet, no hints, no file names on the clips.
  Undo, redo and the keyframe's diamond stand in the play button's row, messages
  float over the preview instead of moving what is under them, and white is the only
  accent.
- The tool row holds every tool of what is selected: a clip's colour, look, frame,
  background, key, blend mode and stabilisation each have theirs, as do *Duplicate*,
  *Replace*, *Freeze frame* and *Mirror*. With nothing selected, *Blur*, *Colour* and
  *Look* act on the clip under the playhead.
- A plus on the timeline adds videos and photos, and an empty lane offers a sound.
- The home screen shows the projects as large covers with when they were saved, and
  *New project* opens the photo picker at once.
- Sheets close by pulling their top down, too.

### Added (several videos at once on the phone)

- The mobile editor's photo picker chooses several videos and photos at once, for
  a new project and for *Add* (decision record 0146): they go one after the other
  in the order they were tapped, in one undo step. A file that cannot be read is
  left out, and the editor says so.

### Fixed (opening a project on the phone)

- Opening a project no longer makes the app lag: its videos' proxies are made one
  after the other instead of cancelling each other, more slowly while the preview
  is in use, and thumbnails decode one picture instead of up to a second of them.
- The editor is shown as soon as the videos are chosen, with a line that says how
  many are copied, instead of leaving the home screen in place.

### Fixed (videos filmed in HDR)

- Videos a phone films in HDR (HLG or PQ, BT.2020 colours, 10 bits) had wrong
  colours everywhere, as if a filter had been applied: they were read as ordinary
  BT.709. They are now converted to SDR as they are decoded, on the computer and on
  Android (decision record 0072): the preview, thumbnails, proxies, exports and
  Claude's pictures show them as an ordinary screen should, highlights compressed.
  Proxies made before are made again. Other videos are read exactly as before.
- On Android, the colours come from the file when the phone's decoder does not repeat
  them, and pictures the decoder has already converted are not converted twice. A
  Dolby Vision file is read from its plain second track when it has one.
- A phone whose decoder gives no 10-bit picture falls back to 8 bits after 2 seconds
  instead of 10, and Kadr remembers it for the next videos of that kind.

### Added (many transitions)

- Thirty more transitions, for thirty-three in all (decision record 0154): dips to
  black and white, cover, reveal, stretch, spin, shrink, blur dissolve, zoom blur,
  whip pan, white flash, light fade, film burn, wipes, circles, diamond, clock wipe,
  blinds, split doors, slices, blink, pixelate, glitch, noise dissolve, vapour wipe,
  wave, heat haze and shake, many of them in several directions. The computer's
  inspector lists them by category; Claude's `add_transition` and
  `add_transitions_at_cuts` and `kadr-cli assemble --transition` offer them all.
- For the phone, transitions that never freeze a picture: when the clip before a cut
  has no pictures left, it ends earlier and its last ones play during the transition.
  Changing or removing the transition gives them back.
- The phone's transition sheet has them all, in tabs: each tile moves the cut's own
  two pictures the way the transition does. A tap applies it and plays it at once.
  The duration stops at the last picture the clips have, and *Apply to every cut*
  says how many cuts were too short for it.

### Changed (many transitions)

- Project files are now format 14, and format 15 with the richer titles below. Older
  files open as before.
- The computer's transition duration stops where the clip before the cut has no more
  pictures, unless it has none at all.

### Added (richer titles)

- Text templates (decision record 0155): 33 titles that already move, in seven
  categories, applied in one step. The words, the timing and a place chosen by
  hand stay.
- 23 more ways for a title to appear and disappear, moving the whole title, its
  lines, its words or its letters, and 12 loops it plays while it stays, each
  with its own speed. File format 15.
- 33 more font families are part of Kadr, offered first in the font lists: they
  look the same on every computer and phone.
- 16 more ready-made looks, and saved looks now keep the title's animations.
- Claude's `add_text` and `edit_text` take a `template` and a `loop_animation`;
  `list_title_styles` lists the templates and Kadr's fonts too.

### Changed (one text sheet on the phone)

- The mobile editor has one sheet for a title instead of three: its words on
  top, then templates, fonts, style, effects, animations and the user's saved
  looks, in tiles that show what they do. The title can be moved on the preview
  while the sheet is open.

### Changed (richer titles)

- A title in a font that neither Kadr nor the computer has is drawn in Inter,
  instead of a font chosen by the system.
- A title whose letters are fully transparent and have an outline is hollow; the
  outline used to fill the letters.

### Changed (the phone's look)

- The mobile app has one dark look (phase 9s, decision record 0145): neutral,
  nearly black greys, white for what is chosen or selected, the accent for the
  screen's one main action. Android's bars and start window are dark too,
  whatever the system's theme.
- An open sheet makes the preview smaller instead of hiding it, so a colour, a
  crop or a title is seen while it changes.
- With something selected, the tool row starts with a button back to the whole
  project's tools. On/off settings are switches, the *Picture* sheet's groups
  are tabs, and the hints fit on one line.

### Fixed (the phone's look)

- The first project opened after the app started could show a blurred picture
  until the playhead moved: its first frame was asked before the preview had a
  size.

### Added (the phone's look)

- The home screen shows each project's first picture.

### Added (keyframes and projects on the phone)

- The mobile editor adds keyframes (phase 9r, decision record 0144): a diamond
  beside the play button keys the selected clip's or title's picture at the
  playhead (position, size, rotation and opacity in one undo step), or a
  sound's volume; two arrows jump between keyframes, *Curve* sets how a change
  goes from one to the next, and the touch timeline marks them on the selected
  clip. The *Sound* sheet has the volume's own diamond.
- The home screen renames and deletes projects. Deleting is asked twice, and
  leaves the videos the project uses.
- On Android 9, exports go into the gallery once the user allowed it: the
  storage permission is asked for there only, at the first export.
- Shared edit requests `addKeyframes` and `setKeyframesCurve`: several values
  keyed, or eased, in one undo step.

### Added (a clip's picture on the phone)

- The mobile editor changes a clip's picture (phase 9n, decision record
  0153): *Picture* sets its colour (exposure, contrast, saturation and
  temperature first, the rest under *Advanced*), gives it a look from a
  `.cube` file chosen in the phone's files, mirrors, turns and crops it (by
  dragging its edges on the preview), fills the background around it, keys
  out a green or blue screen (or a colour tapped on the picture), sets its
  blend mode and steadies it in the background.
- A selected clip is moved with one finger on the preview and pinched and
  turned with two.
- A long press on a clip of the timeline opens its menu: *Duplicate*,
  *Freeze frame*, *Replace* (another video from the phone, one undo step)
  and *Mirror*.

### Changed (a clip's picture on the phone)

- The stabilisation's job and the code adding its result moved from the
  desktop app into `kadr-app-backend`, which both apps use.

### Added (subtitles by hand, silences and beats on the phone)

- The mobile editor's Subtitles sheet (phase 9q, decision record 0143) adds a
  cue at the playhead and opens its words, or imports an `.srt` file chosen
  in the phone's files (Android's document picker, no permission), its cues
  on a new subtitle track in one undo step.
- A selected cue's *Style* tool changes its track's size, letter colour,
  bold, what is behind the letters, top or bottom, and capitals.
- The *Sound* sheet finds a clip's silences in the background, the shortest
  one to shorten chosen from 0.3 to 2 s, and cuts them out in one undo step,
  the clips after it following. It also finds the clip's beats in the
  background, and the touch timeline draws their markers.
- The silence search (`silence_search.rs`) and the beat detection
  (`beat_jobs.rs`) moved into the shared editing layer, `kadr-app-backend`.

### Added (a clip's sound and speed on the phone)

- The mobile editor's *Sound* tool (phase 9m, decision record 0142), for a
  video with sound or a sound on a sound lane: the volume, the fades, a voice
  preset, the clip's effects turned off or removed, *Even out the loudness*
  (measured in the background, then one undo step) and *Extract the sound*.
- Its *Speed* tool, for a video or a sound: a few speeds as buttons and a
  slider for the others, the ready-made speed curves, playing backwards and
  whether voices keep their pitch. On the main track the clips after it
  follow its end, in the same undo step (`movesLaterClips`, with the new
  `RemoveTimeFromTrack` command).
- The loudness measure (`loudness_jobs.rs`) moved into the shared editing
  layer, `kadr-app-backend`.
- On the phone, two notices in a row with the same words ("Undone: change the
  speed") each stay their whole moment; the second faded early.

### Added (format and export choices on the phone)

- The mobile editor chooses the project's format (phase 9p, decision record
  0152): *Format*, with nothing selected, sets its shape (9:16, 16:9, 1:1,
  4:5), background colour and frame rate.
- Its export sheet chooses what to export (the video, its sound alone, an
  animated GIF or the picture at the playhead), a video's resolution (480p to
  4K in the project's shape), frame rate, quality and HEVC when the phone has
  an encoder for it, a GIF's size and frames per second, and a picture's file
  (JPEG or PNG), with an estimate of the file's size. GIFs and pictures go to
  the gallery's pictures.

### Added (transitions on the phone)

- The mobile editor sets transitions (phase 9o, decision record 0151): each
  cut of the touch timeline has a mark, filled when it has a transition; a
  tap on it, or *Transition* with a clip selected, opens a sheet with the
  kind (fade, slide, zoom), its direction and duration, *Apply to every cut*
  and *Remove*. The preview shows the transition halfway through.

### Added (titles on the phone)

- The mobile editor adds titles (phase 9l, decision record 0150): *Text*
  asks for the words and the kind of title, and adds it at the playhead.
  Titles have their own lanes on the touch timeline, where a tap selects one
  and its handles and a finger move its edges and its place. On the preview,
  one finger moves the selected title and two fingers pinch it larger or
  smaller and turn it, as one undo step. *Words*, *Style* (the computer's
  seven built-in looks, a colour, the size, bold) and *Animation* (entry and
  exit, with their durations) change it in sheets.
- A new edit request, `setClipValues`, changes several of a clip's values in
  one undo step (a picture moved changes both of its coordinates).

### Added (media, photos and music on the phone)

- The mobile editor adds videos and photos to a project (phase 9k, decision
  record 0141): *Add* opens the photo picker and inserts the file at the main
  track's cut nearest the playhead, the later clips and subtitles moving on,
  as one undo step. HEIC photos and photos stored on their side are copied as
  upright JPEGs.
- *Music* adds a sound chosen in the phone's files at the playhead, on a
  sound lane under the main track, where a finger selects it, moves it, trims
  it, cuts it and deletes it without moving anything else.
- A long press on a clip of the main track lifts it: the track becomes a row
  of blocks, and the clip goes where the finger lets it go, its subtitles
  with it, as one undo step. A speaker at the left of the timeline mutes
  every sound at once.
- Two commands keep a track magnetic, for the phone and later the desktop and
  Claude: `InsertTimeInTrack` opens time at a cut, and `MoveClipInTrackOrder`
  moves a clip to another place in its track's order.

### Added (blur by tracking on the phone)

- The mobile editor blurs faces by tracking, like the computer (phase 9j,
  decision record 0140): *Blur* on a selected video clip, a box drawn around
  the face with a finger on the preview (moved from inside, resized by its
  corners, or a tap for a box around it), then *Follow*: the box is followed
  through the clip on the phone, with its progress and *Stop*. A sheet lists
  the clip's blurs: whether each hides the face here, how many moments to
  check and *Next moment to check*, *Correct here* (followed again, or kept on
  that frame only), the look, strength and shape, and *Delete*. The moments
  to check are hatched bands on the clips of the touch timeline.
- The mobile editor's tools follow the selection: *Split* and *Automatic
  subtitles* with nothing selected, *Split*, *Blur* and *Delete* with a clip,
  *Split*, *Change the words* and *Delete* with a subtitle cue; play moved
  beside the time.

### Changed (blur's background work shared)

- The blur's analysis and how its result lands in the project moved from the
  desktop app into the shared editing layer (`kadr-app-backend`), which both
  apps now use.

### Fixed (smoother preview playback)

- The desktop preview played jerkily when a frame took longer than its time to
  make (a 1080 × 1920 phone video on a busy laptop): it asked one frame at a time
  and drew each when its answer came. While the edit plays, it now asks about
  200 ms of frames ahead, the preview thread renders them in order (a still frame
  after a pause or a seek still replaces them), and each is drawn when the playhead
  reaches it; frames that would come too late are not asked, and a computer that
  cannot make every frame in time shows every second (third…) frame, evenly
  spaced (decision record 0131).
- The preview's frames took several times longer while other programs kept the
  processor busy (64 ms instead of 8 for that video with ten of 22 cores taken):
  the preview thread now shrinks and converts its pictures on itself alone
  instead of spreading each picture over every core (21 to 30 ms under the same
  load).

### Changed (faster blur analysis)

- The face blur's analysis is about 3 times faster on a 720p video and 2.5 times
  on a 4K 60 fps phone video, with exactly the same results: the forward and
  backward passes run at the same time, each frame is decoded and shrunk on
  other threads while the previous one is tracked, and shrinking frames, halving
  the pyramid's images and searching for a lost face were rewritten to use the
  processor better (docs/tracking-and-blur.md, "Speed").

### Added (phase 7a: blur tools for Claude)

- MCP tools `blur_region`, `get_blur_status` and `cancel_blur`: Claude gives the
  rectangle around a face on one frame, the analysis runs in the background (task
  `blur-1`), the tracked blur is added to the project as one undo step, and the status
  lists the ranges to check in timeline seconds. `blur_region` with an `effect_id`
  corrects a blur: tracking restarts from the redrawn rectangle.
- `kadr-engine`: `RegionTrackingRequest::for_correction` and `corrected_tracked_blur`
  re-track from a correction up to the neighbouring anchors (the selection and other
  corrections) and keep, frame by frame, the surer of the old and new answers;
  `RegionTrackingRequest::check_selection` checks a selection without decoding;
  `find_tracked_blur`.
- `kadr-core`: `Clip::timeline_time_showing`, the timeline moment showing a source
  moment.
- `kadr-mcp` adds finished analyses to the project every second, so the file is up to
  date even if Claude makes no further call.

### Added (phase 7b: blur in the desktop app)

- Blur tool on the preview (**B**, the preview's button, or *Add* in the inspector):
  draw a box on a face, move and resize it, ellipse or rectangle, *Blur and follow*
  (Enter). The analysis runs in the background with its progress and *Stop*; the
  result is one undo step, announced with *Undo*.
- The inspector's *Blur* section: style (blur, pixels, mask), strength, shape, margin,
  on / off, delete; how many moments the tracker was unsure about.
- The preview draws each blur's box at the playhead for the selected clip (dashed
  with ⚠ where the tracker was unsure); blurred clips get a badge on the timeline.
- `kadr_engine::clip_geometry` and `kadr_render::SourceToCanvasMapping`: where a
  clip's source picture is on the canvas, for interfaces drawing on top of it.

### Added (phase 7c: checking and correcting a blur in the app)

- The moments a blur's tracker was unsure about are striped on the clip in the
  timeline (amber uncertain, red lost, with ⚠ and a tooltip); a click goes there.
  **Shift+B** and the inspector's *Next* go to the next one.
- Correcting: drag a blur's box on the preview (or *Correct the box here*, then the
  arrow keys) where the face is, then *Correct from here* (Enter): the tracking runs
  again from that frame up to the neighbouring corrections or the selection, and keeps
  the surer answer frame by frame. One undo step, announced with what is left to
  check.

### Added (phase 7d: Claude works live in the open app)

- When the desktop app is open, `kadr-mcp` passes Claude's calls to it through a local
  pipe (`kadr-app-link`: `\\.\pipe\kadr-app-<user>` on Windows, a private Unix socket
  elsewhere), and the app runs them on the project its window shows: same undo
  history, every change shown at once with *"Claude a modifié le projet : …"*, Undo
  and the changed clips outlined; projects Claude opens or creates open in the window.
  With the app closed, file mode as before; the first answer after a switch says so.
- Claude may only undo and redo its own steps when the app is open.
- `kadr-tools`: the tools reach the project through a `ProjectHost`
  (`EditableProject`, `FileProjectHost`, `run_tool_steps`), so the app can run them on
  its own project; `KadrToolbox::call_tool_on`.
- Decision record 0030.

### Added (phase 7e: Connect to Claude)

- Settings → *Connect to Claude…*: the folders Claude may use (kept in
  `claude-access.json`, read by `kadr-mcp --kadr-settings` before every call, so a
  change applies at once), Claude Desktop's configuration found automatically (or
  chosen) and written in one click (only the `kadr` entry, with a backup; an invalid
  file is never touched), and the `claude mcp add` command for Claude Code.
- `kadr-mcp --kadr-settings <file>`; the README explains connecting from the app
  first, and by hand second.
- Decision record 0031.

### Added (phase 7: `kadr-mcp` in the installer)

- The desktop app's installers put `kadr-mcp` next to the app (`kadr-mcp.exe` beside
  `kadr.exe` on Windows), so Settings → *Connect to Claude…* works after a normal
  install, without building it by hand. Make them with `npm run package` in
  `apps/desktop`: it builds `kadr-mcp` for the same target and profile and adds it as
  a Tauri sidecar through `src-tauri/tauri.bundle.conf.json`, a configuration used
  only to package, so plain `cargo` builds, CI and `npm run tauri dev` never need it.
- Decision record 0032.

### Added (phase 8a: transitions and text animations)

- `kadr-core`: entry and exit **transitions** on videos and images (`fade`, `slide`
  in four directions, `zoom` in or out) and entry and exit **text animations** on texts
  (`fade`, `slide`, `pop`, `type_on`, `word_by_word`), with the undoable commands
  `SetClipTransition` and `SetTextAnimation` and their validation rules. A clip
  touching a transition's edge on the same track shows underneath, so a fade between
  two clips is a dissolve and a slide pushes the previous clip out. Splitting keeps
  the entry on the first part and the exit on the second.
- File format version 2, with a migration from version 1.
- `kadr-render`: `transition_motion` and `text_animation_frame` move layers (opacity,
  position, scale) on both renderers; `TextRasterizer::rasterize_revealed` draws
  part of a text for type-on and word-by-word animations.
- `kadr-engine`: exports draw transitions, reading the touching clip's source past its
  cut (holding the file's last or first frame where it ends).
- `kadr-cli assemble --transition … --title … --title-animation …` to try them.
- `docs/transitions-and-text-animations.md`, decision record 0050.

### Added (phase 8b: silence removal)

- `kadr-core`: `RemoveClipParts` cuts timeline ranges out of a clip in one undoable
  command: what is left goes end to end, the later clips of its track move earlier,
  other tracks do not move (`Clip::without_parts`, `TimeRange`,
  `FrameRate::frame_start_at_or_before` / `_after`).
- `kadr-engine`: `silence_removal` finds a clip's silences and shortens each to a
  pause (0.2 s by default, half on each side), with cuts on frame starts; the
  analysis reports progress and can be stopped.
- Claude's tool `remove_silences` shortens every silence of a clip in one step;
  `detect_silences` and `split_clip` point to it.
- Desktop app: *Remove silences…* in the inspector's Sound section opens a dialog
  with three settings, a strip of what will go and a summary; one click, one undo
  step.
- `kadr-cli remove-silences video.mp4 -o shorter.mp4 [--threshold -45]`.
- Decision record 0051.

### Added (phase 8c: colour grading with `.cube` LUTs)

- `kadr-core`: the `color_lut` effect names a `.cube` file and a strength from 0 to 1.
  It applies after the colour adjustments, whatever the effects list order. Only the
  path is stored. File format 3, with a migration from 2 that changes nothing.
- `kadr-render`: `color_lookup_table` reads `.cube` files:
  - 3D up to 65, 1D up to 65 536;
  - domains, Resolve's input ranges, comments, Windows line endings and byte-order
    marks;
  - messages give line numbers and never quote lines.
  
  Tables apply on the CPU and the GPU with the same trilinear arithmetic. On the
  GPU, a `Rgba32Float` 3D texture read with `textureLoad`, kept while frames use it.
  The pass-through and the CPU's opaque-row copy now ask
  `VisualLayer::changes_colors`, so a lone canvas-sized video still gets its LUT.
- `kadr-engine`: `color_grading::load_color_lookup_table` refuses files over 32 MB
  and gives a `ColorTableSummary`.
  - Exports and previews keep the tables they read, and read a file again when it
    changes.
  - A LUT that cannot be read is skipped with a warning in the export report (clip,
    effect, file), never an error. So is a second LUT on a clip.
- Claude's tool `add_color_lut` (with `effect_id`: change the file or the strength):
  - the file must be inside the allowed folders and named `.cube`, and is read before
    the project changes;
  - one LUT per clip;
  - `find_media_files` lists `.cube` files with `kind` `color_lut`, and `import_media`
    points them to `add_color_lut`;
  - LUT paths stored in a project are checked against the allowed folders, and
    `open_project` warns about them.
- Desktop app: the inspector's Colour section chooses a `.cube` file (read in the
  background first), its strength (0–100 %), another file, or none. It says when the
  file has gone. *Reset* also removes the LUT.
- `kadr-cli assemble --lut film.cube [--lut-strength 0.8]` grades every video and
  image.
- Decision record 0052.

### Added (phase 8e: editable keyframes with curves)

- `kadr-core`: keyframe curves `EaseIn` (p²), `EaseOut` (1 − (1 − p)²) and
  `CubicBezier`, a CSS-like timing curve.
  - The rules keep its handles from 0 to 1, so every value stays between its two
    keyframes.
  - File format 4, with a migration from 3 that changes nothing.
  - `MoveKeyframe` moves a keyframe in time, keeping its value and curve.
  - `RemoveKeyframe::keeping_the_value_when_last` keeps the last keyframe's value.
  - `AnimatedValue::interpolation_in_effect_at` and `Interpolation::as_bezier_curve`.
- Desktop app: position, scale, rotation, opacity and volume can be animated by
  mouse in the inspector.
  - A diamond adds or removes a keyframe at the playhead, and the field shows and
    sets the value at the playhead.
  - A lane per animated value: click to go to a keyframe, drag to move it (snapped
    to frames), ← / → and Delete from the keyboard; previous / next keyframe.
  - The *Curve* menu (linear, ease in, ease out, ease in and out, hold, custom
    curve) and a small curve editor with two handles.
  - The timeline shows a clip's keyframes as diamonds: click to go there, drag to
    move every keyframe at that moment.
  - Each gesture is one undo step, and the preview is drawn by the engine, as the
    export is.
- Claude's tool `set_keyframes` sets one property's keyframes with their curves, in
  canvas coordinates. `get_clip` now shows animated positions in canvas coordinates
  too (they were shown from the canvas centre), with each keyframe's `curve`.
- Decision record 0054.

### Added (phase 8f: automatic proxies for heavy videos)

- `kadr-media`: `MediaBackend::describe_video_stream` (codec, bits per sample, colour
  subsampling, bit rate), `make_video_proxy` and `open_video_proxy`. A proxy is the
  video's pictures shrunk to fit inside 1920 × 1080, as H.264 (libx264 `fastdecode`,
  no B-frames, a keyframe every 5 frames, 4 slices), with every frame at its source
  time and the source's colour tags, and no sound. Proxies are read with slice
  threads, so a jump answers at once.
- `kadr-engine`: `proxies`:
  - the rule (`proxy_need_of`): above 1920 × 1080, slower to decode than 1080p60
    H.264, or above 100 Mbit/s;
  - `ProxyCache`: a folder outside every project, keyed by the source's path, length
    and modification time, with a checked description, temporary names until
    complete, and trimming of the least recently used;
  - `ReadyProxies`, read by the preview and thumbnails, which re-checks the source
    every two seconds.
  
  The export, Claude's pictures and the blur analysis keep reading the originals;
  the preview scales tracked blur regions to the proxy.
- `kadr-engine`: the preview composes a large canvas at a half (or a quarter…) of its
  size when that still covers the panel: a 4K project in a laptop's panel costs a
  quarter of the work.
- Desktop app: importing (or opening) a heavy video makes its proxy in the
  background. The library tile shows *Proxy…*, *Proxy 42 %* with a bar and ×
  to stop, *Proxy* when used, or *Proxy failed* with ↻ to try again. Settings: turn
  automatic proxies off, see the cache's size and delete the proxies.
- Nothing about proxies goes into `.kadr` files: the file format does not change.
- `scripts/generate-proxy-benchmark.ps1` and the `preview_frame_times` example measure
  preview frame times with and without a proxy.
- Decision record 0055.

### Added (phase 8d: video stabilisation)

- `kadr-vision`: `camera_motion` measures how the camera moved from one frame to the
  next (Shi–Tomasi points per cell of a 16 × 9 grid, pyramidal Lucas-Kanade both
  ways, a median seed, least-squares similarity refitted on the points it explains,
  a cut check on brightness histograms); `camera_path` smooths the path with a
  Gaussian run by run, works out each frame's correction and fits the enlargement
  that hides the moving edges. `synthetic_scenes::ShakenCameraFrame` films a
  textured scene with a known shaking camera.
- `kadr-core`: the `Stabilization` effect stores the measured camera path (one
  sample per analysed frame, shared by splits and undo), the smoothing in seconds
  and the fitted enlargement. At most one per clip. File format 6, with a migration
  from 5 that changes nothing. A project saved before phone videos were turned
  upright has its stabilisations' camera paths turned with them when it is opened.
- `kadr-render`: `SourceCorrection` moves the source picture inside its layer's
  window (shift, roll, size about the picture's centre), on the GPU and the CPU.
- `kadr-engine`: `stabilization`: `analyse_camera_path` measures a clip's range plus
  a second on each side; the correction of each frame is computed when it is drawn,
  from the stored path, so a new smoothing is instant
  (`stabilization_with_smoothing`). A stabilised clip's frames are decoded at their
  sample's time, so the analysis and the render see the same frame (variable frame
  rate included). The export warns about frames outside the analysed part, or only
  partly steadied.
- `kadr-cli stabilize shaky.mp4 -o steady.mp4 [--smoothing 0.5]`.
- MCP tools `stabilize_clip` (background analysis, task `stabilize-1`; a new
  smoothing on a stabilised clip applies at once), `get_stabilization_status` and
  `cancel_stabilization`.
- Desktop app: the inspector's *Stabilise* section for videos: *Stabilise* with its
  progress and *Stop*, then the smoothing, the enlargement, on / off, delete and
  *Analyse again*.
- `scripts/generate-stabilization-benchmark.ps1`, the `stabilize_video` example and
  `scripts/compare-stabilization-with-truth.py` measure the stabilisation on a video
  with a known shake: 0.1 px of its 11.4 px is left, corners included, and the
  steadied export measured again keeps 0.1 px (`--steadied`).
- Decision record 0053; [docs/stabilization.md](docs/stabilization.md).

### Added (phase 8g: subtitles, SRT import and editing)

- `kadr-core`: subtitle tracks (`TrackKind::Subtitle`) whose cues
  (`ClipContent::Subtitle`) share the track's `SubtitleStyle`:
  - font, size, bold, colour, an outline or a box, bottom or top, a margin, the
    widest line;
  - sized from the canvas: a vertical canvas keeps them a quarter of the height
    above the bottom, clear of TikTok's, Reels' and Shorts' buttons.
  
  Cue texts keep `<i>`, `<b>` and line breaks. File format 5, with a migration from 4.
- `kadr-core::srt` reads `.srt` files forgivingly:
  - a byte-order mark, Windows or old Mac line endings, `,` or `.` milliseconds;
  - multi-line cues, numbering gaps, cues out of order or overlapping;
  - `<font>`, `<u>` and `{\an8}` removed with a warning.
  
  It also decodes UTF-16 and Windows-1252 files. Errors give line numbers. It writes
  cues back as `.srt`.
- Commands: `AddSubtitleCues`, `SetSubtitleStyle`, `SetSubtitleCueText`,
  `SetSubtitleCueTiming`, `MergeSubtitleCues`, `RemoveTimeFromSubtitleTracks`.
  `SplitClip` shares a cue's words between its parts. Subtitles follow the timeline,
  and removing parts of a clip (silence removal) removes the same moments from them.
- `kadr-render`: `TextRasterizer::rasterize_subtitle` draws a cue:
  - lines wrapped and centred, italic and bold words;
  - an outline from an exact distance transform, or a box per line;
  - placed on whole pixels at the margin, so the GPU and the CPU show the same subtitles.
- `kadr-engine`: subtitle tracks are burned into exports, previews and Claude's
  frames; export sizes and format changes refit their style. `subtitle_files` reads
  (16 MB at most) and writes `.srt` files and imports one as a track in one undo step.
- Claude's tools `import_subtitles`, `list_subtitles`, `edit_subtitles` (edit, add,
  remove, split and merge cues in one undo step), `set_subtitle_style` and
  `export_subtitles`. `get_timeline` summarises subtitle tracks, `add_track` makes
  one, `remove_clip` with `close_gap` closes them up too.
- Desktop app:
  - *Import subtitles (.srt)…* in the Text tab, or drop an `.srt` file;
  - cues on their own track in the timeline (moved, trimmed, split with S, deleted
    like clips);
  - the inspector edits a cue's words, start and end, splits it at the playhead,
    merges it with the next one, and changes the track's style;
  - *Add a subtitle at the playhead*, *Export as .srt…*.
- `kadr-cli import-subtitles edit.kadr film.srt [--offset 2] [--backdrop box]
  [--position top]` and `kadr-cli export-subtitles edit.kadr corrected.srt`.
- Decision record 0056.

### Added (phase 8i: transitions in the app, and at every cut at once)

- `kadr-core`: `cuts::find_cuts` lists the cuts of the timeline, of tracks or around
  clips, and how much picture the clip before each cut has left past it.
  `SetTransitionsAtCuts` puts the same transition at every one of them and
  `RemoveTransitions` removes them, each in one undo step. A cut has one
  transition, the entry of the clip after it. Where the clip before has no picture
  left, its last frame is held and `Cut::held_frame_duration` says for how long
  (decision record 0058). No file format change.
- Claude's `add_transition` now sets real edge transitions (fade, slide left,
  right, up or down, zoom in or out) at one cut or edge, instead of opacity
  keyframes; `add_transitions_at_cuts` puts one at every cut of the timeline, of
  tracks or around clips; `remove_transitions` removes those of a clip, of tracks
  or of the whole timeline. Answers name the cuts whose last frame is held.
  `get_timeline` shows each clip's transitions. Fades made before stay keyframes
  and still play; `remove_transitions` points them out.
- Desktop app:
  - the inspector's *Transitions* section sets, changes or removes the transition
    at a video's or image's start and end (kind, direction, duration); at a cut,
    both clips show the same one, and a warning says when a frame is held;
  - *Apply to every cut* (copy an edge's transition to the whole timeline or its
    track) and *Remove all transitions*; from the project inspector, a transition
    of your choice at every cut of the timeline, a track or the selected clips;
  - transitions drawn as ramps over clip edges on the timeline, and a **+** at a
    cut without one adds a 0.5 s fade.
- `kadr-cli assemble --transition` sets its transitions in one undo step.

### Added (phase 8h: automatic subtitles)

- Automatic subtitles: the timeline's speech is recognised **on the computer** with
  whisper.cpp and becomes subtitle cues. Nothing is sent anywhere. The model is
  downloaded once, only after the user agreed.
- New crate `kadr-speech`:
  - `SpeechRecognizer` runs whisper.cpp (through `whisper-rs`) with progress and
    stopping;
  - `SpeechModelStore` downloads the `fast` (60 MB), `balanced` (190 MB) and
    `accurate` (574 MB) models and checks their size and SHA-256. A stopped or cut
    download keeps its `.part` file, which the next one continues; one download of
    a model at a time writes it.
- `kadr-engine::automatic_subtitles`:
  - mixes the timeline at 16 kHz, decoding each clip once;
  - skips silent ranges;
  - cleans sound descriptions and orders the cues;
  - adds them on a new track, or in place of a track's cues, as one undo step;
  - `SoundLayout`: cues are added only if the clips heard have not been moved, cut,
    trimmed, added, removed or given another speed, and no track holding them was
    muted or unmuted, while the speech was transcribed (otherwise they would be at
    the wrong times); the user or Claude is asked to transcribe again.

  `TimelineSoundMixer::mix_range_at_sample_rate` mixes at any rate;
  `TimelineSoundMixer::without_cache_limit` and `forget_sounds_ending_before` serve
  callers that mix a range once from start to end.
- `kadr-core`: `ReplaceSubtitleCues` replaces a subtitle track's cues over a range in
  one undo step.
- Claude's tools `transcribe_speech` (a background task, `speech-1`),
  `get_transcription_status` and `cancel_transcription`. A missing model is never
  downloaded without `allow_model_download`, which Claude passes only after asking.
- Desktop app: *Automatic subtitles…* in the Text tab, with:
  - the language, the accuracy and where the cues go;
  - a download button naming the model's size;
  - progress with *Stop*.
- `kadr-cli transcribe edit.kadr [--language fr] [--model fast] [--download-model]`.
- Tests on 11 s of John F. Kennedy's 1961 inaugural address (public domain) with the
  smallest model, which CI downloads and caches. `scripts/setup-windows.ps1` checks
  CMake.
- Decision record 0057.

### Added (phase 8j: title animations, project format and export sizes in the app; Claude's track switches)

- Desktop app:
  - a title's **Animation** section: entry and exit, each a kind (fade, slide,
    pop, type on, word by word), a direction for slides and a duration, one undo
    step per change (`setTextAnimation`, `removeTextAnimation`);
  - the **project inspector** changes the format: shape (16:9, 9:16, 1:1, 4:5, 4:3,
    21:9) keeping the shorter side, or a custom even width and height (each field
    changes its own side only); frame rate (23.976, 24, 25, 29.97, 30, 50, 59.94 or
    60 fps); background colour. Each change is one undo step
    (`setCanvasSize` with optional sides, `setProjectSettings`);
  - the **export dialog** lists 480p, 720p, 1080p, 1440p (2K) and 4K in the
    project's shape, then the fixed presets of another shape only.
- `kadr-engine`: `ExportResolution` (480p to 4K) sizes an export in the project's
  shape, its longer side rounded to an even number; `has_shape_of` accepts a size
  that matches the project's shape to the pixel, and `project_at_export_size` uses
  it (decision record 0080).
- `kadr-core`: `FrameRate::FPS_23_976` and `FrameRate::FPS_59_94`.
- Claude's tools:
  - `set_track` mutes or unmutes, hides or shows a track, in one undo step;
  - `add_text` and `edit_text` take `entry_animation` and `exit_animation`
    (`style`, `direction`, `duration_in_seconds`; `"none"` removes one), and
    `get_clip` and `get_timeline` show them; `add_transition` on a text points to
    them;
  - `export` takes the presets `480p`, `720p`, `1080p`, `1440p` and `4k`.
- No file format change.

### Added (phase 8l: title styling)

- Titles get the styling of modern editors (decision record 0090):
  - an **outline** (colour with transparency, width), a **shadow** (colour, offset,
    softness), a soft **glow** (colour, reach, strength) and a **box** behind the
    lines (colour, padding, rounded corners);
  - **bold**, **italic** and **underline**: the font's own bold and italic faces
    where it has them (Inter's weight axis gives it a real bold), thickened or
    slanted letters otherwise, and the app and Claude are told which;
  - **case** (as typed, UPPERCASE, lowercase, Title Case), shown without changing
    the stored words;
  - **letter spacing** and **line spacing**.
- `kadr-render` draws the effects on the CPU into the text's picture
  (`text_effects.rs`: exact distance transform, three box blurs, rounded box), so the
  GPU and CPU show the same title; a test compares them with every effect at once.
- Subtitle tracks share italics, case, letter spacing, shadow and glow.
- Named looks (decision record 0091): seven built into Kadr (*Soft shadow*, *Bold
  outline*, *Caption box*, *Highlighter*, *Neon*, *Cinematic*, *Pop*) and those the
  user saves, in `title-style-presets.json` in the app's settings folder (never in
  projects). Applying one copies it and keeps the title's words, size and alignment,
  scaling the look's lengths to the size.
- File format 7: older projects open unchanged (every new setting off).
- Desktop app: the inspector's *Style* section under *Text*, with the looks, *Save
  this look…*, the saved looks (delete), B / I / U with what the font provides, case,
  spacing, and each effect with its colour, opacity and settings.
- Claude: `add_text` and `edit_text` take a nested `style` object and a `preset`;
  `list_title_styles` lists the looks; `get_clip` says whether bold and italic use the
  font's faces, and when the font is not installed; `set_subtitle_style` takes italic,
  case, letter spacing, shadow and glow. `kadr-mcp` reads the saved looks next to its
  `--kadr-settings` file.

### Added (phase 8k: sound basics)

- `kadr-core`:
  - **sound fades** on clips (`Clip::sound_fades`, `SoundFades`, up to 60 s each):
    linear, multiplying the volume, kept at the edges by trims, splits and
    `RemoveClipParts`; `SetSoundFades` (decision record 0085);
  - `SetTracksMuted` mutes or unmutes many tracks in one undo step, and
    `Project::track_ids_with_sound` lists the tracks that play sound;
  - `ExtractClipSound` puts a video's sound on an audio track (the lowest one free,
    or a new one) and silences the video, one undo step; a video on an audio track
    shows no picture and takes no transition (decision record 0087);
  - `ScaleClipVolume` multiplies a clip's volume curve, keeping its shape;
  - file format 8 (adds `sound_fades`), migrated from format 7.
- `kadr-engine`:
  - the export and the preview mixers apply sound fades through the shared
    `clip_gain`;
  - `loudness`: EBU R128 / ITU-R BS.1770-4 integrated loudness measured in Rust
    (also on Android), and the volume corrections that bring clips to a target,
    stopping at volume 4 (decision record 0086).
- Desktop app:
  - *Mute all sound* in the timeline's toolbar and the project inspector, one undo
    step; the preview's own volume and mute (preferences only, the export is
    unchanged);
  - the inspector's *Sound* section: *Fade in*, *Fade out*, *Extract audio*,
    *Measure* the loudness and *Normalise to the target*; the project inspector's
    *Normalise every clip*; measures run in the background with progress and
    *Stop*, and apply only to the same, unchanged clips;
  - sound fades drawn as ramps over the clips' waveforms; an extracted sound is a
    sound clip.
- Claude's tools: `set_sound_fades`, `extract_audio`, `set_all_tracks_muted`,
  `measure_loudness` and `normalize_loudness`; `get_clip` shows `sound_fades`, and
  calls a video on an audio track `audio`.

### Added (phase 8n: export formats)

- **HEVC (H.265)** beside H.264 in MP4, about 40 % smaller for the same pictures:
  NVENC, Quick Sync, AMF or VideoToolbox first, then libx265 when the FFmpeg build
  has it; on Android, the phone's HEVC encoder, then `c2.android.hevc.encoder`.
  Tagged `hvc1`, which Apple's players need. Where nothing writes HEVC, the export
  says why before starting (decision record 0100).
- **Quality**: *Smaller file*, *Recommended*, *Higher quality*, *Draft* and a custom
  bit rate from 0.1 to 200 Mb/s, the same bit rates on every backend (CRFs for
  libx264 and libx265); the estimated size follows the codec and the quality.
- **Animated GIF** of the timeline or a part of it (60 s at most): 240, 320 or 480
  pixels on the shorter side, 10, 15, 20 or 25 frames per second, one palette
  learnt from the whole range, ordered dithering, and only the changed part of each
  frame written. Written in Rust, so Android exports GIFs too (decision record
  0101).
- **The sound alone**: M4A (AAC), WAV (16-bit, written in Rust), and MP3 when the
  FFmpeg build has libmp3lame (it is greyed out, with the reason, when not, and on
  Android). **The picture at the playhead** as PNG or JPEG, at any export size
  (decision record 0102).
- The app's export dialog asks what to export first (*Video*, *GIF*, *Sound*,
  *Picture*), and its settings, file extension, estimate and finished message
  follow.
- Claude: `export` takes `format` (or the file's extension), `video_codec`,
  `quality` or `bit_rate_in_megabits_per_second`, the GIF's `gif_size`,
  `frames_per_second` and range, and a picture's `time_in_seconds`; settings that
  do not apply to the format are refused by name. New `get_export_formats` says
  what this computer can write, and why not.
- `kadr-engine`: `export_file` and `FileExport` (video, GIF, sound, picture),
  checked first by `check_file_export`; `kadr-media`: `VideoCodec`,
  `VideoQuality`, `SoundExportSink`, `ExportCapabilities`.

### Added (phase 8m: clip operations)

- **Duplicate a clip** with everything it has: settings, keyframes, colour, LUT,
  speed, volume, effects with their analyses (tracked blurs, stabilisation), with new
  ids, transitions, a title's words and style. The copy goes on the same track, right
  after the original or at the first free place after it; nothing moves (decision
  record 0095). App: Ctrl+D and the clip's menu, on the whole selection. Claude:
  `duplicate_clip`, whose answer says which placement rule applied.
- **Replace a clip's media**: the clip keeps its place, settings and transitions and
  shows another file from its beginning. A shorter file makes the clip shorter;
  tracked blurs and stabilisations, measured on the old pictures, are removed and
  reported (decision record 0096). App: the clip's menu, or a library file dropped
  on a clip with Ctrl held. Claude: `replace_clip_media`.
- **Freeze frame**: a new clip content, `FrozenFrame`, holds one moment of a video.
  Freezing cuts the clip at the playhead, inserts the still and moves the rest of
  the clip, the later clips of its track and the subtitles later; at the clip's end
  it holds the last picture (decision record 0097). The still keeps the clip's look
  at that moment, blurs included. Preview, export (GPU and CPU) and Android draw it
  through the same decoding path. App: the clip's menu (*Freeze frame…*) and an
  inspector section. Claude: `freeze_frame`.
- **Mirror** a clip left to right and top to bottom, in its transform: the cropped
  picture is mirrored around its centre before scale and rotation, the same on the
  GPU and the CPU; crops and blur boxes stay on the same part of the picture
  (decision record 0098). App: the inspector's *Mirror* toggles (*Reset* turns them
  off) and the clip's menu. Claude: `set_transform`'s `flip_horizontally` and
  `flip_vertically`.
- **Delete and close the gap** in the app: Shift+Delete and the clip's menu remove
  the selection and move the later clips of their tracks earlier, subtitle cues
  losing the same moments, as one undo step (`RemoveClipsAndCloseGaps`, decision
  record 0099). Claude's `remove_clip` with `close_gap` uses the same command.
- The clip's menu (right click on a timeline clip), with keyboard navigation.
- File format 9: older projects open unchanged (every clip unmirrored).

### Added (phase 8o: picture)

- **Blend modes** per clip (decision record 0105): multiply, screen, overlay, add,
  darken, lighten, soft light and difference, besides normal, for videos, pictures
  and titles. The W3C's formulas on gamma-encoded colours, mixed by the clip's
  opacity, transparency, keyframes and transitions. The GPU draws a blended layer in
  a pass of its own that reads a copy of the canvas below.
- **Background fill** behind a clip that does not cover the canvas (decision record
  0106): a **blurred**, enlarged copy of the clip (the vertical-video look, blur 0 to
  1, keeping the clip's crop, stabilisation and colour settings) or a **colour**
  (drawn as chosen). It fades and moves with the clip's transitions, and is not drawn
  inside an opaque clip, so a dissolve looks the same with or without it. The
  blurred copy is made small on the CPU and drawn by both renderers; it is mirrored
  with a mirrored clip, and freeze frames take a fill too.
- **Chroma key** (decision record 0107): classic keying by distance in BT.709 chroma,
  with similarity, softness and spill removal; no AI. In the app, the key colour is
  picked on the preview with an eyedropper (Escape leaves it), or typed.
- **More colour settings**: tint (green ↔ magenta), hue (±180°), highlights and
  shadows in the colour adjustment; **sharpening** (an unsharp mask on brightness)
  and a **vignette** (amount and softness, following the clip's window) as effects
  of their own. One documented order for all of a clip's picture effects (decision
  record 0108): blurs, steadying, sharpening, key, colour settings, LUT, vignette,
  opacity, blend mode.
- File format 10: older projects open unchanged (normal blend, no fill, the new
  colour settings neutral).
- Desktop app: the *Colour* section's new settings (its *Reset* removes sharpening
  and the vignette too), a *Blending* section (blend mode, background) and a
  *Chroma key* section (colour, eyedropper, similarity, softness, spill removal).
- Claude: `set_blend_mode`, `set_background_fill`, `set_chroma_key` (with a colour,
  or `pick_color_at` a point of the clip's picture), `set_sharpening`,
  `set_vignette`; `add_color_adjustment` takes `tint`, `hue_in_degrees`,
  `highlights` and `shadows`; `get_clip` shows them all.
- Tests: the GPU matches the CPU for every blend mode, two keys, sharpening and a
  vignette on a transformed layer, the new colour settings, every kind of fill and a
  clip dissolving over its fill; exports check a vertical project's fill, a
  dissolve, a keyed green screen and blend modes on both renderers.

### Added (phase 8q: playing clips backwards and speed curves)

- **Speed curves** (decision record 0115): a video or sound clip's speed can change
  along it, set by speed keyframes (0.1× to 16×, linear, eased or held between
  them), or by five ready-made curves: *montage*, *hero*, *bullet*, *flash in* and
  *flash out*. The moment of the file shown is the exact integral of the speed
  (integers of any size, rounded to a tick once), so the export, the preview, the
  analyses and Android show the same frame. The clip's start stays and its end
  follows its new length; later clips do not move, and a clip that would overlap
  the next one is refused (Claude can move the later clips along).
- **Playing backwards** (decision record 0116): a clip plays backwards with its
  sound, or muted. Frames are read in windows decoded forwards and handed out
  backwards (`ReversedFrameSource`, within a 384 MB budget), around the original
  file or a proxy, with FFmpeg and MediaCodec alike. Transition handles flip.
- Blurs and stabilisation keep following the file's frames, keyframes the clip's
  time, transitions the clip's edges; silence removal and automatic subtitles work
  on the sound as heard.
- Sound along a curve keeps its pitch on both platforms: the Rust WSOLA of
  `kadr-media` (formerly Android's only) follows any mapping
  (`stretch_stereo_along`).
- Sound stretched by the WSOLA (speed curves, and constant speeds on Android)
  plays where the speed puts it: each piece is centred on its moment, where it used
  to come up to 20 ms late at 2× to 3×. It no longer fades in over its first 20 ms
  either: the first piece starts at full level.
- File format 11: older projects open unchanged (every clip forwards, no curve).
- Desktop app: the inspector's *Speed* section gets *Curve* (the ready-made curves,
  and points set one by one) and the direction (*Forwards*, *Backwards*,
  *Backwards, muted*); the timeline shows a rewind badge and a curve's speed range,
  and its thumbnails and waveforms follow the curve.
- Claude: `set_speed_curve` (a preset, points or `remove`) and
  `set_clip_direction`; `get_clip` and `get_timeline` give a clip's `speed_curve`
  and `direction`.
- `scripts/run-android-tests.ps1` copies one test program to the device at a time:
  the engine's debug test programs (about 250 MB each) no longer fit in an
  emulator's data partition together.

### Added (phase 8p: audio effects and rhythm)

- `kadr-media`: `sound_processing`, sound processed in plain Rust on every
  platform: windowed-sinc resampling (and stretching to an exact length), WSOLA
  time stretching, a pitch shift keeping the length, an RBJ equaliser with
  fourth-order cuts, an echo and a Freeverb reverb; the MediaCodec backend uses
  the same resampler and WSOLA.
- `kadr-core`:
  - sound effects on clips with sound (`Equalizer`, `Echo`, `Reverb`,
    `PitchShift`), one of each, and five voice presets; `SetSoundEffects`
    (decision record 0110);
  - `MediaSegment::keeps_pitch` and `SetSpeedKeepsPitch`: a speed whose pitch
    follows it, like a tape (decision record 0111);
  - beat markers on clips, in source time (`Clip::beat_markers`,
    `SetBeatMarkers`; decision record 0112);
  - file format 12, migrated from format 11.
- `kadr-vision`: `beat_detection`, beats by spectral flux, a tempo from its
  autocorrelation and dynamic programming (no AI).
- `kadr-engine`:
  - one clip sound recipe (`clip_sound.rs`) for the export, the preview's mixer
    and the loudness measure: decoding, then playing backwards, a speed curve
    (8q) or the pitch choice, then the effects, the same everywhere, Android
    included; a speed curve always keeps the pitch;
  - `beat_analysis`: a clip's beats, and whether a result still fits the clip.
- Desktop app:
  - the inspector's *Sound effects* section (voice presets, each effect with its
    settings, turned off or removed) and *Beats* section (detected in the
    background with progress and *Stop*), and *Keep the pitch* in *Speed*;
  - beat markers drawn on the timeline's clips, with a tempo badge; dragged
    edges snap to them. They follow speed changes, speed curves and clips
    played backwards.
- Claude's tools: `set_sound_effects`, `detect_beats`, `get_beats` and
  `remove_beats`, and `keeps_pitch` in `set_clip_speed`; `get_clip` shows the
  sound effects, `pitch_follows_speed` and the beats.

### Added (desktop: full screen, inspector tabs, export frame rate)

- The preview in **full screen**: the ⛶ button in the transport bar or F; the
  preview covers the window and the window the screen, Escape (or going back to
  the projects) leaves it.
- The clip inspector groups its sections in **tabs** (*Text*, *Picture*, *Sound*,
  *Speed*, *Colour*, *Transitions*, *Stabilise*, *Blur*, only those the clip has)
  instead of one long column. The tab chosen stays from one clip to the next; a
  new title opens on *Text*, the blur tool and *Next moment to check* on *Blur*.
  Hidden tabs keep working (a loudness measure goes on).
- The export dialog chooses the video's **frames per second** (*As the project*,
  or 23.976 to 60) for that export only; the size estimate follows it. With *4K*
  in a vertical project's shape, a phone's 2160 × 3840 at 60 fps is one choice of
  each. `kadr-app-backend`'s `ExportSettings` takes an optional `frame_rate`.

### Added (blur by hand: boxes and stretches without blur, decision 0130)

- In the clip's *Blur* tab, the **box at the playhead** (centre X, Y, width and
  height in the video's pixels): typing a value places it **by hand** on that
  frame. Around it the followed path is shifted towards it, up to the next box
  or correction, with no new analysis. Dragging a box on the preview offers
  **Place here** beside **Correct from here**. Boxes placed by hand show as dots
  on the clip in the timeline, with ‹ › to go from one to the next and **Remove
  this box**.
- **Remove the blur from here** / **Blur again from here**, and **Remove the blur
  where the face is lost**: where the face has left the picture, the blur hides
  nothing. Those stretches show as a dashed line on the clip, are no longer
  moments to check (for Claude's `get_blur_status` too), and are undoable.
- File format 13: `TrackedBlur` has `hand_placed_boxes` and `off_stretches`
  (left out of the file when empty; format 12 files open unchanged). A
  correction removes a box placed by hand on its own frame.

### Fixed

- Videos whose frame times are stored in rounded microseconds (phone apps'
  files, CapCut's `lv_0_…` exports) were exported with one frame in three
  repeating the one before it, and looked jerky: at 30 fps, frame 2 is stored at
  66 667 µs, a third of a microsecond after its exact time, so the FFmpeg backend
  showed frame 1 there. A decoded frame's time is now put back on the file's
  nominal frame grid when it is within one stream unit of it
  (`frame_time_on_grid`). The preview, proxies, thumbnails, blur and
  stabilisation analyses, and Claude's pictures read frames the same way.
- A title or subtitle in a half-transparent colour was drawn opaque: `cosmic-text`
  gives mask glyphs the colour without its alpha, which is now applied (phase 8l).
- Videos filmed with a phone held vertically were shown lying on their side: the
  rotation written in the file is now applied as pictures are decoded, in the
  preview, thumbnails, proxies, exports, blurs and Claude's pictures (decision record
  0070). Projects saved before are corrected when they are opened (sizes, crops and
  blur regions), and proxies are remade. A clip turned by hand to compensate must be
  turned back.
- Desktop inspector, *Blur* section: two quick changes (a wider margin, then the
  rectangle shape, before the first answer arrived) undid each other. Blur
  changes now name only the settings they change, like the other settings since
  #18.
- Desktop inspector: two quick changes to the same clip could make the second undo
  the first. New words typed in a title, then a click on an alignment button before
  the first answer arrived, brought the old words back; the same could happen to
  the font, size and colour of a title, to the colour settings and to the crop.
  Crop, colour and text requests now name only what changes, and the back end
  keeps the rest as the project has it.
- Desktop app: edits, undo and redo are sent one at a time, in order. Two requests
  sent together could be applied in either order (left then right alignment could
  end up left), and an undo pressed right after a change could be ignored.
- Desktop inspector: words being typed in a title were replaced by the saved words
  when the answer to an earlier change (a font size, say) arrived.
- Blur tool: on a clip that already had a blur, every box drawn for a second face
  was "too small to follow" and *Blur and follow* stayed disabled until the
  playhead moved.
- Timeline: two blurs of one clip unsure from the same moment (both faces lost at a
  cut, or both cut back to the start of a split clip) made the timeline miss its
  update.
- Desktop inspector, *Blur* section: a strength or margin being typed, or a mask
  colour being picked, when the inspector closed was lost or sent to another clip.
- Blur notice: after a correction, it counted moments to check in parts of the video
  the clip's cut leaves out, which the timeline, the inspector and **Shift+B** could
  not find.
- Blur tool: going home or opening another project left the analysis running. The
  next project showed *Following…* with its blur buttons busy, then the tool came
  back with the old project's clip and box. The analysis now stops and the tool
  closes.
- Blur, export: under a neighbour's transition, where the clip is drawn past its
  cut, the blur stayed frozen on the clip's last (or first) frame, and a moving face
  could show. The analysis now follows the clip through what those transitions show.
- Blur, preview: during a slide or zoom transition, boxes were drawn away from the
  face, and a box drawn there was stored at other pixels, so tracking started on the
  wrong spot.
- Claude's `blur_region`: an analysis that ended after its clip was split or had its
  silences removed blurred the first piece only, while the status said finished.
  The result is now refused, and Claude is asked to analyse the clip and its pieces
  again.
- Claude's `blur_region`: renaming the project or saving it under another name during
  an analysis threw the result away, with a false "the project was closed".
- Claude's `blur_region`: opening the same project file again during an analysis let
  the result through in the old pictures' pixels, although the reopening may have
  turned a phone video upright. The result now follows the project's opening (kept
  by a rename, new on a reopening), not its file.
- Claude's `blur_region` and `stabilize_clip` in file mode: an analysis started
  before the app opened the project kept being written to the file behind the app's
  back, and the app's next save erased it. `kadr-mcp` now stops it when calls go to
  the app, and the answer asks Claude to start it again there.
- Desktop app: after the user opened another project, Claude's next calls, made with
  clip ids read on the first one, changed the new project without Claude knowing.
  A change is now refused once, naming the project now open. The window's own edits,
  undo and redo made on a project Claude has just replaced are refused too.
- Desktop app: the *Undo* of Claude's notice undid whatever step was last, such as
  the user's own edit made after the notice. It now undoes only Claude's step, and
  hides once another step is on top.
- `kadr-mcp`: when the app closed and its project could not be reopened from its file
  (outside the allowed folders, for example), Claude's next call changed an older
  project `kadr-mcp` still had open. No project is open then, and Claude is told why.
- `kadr-mcp`, file mode: `save_project` wrote an old copy over a project file the app
  had saved meanwhile, and `export`, `get_frame` and the other reading tools used
  that old copy. They now refuse, and Claude is asked to reopen the file.
- Subtitles: an `.srt` dropped on the home screen with a vertical phone video kept
  the landscape style, so a vertical export put every cue where the buttons of
  TikTok, Reels and Shorts cover it.
- Desktop inspector, subtitles: a colour picked as the inspector closed was lost, or
  copied another track's opacity (a 70 % box became opaque).
- `.srt` import: a cue whose words contain an arrow (*Paris --> Lyon*) failed the whole
  import, including `.srt` files Kadr had exported itself. Every `.srt` Kadr writes
  now reads back with the same words.
- `.srt` import: a huge hours field crashed debug builds and gave a wrong time in
  release builds; it is now refused ("this time is too large").
- Proxies: a heavy video with transparency (ProRes 4444, QuickTime Animation, PNG in
  MOV) got an opaque proxy, and the preview hid the tracks under it. Such videos now
  get no proxy, and older proxies are made again.
- Proxies: RGB videos (screen recordings, PNG or QuickTime Animation) showed shifted
  colours in the preview (pure green as about (0, 216, 0)). Their proxies now use the
  export's BT.709 conversion.
- Desktop inspector, keyframes: a value typed for an animated setting was keyed
  where the next click went (the keyframe lane or the ruler), not at the moment it
  was typed for.
- *Remove silences* dialog: when the clip moved while it was open (Claude's change,
  an undo), *Remove* could send the cuts found for its old place and cut speech.
- Timeline: the speed badge read "2Ã—" instead of "2×".
- Claude's link to the app: after the app restarted, or when calls moved from the
  project file to the app, the app could not tell that Claude's previous calls had
  worked on another project, and Claude's next change landed on the project the
  window shows without a word. Each request now names the project of Claude's
  previous calls, and the app refuses the first change on another one, naming it.
- Claude's link to the app: a pipe that could not be opened (access denied, or busy
  for longer than a short wait) made every call fail, the app closed or not. Nothing
  was sent then, so the call now runs on the project file, and Claude is told.
- Claude's link to the app: with no key file (an older app, or the file deleted while
  the app runs), `kadr-mcp` took an open app for a closed one and wrote the project
  file behind its back. A program listening without a key file now gets nothing, and
  the call runs on the file with a note for Claude, as for a program that cannot
  prove itself.
- Claude's link to the app: a client that connected and sent nothing held the app's
  listener forever, and one failed connection stopped the app listening for Claude
  until it restarted. The challenge and the request now have a 5-second limit, and
  the app keeps listening after a failed connection.
- Claude's link to the app on Linux and macOS: connecting to the socket was outside
  the time limit, so a stuck socket could hang Claude's call.
- `kadr-mcp`, file mode: once a program had been seen listening where the app does,
  a finished blur waited for Claude's next call even after that program was gone. The
  address is now asked again every 15 seconds, and the blur is written once nothing
  listens there.
- Blur, in the app and with Claude's `blur_region`, when the clip changed during the
  analysis: the app's blur tool added the result to a clip cut or trimmed meanwhile
  (in the app or by Claude), on its first piece only, and the face showed in the
  others; and to a clip that now showed more of its video under a transition, whose
  new frames were never analysed. `blur_region` refused those, but also any other
  change of the transitions beside its clip, one removed included, although the
  analysis still covered everything the clip showed. Both now refuse a clip cut or
  trimmed, asking to draw the box again on each piece, and a clip showing more of
  its video than was analysed, past its cuts under the transitions of the clips
  touching it: the transition at the cut after it (held by the next clip's start)
  added or made longer, the clip sped up or moved next to one, or a neighbour
  shorter than its two transitions changed (its other transition removed or
  shortened, it made longer or cut into pieces) so that the one at this clip's cut
  is drawn longer. A transition at its edges removed or shortened, and one added
  at its own start, which shows the clip before it, keep the result.
  `blur_region`'s description, which said only cutting the clip mattered, now
  lists the changes to avoid, and the app's message says the same.
- Blur: where the tracker was unsure under the transition of a neighbouring clip,
  past the clip's cut, nothing was reported (Claude's ranges to check, the timeline's
  stripes, the notice and the inspector's count), and neither `get_frame`,
  `blur_region` nor the app's preview could reach those moments to correct them.
  They are now reported where they show on the timeline (striped at the clip's edge
  in the app), and can be looked at and corrected there.
- Desktop app: a value committed by an inspector field as the inspector closed,
  after Claude opened another project, was sent with the new project's identity and
  changed the clip of the same id there. Inspectors, keyframe and clip drags now
  name the project they were made on, which the back end checks.
- Desktop app: choosing a LUT file was not tied to its project: a file picked while
  Claude opened another project went to that project's clip of the same id. The
  choice now names its project, checked before the file is read and before the edit.
- Stabilisation in the app: going home or opening another project (by hand or by
  Claude) left the analysis running. The next project's clip of the same id showed
  its progress with *Stop*, the other clips' *Stabilise* stayed disabled, and its end
  showed an error over that project. The analysis now stops, like the blur's, and is
  forgotten.
- In the app, opening or closing a project stopped its analyses before replacing
  it. A blur, stabilisation or transcription started in that instant still saw the
  old project, so it ran to its end for nothing. The project is now replaced
  first, then its analyses are stopped, as Claude's changes already did.
- Stabilisation in the app: an analysis that ended after its clip was split or had
  its silences removed (in the app or by Claude) steadied the first piece only,
  while the notice said the clip was stabilised. The result is now refused with a
  message asking to stabilise the clip and each piece again, as the blur tool does.
  A clip only trimmed meanwhile is refused too, as a trim cannot be told from a cut,
  and the message says so. A transition changed beside the clip meanwhile still
  lets it through.
- Desktop inspector, *Transitions* and *Stabilise* sections: a transition duration or
  a smoothing being typed when Claude opened another project was sent to that
  project's clip of the same id (a fade-in appeared there, or its smoothing
  changed). These sections now name the project they were made on, like the other
  inspector sections.
- Claude's `stabilize_clip`: an analysis was matched to its project by file path. A
  project renamed or saved under another name meanwhile lost the result, with a
  false "was closed" reason, while the same file closed and opened again got it,
  even if the reopened project differed. The result now goes to the same opening of
  the project, as a blur's does.
- Claude's `stabilize_clip`: an analysis that ended after its clip was split or had
  its silences removed steadied the first piece only, while Claude was told the clip
  was stabilised. The result is now refused, asking Claude to stabilise the clip and
  every piece cut from it again (with `analyse_again` when the clip already had a
  stabilisation, which the pieces keep), and the tool's description says not to cut
  or trim the clip while it is analysed. A clip only trimmed meanwhile is refused
  too, as a trim cannot be told from a cut. A video described again, or a clip moved
  to an audio track, is refused with its own reason. A transition changed beside the
  clip meanwhile still lets it through, as in the app.
- Claude's `get_stabilization_status`: the moments where the camera's motion could
  not be followed under the transition of a neighbouring clip, past the clip's cut,
  were left out (and one across the cut was cut short), while the app listed them.
  Claude now gets the same moments as the app.
- Blur under a transition past the end of a file: where the transition of the next
  clip shows a clip past the end of its file, the renderer holds the file's last
  frame (with its blur), but the blur's boxes vanished from the preview, Claude's
  `get_frame` and `blur_region` with that clip's id were refused there, and an
  unsure last frame was reported only up to the cut. These moments now map to the
  held last frame (and before a file's beginning, to its held first frame), like the
  renderer, so the boxes show, Claude can look and correct there, and the moments
  to check go on under the transition.
- Stabilisation under transitions: the analysis measured the clip's own part of its
  file plus a second, and the coverage checks looked at that part only, while the
  renderer also steadies the frames the transitions of the neighbouring clips show
  past its cuts. A transition longer than a second (or a shorter one on a sped-up
  clip) showed shaky frames there, each given the last analysed frame's
  correction, while the inspector, the export and Claude's `covers_whole_clip` said
  the clip was covered. The analysis now measures what the clip shows, those frames
  included, plus a second, and a transition set or made longer past it afterwards
  makes the clip "not covered", in the app and for Claude, so it is analysed again.
- Correcting a blur past its analysis: a correction runs on to the end of what the
  clip shows, but where the blur had never been analysed (frames a transition set
  afterwards shows), its held last box counted as the old track's answer, with the
  last sample's confidence. A new analysis less sure than that was thrown away and
  the box stayed where the face had been. Frames before a blur's first sample or
  after its last one now take the new analysis.
- Blur frames never analysed: a transition set or made longer afterwards at the cut
  after a blurred clip (or the clip made longer) shows frames the blur never
  analysed, where it holds its first or last box whatever the face does, yet the
  timeline, the tracking card and Claude's `ranges_to_check` only listed the
  tracker's own unsure stretches, so those frames looked checked. They are now
  listed as lost moments to check, in the app and for Claude, until a correction
  there analyses them. The file format is unchanged: the list is computed when
  shown.
- Desktop app, *Stabilise* and *Blur and follow*: the request did not name its
  project. A click that waited while Claude opened another project started the
  analysis on that project's clip of the same id; the window, now on the new project,
  ignored its progress, and the stabilisation or blur landed there unannounced. Both
  now name the project they were made on, and are refused when another one is open,
  as edits are.
- Desktop app, the *Undo* of the "Clip stabilised" and "Face blurred" notices: it
  undid whatever step was last when it was clicked, in whatever project was shown.
  Within the notice's 8 s, an edit made after the stabilisation or blur (by the
  person or by Claude) was undone instead and the stabilisation or blur stayed, and
  after Claude opened another project, that project's last step was undone. The
  button now undoes that step only, and disappears once another step is on top or
  another project is open, like the Undo of Claude's notices.
- Claude's `stabilize_clip`, and `blur_region` correcting a blur: while an analysis
  ran, a clip of the same id in another project, or in the same file opened again,
  was refused as "still stabilising" (or its blur of the same id as "still
  correcting"). That analysis could only fail there ("closed or opened again"), so
  Claude had to cancel it first. Only the same clip of the same opening is refused
  now.
- Blur frames never analysed, in the picture: the timeline and Claude listed them
  as lost, but the preview drew the box there solid, as sure as the blur's last
  analysed frame, and the render (export, preview, Claude's pictures) hid them with
  the normal margin. They are now drawn dashed with ⚠ and hidden with the wider
  margin, as every lost frame is. A time inside the last analysed frame is still
  that frame.
- Claude's view of a clip (`get_clip`, and the answers of the tools that change a
  clip) gave a tracked blur's `tracked_frame_count`, `uncertain_frame_count` and
  `lost_frame_count` from its stored samples: a simplified stretch counted as a
  sample or two, and frames the blur never analysed counted nowhere, so a blur that
  `get_blur_status` listed with a lost range showed 0 lost frames. They now count
  the frames the clip shows, as `get_blur_status` lists them.
- Desktop app, the tooltip of a red band on a blurred clip said "the tracker lost
  the region" (in French "zone perdue") for frames the blur never analysed, which
  the tracker never looked at. Those bands now say that the blur covers frames it
  never analysed, shown since by a transition or a longer clip, where its box
  stays put. A band joining such frames to a stretch where the tracker was unsure
  at the end (or start) of what it analysed names both, rather than say the blur
  never analysed any of it; one whose clip, trimmed since, shows only the frames
  never analysed says so alone.
- Claude's `add_transition`, `add_transitions_at_cuts` and `remove_transitions`:
  a transition set or made longer at the cut after a blurred clip made the blur
  show frames it never analysed, where its box stays put whatever the face does,
  but the answer only spoke of the transition. Claude learnt it only by asking
  `get_blur_status`. The answer now names each such blur and clip, with where those
  frames are on the timeline, and says to look there with `get_frame` and correct
  the blur with `blur_region`.
- Desktop app, transitions: a transition set or made longer at the cut after a
  blurred clip made its blur show frames it never analysed, with only "Transition
  put at 1 cut(s)" to say so, or nothing for a single edge. The red stretch appeared
  on the clip unannounced. A notification now names each such blur ("Blur 2 of
  “interview.mp4”") and points to the red stretches and Shift+B. The next one
  about the same blurs replaces it, so stepping a transition's length with the
  arrow keys shows one card, not one per step pushing the others out; one about
  other blurs shows beside it.
- Export: a tracked blur showing frames it never analysed (after a transition set
  or made longer at the cut after its clip, or a longer clip) was exported without a
  word, its box held still over those frames, while a stabilisation in the same
  case was reported. The export's warnings, shown by the app and Claude, now name
  the clip and blur and where those frames are on the timeline.
- Claude's `transcribe_speech`: a transcription was matched to its project by file
  path. A project renamed or saved under another name meanwhile lost its cues, with
  a false "was closed" reason, while the same file closed and opened again got them,
  in place of the cues of a track of that other opening. The cues now go to the
  same opening of the project, as a blur's and a stabilisation's results do.
- Claude's `transcribe_speech` in file mode: a transcription started before calls
  went to the app was not stopped with the blurs and stabilisations. It kept
  recognising for minutes, competing with any transcription Claude started in the
  app, Claude was told nothing of it, and the app answered that `speech-1` did not
  exist. Once the app closed, its cues could still land in the file. `kadr-mcp` now
  stops it too, names it in the first answer from the app, and asks Claude to call
  `transcribe_speech` again there.
- Desktop app, *Automatic subtitles…*: when Claude opened another project during a
  transcription, the dialog stayed open and the transcription went on. Its cues were
  then refused with a false "the timeline changed", or, when the sound of the
  project now shown was laid out the same (the same file opened again, a copy saved
  under another name), added to it, in place of the cues of its track of the same
  id if a track's cues were to be replaced. The transcription now stops with the
  blur and the stabilisation when the project is closed or replaced, and the dialog
  closes.
- Desktop app, *Automatic subtitles…*: the transcription and the adding of its cues
  named no project. A start that waited while Claude opened another project
  transcribed that one, and cues that reached the back end after Claude opened
  another project (before the window heard of it) went there when its sound was
  laid out the same. Both now carry the project's opening, like edits, and are
  refused with "Another project was opened before this change reached it" once
  another project is open.
- Automatic subtitles, in the app and with Claude's `transcribe_speech`: the check
  that the sound heard had not moved compared clips and media by id only. After an
  undo of the clip and its import during a transcription, another take put in the
  same place, with the same length, got the same ids back, and received the first
  take's words. The check now compares each clip's file too.
- Claude's `transcribe_speech`: a transcription still running on a project closed or
  opened again since (in the app, or with `open_project`) refused every new one with
  "wait for it", although its cues could never be added: Claude waited minutes for
  it to fail. The refusal now says so, and to cancel it with `cancel_transcription`.
- Automatic subtitles, in the app, with Claude's `transcribe_speech` and with
  `kadr-cli transcribe`: a model download stopped (*Stop*, the project closed or
  replaced, Claude's calls gone to the app) or cut by the network threw away what
  it had received. A transcription stopped because Claude opened another project,
  or because the Kadr app opened, downloaded up to 574 MB again from zero. What was
  received is now kept, and the next download of that model continues it (an HTTP
  `Range` request; a server that ignores it sends the whole file again); a file
  that is not the model is still deleted, and so is what was kept once nothing
  will continue it: its model put in place another way (by another Kadr program,
  or by hand), or nothing written to it for 30 days (a download stopped for
  another model). Two downloads of the same model, in the app for its dialog and
  for Claude, or in the app and `kadr-mcp`, never write it together: the second
  waits a few seconds, then says the model is already being downloaded (in the
  app, a message of its own rather than "check the internet connection"). A
  download stopped while the server is slow to answer lets go of the model at
  once, so *Stop* then *Download and start* again on a slow connection starts the
  download again rather than failing.
- Claude's `transcribe_speech`: its description named only some of the changes
  that make a transcription add no cue (moving, cutting, adding or removing clips
  with sound, and `open_project`). Claude could trim a clip or change its speed
  meanwhile, or call `create_project`, and lose minutes of transcription. It now
  names them all, as the check compares them: clips with sound moved, cut,
  trimmed, added, removed or given another speed, a track holding some muted or
  unmuted (also by the user in the app), undo and redo of such changes, and
  `open_project` or `create_project`. The failure names trims, speeds and mutes too.
  Subtitles may change meanwhile, except the track given as `track_id`, which the
  description now names: removing it makes the task fail, and its cues over the
  range are replaced when the task ends, edits made meanwhile included.
- Desktop app, the *Undo* of the notices announcing the user's own edits ("Clips
  deleted", "Silences shortened", the project format set by the first video,
  "Transition put at N cut(s)", subtitles imported or made from the speech): it
  undid whatever step was last when it was clicked, in whatever project was shown.
  Within the notice's 8 s, a change Claude made meanwhile was undone instead and
  the edit stayed, and after Claude opened another project, that project's last
  step was undone. The button now undoes that edit only, and disappears once
  another step is on top or another project is open, like the Undo of Claude's
  notices.
- Continuous integration: the desktop app's unit tests sometimes crashed on
  Linux after every test had passed (SIGSEGV or SIGABRT), failing the job. Their
  preview threads were still opening the software GPU when the test program
  exited. Tests now preview with the CPU, and the preview and thumbnail threads
  are waited for when the app's state is dropped.

### Security

- Claude's link to the app: while the app was closed, a program of another account
  on the same computer could take the app's pipe name and receive Claude's calls
  (file paths, texts, allowed folders), answer them, or hold them. `kadr-mcp` now
  sends nothing until the app proves itself with a key only the user can read
  (`claude-link.key` in the app's local data folder, an HMAC-SHA-256 challenge), and
  otherwise works on the project file with a note for Claude. Nothing to configure,
  but `kadr-mcp` and the app must be updated together (link protocol 2). Decision
  record 0071.

### Added (phase 9a: Android build)

- `kadr-engine`: the media backend is chosen with Cargo features. `ffmpeg` (desktop)
  stays on by default; Android builds use `--no-default-features`, without FFmpeg.
  Desktop builds are unchanged.
- `kadr_engine::create_platform_media_backend()`: the media backend the build was made
  with, so interfaces never name one.
- `kadr-core`, `kadr-vision`, `kadr-render` and `kadr-engine` build for Android
  phones (`aarch64-linux-android`, Android 9 / API 28 and later) with `cargo ndk`; a
  CI job checks it (not a required check).
- `kadr-engine`: speech recognition (the automatic subtitles, whisper.cpp) is the
  `speech` feature, on by default. Android builds leave it out for now, since
  whisper.cpp does not build for Android as is; `kadr-tools`, `kadr-cli` and the
  desktop app ask for it by name. Desktop builds are unchanged.
- CI's Linux "Build, lint, test and docs" job also lints, documents and unit-tests
  the engine without its default features, as Android builds it.
- `docs/android.md`: toolchain set-up, build commands, what works and what is left,
  and what speech recognition on Android would need.
- Decision records 0040 (media backend features), 0041 (minimum Android version) and
  0043 (speech recognition as an engine feature).

### Fixed (phase 9a: Android build)

- `cargo doc` without FFmpeg failed on a link to `FfmpegBackend` in `kadr-media`.

### Added (phase 9b: MediaCodec on Android)

- `kadr-media`'s MediaCodec backend runs on Android and passes its device tests on
  the Android 16 emulator: probing, every frame read back exactly in order and out of
  order (B-frames included), sound at the exact length and at 2× with beeps in
  place, H.264 and AAC export, NTSC frame rates, still pictures, and files written by
  the desktop backend.
- Phone videos are turned upright right after decoding on Android too (decision
  record 0070), from the file's `rotation-degrees`.
- `kadr_engine::create_platform_media_backend()` gives the MediaCodec backend in
  Android builds with the `mediacodec` feature.
- `scripts/run-android-tests.ps1` picks the device (`-Serial`), the crates
  (`-Packages`) and test arguments (`-TestArguments`), and builds optimised test
  programs for measurements (`-Release`). 1080p on the emulator: 106 frames per
  second encoded, 153 decoded and converted.
- CI's Android job builds, lints, documents and links the MediaCodec backend and its
  device tests, and runs its arithmetic's tests on the host. It runs no emulator.
- `docs/android.md`: running the tests on the emulator or a phone; decision record
  0042: what the first runs taught.

### Fixed (phase 9b: MediaCodec on Android)

- MediaCodec export: every H.264 encoder was refused on Android 10 and later (Codec 2
  names its input layout in `android._color-format`, not in `image-data`).
- MediaCodec export: the sound played 43 ms late (the AAC encoder's unreported
  2048-sample delay); the priming is now written as an MP4 edit list on Android 11
  and later. Android 9 and 10's MP4 writer would stop the app on such samples
  before zero: there the priming frames are left out instead, and a negative time
  is refused with an error rather than reaching the writer.
- MediaCodec decoding: a sound whose first samples an edit list moves before zero
  (every FFmpeg-made AAC file) was silent when read from its start.
- MediaCodec decoding: a range of a low-rate AAC sound (16 kHz from Android's
  encoder, 8 kHz from FFmpeg's) lost up to 28 ms of its start to silence, since the
  decoder drops the encoder's delay (128 ms there) again after a jump. Reading now
  starts that much earlier.
- MediaCodec probing: a video with B-frames measured 29.016 fps instead of 30, and a
  MediaCodec export's duration was 64 ms too long.
- Text layers on Android were all drawn in Inter: the system fonts were not loaded.
- Device tests: the check of a desktop-made video (B-frames, FFmpeg's edit list)
  passed as skipped when `scripts/run-android-tests.ps1` could not write the video.
  The script now stops then (unless `-WithoutDesktopMadeVideo`), and sets
  `KADR_REQUIRE_DESKTOP_MADE_VIDEO` so the test fails if the video is missing.

### Added (phase 9c: Tauri Android trial)

- `apps/mobile`: the start of Kadr's mobile app (`org.kadr.mobile`, Android 9 / API
  28 and later), a Tauri 2 app with a touch-first Svelte front end and a Rust back
  end, the crate `kadr-mobile` (a workspace member). Today it is the phase 9 trial:
  it opens a video of its folder as a one-clip project and shows the engine's
  preview frames (MediaCodec on Android, FFmpeg on a computer), drawn with WebGL
  from their YUV planes, with play/pause at the clip's frame rate, a scrub bar
  dragged with a finger, a timeline strip that zooms with a two-finger pinch, and
  light and dark themes following the system. `gen/android`, the Android project
  Tauri generated, is in the repository.
- Preview frames reach the front end as raw bytes with the engine's own timings in
  front (`timed_frame.rs`), so the front end tells the engine's time from the
  transfer's.
- A measurement (the *Measure* button, a `measure-request.json` a script leaves in
  the app's folder, or `window.kadrTrial.measure` through Chrome DevTools): playback
  of a fixed number of frames at the clip's frame rate and scrubbing to scattered
  times, at the preview area's size in device pixels and at half of it, with every
  frame's engine time, round trip split into the request's and the answer's legs
  (both sides read the device's clock), bytes, WebGL upload and draw timed to the
  GPU's completion with a fence, display interval and the cost Tauri adds,
  summarised as median, 95th percentile, maximum, frame rate reached and frames on
  time, late and skipped, with the start's steps. Each report gives a verdict per
  preview size against pass criteria set after a first exploratory round and
  before the recorded ones (`passCriteria.ts`, docs/android.md, "Pass criteria"),
  and says apart whether playback and scrubbing alone are smooth: the cost Tauri
  adds is each frame's delay, which failed even on Windows with every frame on
  time. Reports are saved in the app's folder and logged (`adb logcat -s Kadr`); a
  measurement that fails is logged and leaves a `.failed` file with the reason.
- Preview frames can also be fetched from the app's own URI scheme, `kadr-frame`
  (`frame_protocol.rs`): one request instead of `invoke`'s `postMessage`, `eval`
  and fetch on Android. Faster on the emulator, it is the default transport;
  measurements can choose either.
- `scripts/run-android-trial.ps1`: builds the APK with optimised Rust, signs it with
  the debug key (a trial APK only), installs it, copies test videos (made with
  FFmpeg if none are given), runs the measurement and prints the report: the same
  command on the emulator and on a phone. Each video is measured at 2, 3 and 4
  frames asked ahead (`-FramesAhead`), several times from a cold start (`-Runs`, 3
  by default), with 100 scrubbing jumps per size, through either transport
  (`-Transport`), with a pause between measurements (`-CoolDownSeconds`) and the
  order reversed every other run; the script adds the cold start to the first
  frame drawn, the memory of the app and of the web view's renderer (PSS), the
  installed APK size and the device's thermal status, temperatures and processor
  frequency caps before and after, and ends with a table of every measurement
  against the pass criteria. A measurement that fails in the app is reported at
  once and the script goes on. On Windows without Developer Mode, where Tauri's
  CLI cannot link the Rust library into the Android project, it finishes the build
  itself. The app keeps the screen on while it is shown.
- Measured on the API 36 emulator (docs/android.md, "Measurements"): three runs of
  two videos for each of three variants (`invoke`, the frame protocol, the frame
  protocol with three frames ahead), and no pass criterion was met in any run. At
  the preview area's size playback reached 11 to 22 of 30 fps and the cost Tauri
  adds was 92 to 235 ms (p95) in playback, 28 to 92 ms alone, against 10 ms: the
  frame's bytes crossing the web view cost about 3 ms + 15 ms per MB alone, two to
  three times that in playback. The engine alone also misses on the emulator. The
  same app on Windows (release, WebView2, GPU renderer) plays 30 of 30 fps and
  scrubs within 150 ms, with Tauri's cost at 11 to 25 ms. A second round after a
  review (2026-12-10, 2, 3 and 4 frames ahead, 100 jumps) met no criterion either:
  the engine limits playback on the emulator at every depth, and a frame's
  transfer cost a third of the first round's per byte (about 1.7 ms + 4.8 ms per
  MB alone). Letting the web view drop the drawing buffer and updating textures
  with `texSubImage2D` made drawing slower there and was not kept. Decision 0044
  lays out the options; the phone run decided (below).
- Measured on the owner's phone (Samsung Galaxy S26 Ultra, Android 17, 2026-12-10;
  docs/android.md, "On a phone"): playback is smooth at 2, 3 and 4 frames ahead
  (30 of 30 fps, every frame on time, for both videos and both sizes), and a
  frame's bytes cost about 1.5 ms + 1.4 ms per MB. Scrubbing takes 370 to 390 ms
  (p95) because the engine's jumps through MediaCodec take 355 to 374 ms (p95).
  The app starts in 0.4 to 0.7 s, and the phone stayed at thermal status 0 (no
  throttling) through six one-minute measurements.
- The desktop front end's frame decoder reads a frame that starts further into a
  buffer (`decodeYuvFrame(buffer, byteOffset)`), for the mobile app's timed frames.
- CI's "Desktop front end" job also type-checks, tests and builds the mobile app's
  front end, and the Android job builds and lints `kadr-mobile` for
  `aarch64-linux-android`. No APK is built in CI.
- `kadr-engine` is now declared in the workspace without its default features:
  every crate names the ones it needs (`ffmpeg`, `speech`, or `mediacodec`).
- `docs/android.md`: "Tauri app (trial)", with "Measuring", "Pass criteria" and
  "Measurements".
- Decision 0044, accepted by the owner on 2026-12-11 after the phone run: the
  mobile interface stays in Tauri, with the preview's frames through the web view;
  Android needs faster jumps (proxies with MediaCodec first) before scrubbing is
  smooth.

### Added (phase 9d: the engine's tests on Android)

- `kadr-engine`'s tests run on Android with the MediaCodec backend (decision record
  0045), and pass on the Android 16 emulator: exports with cuts, a speed change
  and music in sync, text, subtitles, transitions, colour effects and LUTs; the
  tracked blur's analysis, correction, debug video and blurred export;
  stabilisation; silence removal; the preview, thumbnails and waveforms; a phone
  video's rotation. The tests write their videos on the device with its own
  encoders. Proxies (made by FFmpeg only) and automatic subtitles (no speech
  recognition on Android yet) stay desktop tests.
- `scripts/run-android-tests.ps1` runs `kadr-engine`'s tests too (one of its
  default crates); CI's Android job lints and links them. `-KeepExportsIn <folder>`
  brings back the files some tests export on the device (`KADR_KEEP_TEST_EXPORTS`),
  to check them on the computer with FFmpeg.
- Engine tests: a tracked region blurred in the export (tracking, then the blur
  on the exported pictures), and a phone video exported upright.
- MediaCodec backend: `describe_video_stream` (codec, upright size, orientation,
  frame rate, bit depth and colour detail from the track's profile, bit rate;
  still pictures with their transparency). Opening an old project on Android
  turns its sideways phone videos upright, as on the desktop.
- The `track_video` and `stabilize_video` examples use the platform's media
  backend, so they can measure on a phone too.
- Decision record 0045 (the engine's tests run with the platform's backend).

### Fixed (phase 9d: the engine's tests on Android)

- MediaCodec decoding: a video whose first frame asked for was not its first one
  (the preview at the playhead, a blur from its selection, a thumbnail, an export
  starting inside a clip) failed with "colour format 0x7f420888". The decoder was
  emptied before its first output, which makes MediaCodec forget its set-up.
- MediaCodec export: files lasted up to one AAC frame longer than their pictures
  (2.005 s for 2 s at 48 kHz), so clips made of them held their last picture at
  every cut. The sound's padded last frame is now left out when it would end after
  the pictures (at most 21 ms of sound at the very end).

### Added (phase 9e: quick jumps on Android)

- Proxies on Android (decision record 0046): the MediaCodec backend makes them
  (`make_video_proxy`, `open_video_proxy`), with the phone's H.264 encoder and
  Android's MP4 writer. On a phone every opaque video gets one, at most
  1280 × 720 with every frame a keyframe, so a jump decodes one frame instead of
  everything since the keyframe before it.
- `kadr-engine`: `ProxyFormat` (`COMPUTER`, `PHONE`, `for_this_platform`),
  `ProxyRule`, `ProxyReason::SlowToJump` and `ProxyCache::with_format`. Each
  proxy's description records the format it was made in, so a phone and a computer
  never read each other's proxies; descriptions written before read as the
  computer's, whose proxies are unchanged.
- `kadr-media`: `picture_shrinking`, the box filter the preview shrinks pictures
  with (moved from the engine), and `VideoProxySettings::check`.
- The trial app (`apps/mobile`) finds or makes the open video's proxy in the
  background (the trial folder's `proxies` folder), shows its progress in the top
  bar, and its preview reads it once ready. Measurements wait for the proxy and
  take `"proxies": "use"` or `"off"`; reports (format 4) say which proxy was read.
  `scripts/run-android-trial.ps1 -Proxies Use|Off|Both` (default `Both`) measures
  with and without proxies in one sitting, and measures two frames ahead unless
  `-FramesAhead` says otherwise (what the app uses since decision 0044; it was
  2, 3 and 4).
- The engine's proxy tests (`proxies.rs`) and the proxy test of `phone_rotation.rs`
  run on Android too; the `preview_frame_times` example uses the platform's
  backend and proxy format, so it measures on a phone.
- Measured on the emulator, in one sitting: proxies cut the trial's scrubbing p95
  from 1.0 to 1.2 s to 0.11 to 0.23 s, and a jump in the engine alone from 554 ms
  to 21 ms (median). The owner's phone is still to be measured.

### Added (phase 9f: the mobile editor's first slice, shared editing layer)

- Decision records 0047 (the mobile editor's first slice: a new project from a
  phone video, a touch timeline with a magnetic main track, split, trim and
  delete, autosave and an MP4 export; the editing layer shared with the desktop)
  and 0048 (the phone's video copied into the app's folder from the photo picker,
  with no storage permission).
- The crate `kadr-app-backend`: the desktop app's editing layer (the open
  project, its history and autosave, `EditRequest`, the project view, export
  jobs, the blur overlay and the commands' errors), moved out of `kadr-desktop`
  so the mobile app can use it. Claude's side of the open project (`claude`) and
  the transcribed subtitles (`speech`) are features only the desktop turns on;
  without them the crate builds for Android, and CI's Android job builds and
  lints it. The desktop re-exports the modules under their old paths.
- `RippleTrimClip` (kadr-core) and the `rippleTrimClip` edit request: trims one
  edge of a clip to a new duration, its start staying in place, and moves the
  later clips of its track and the subtitle cues by the difference, in one undo
  step. At the start, the clip begins later or earlier in its file.
- The mobile app (`apps/mobile`) is the editor's first slice (decision 0047): the
  projects, the last saved first; a new project from a video chosen in the
  system's photo picker (decision 0048: the app's own Kotlin plugin copies it into
  the app's `Media` folder, with no storage permission) or already in that folder,
  the project taking the video's size and frame rate; the editor with the preview,
  play and pause, the touch timeline (the playhead fixed in the middle, one finger
  slides the timeline, two zoom, a tap selects a clip, its handles trim it with the
  rest of the track following), split at the playhead, delete with the gap closed,
  undo and redo, the project saved after every change; and an MP4 export with the
  phone's encoder, with progress and cancel. Errors use the desktop's sentences, in
  French or English like the phone. The back end (`kadr-mobile`) uses the shared
  editing layer; the scripts' hook is `window.kadrEditor`.
- The trial's screen is the editor's *Measure* screen, opened from the projects or
  by a measurement request when the app starts; its proxies moved to the app's
  `Proxies` folder. The frame protocol's answers are never cached
  (`Cache-Control: no-store`): after an edit, the same time shows another picture.
- The mobile editor's playhead stands on frame starts and stops on the last
  frame's: at the end, the preview showed the frame after the cut. A video picked
  in Android's photo picker, which hides the file's name and gives its gallery
  number (`34.mp4`), is named like a camera video (`VID_20261211_162503.mp4`).
- Checked on the emulator (docs/android.md, "The editor on the emulator"): a phone
  video opened, cut (split, delete, both trims, undo, redo) and exported; the
  export is frame-exact against its source (PSNR 41 dB, 26 dB one frame off).

### Added (phase 9g: the mobile editor's second slice)

- Decision record 0049 (the mobile editor's second slice: sound in sync while
  playing, with Web Audio as the clock and the export's mixer; exports moved into
  the gallery and shared; thumbnails on the touch timeline).
- Playback in the mobile editor has its sound. The back end mixes the project's
  sound a second at a time with the desktop's `TimelineSoundMixer` (the shared
  `kadr-app-backend::playback_sound`, which the desktop's `get_timeline_sound`
  uses too), and the front end plays it with Web Audio two seconds ahead. The
  sound is the clock (decision 0022): each frame is shown when its sound is heard,
  the output's latency counted, and frames whose answer is expected after their
  moment are skipped, so a slow device shows fewer frames, with their sound,
  rather than each one late. A web view whose sound does not start plays silent
  on the screen's clock. Leaving the app pauses. On the emulator
  (docs/android.md, "Sound in sync on the emulator"): every beep on its second,
  frames drawn on time within -15 to +27 ms of their sound.
- `binary_messages` (the frames, waveforms and sound sent to the front ends) moved
  from `kadr-desktop` into `kadr-app-backend`; the desktop re-exports it.
- A finished mobile export is moved into the phone's gallery, in `Movies/Kadr`
  (the app's Kotlin plugin `GalleryPlugin.kt`, through `MediaStore`, with no
  permission from Android 10 on), and the export sheet offers *Share*, which opens
  the system's share sheet on it. On Android 9 the export stays in the app's
  folder and is shared from there; on the computer it stays in the app's folder.
  New commands `publish_export` and `share_export`, which only name exports of the
  app's `Exports` folder and the gallery's own videos.
- The mobile touch timeline tiles each clip with thumbnails of the moments of its
  file it shows, as the desktop's filmstrip does (speed, speed curves and reversed
  clips through `sourceTicksAt`; times rounded to the zoom's step, so sliding and
  pinching reuse them), the clip's colour showing until each arrives
  (`thumbnailTiles.ts`, `thumbnailCache.ts`). New command `get_thumbnail`, which
  refuses another opening's media numbers.
- `media_workers` (the desktop's preview and thumbnail threads) and the thumbnail
  size limit moved from `kadr-desktop` into `kadr-app-backend`; the desktop
  re-exports it.

### Added (phase 9h: speech recognition and MP3 on Android)

- Decision records 0125 (whisper.cpp built for Android with the NDK, through a
  CMake toolchain file of Kadr's, without patching `whisper-rs-sys`) and 0126 (MP3
  on Android with LAME compiled into Kadr).
- The engine's `speech` feature builds for Android (`arm64-v8a` and `x86_64`):
  `crates/kadr-speech/android/whisper.toolchain.cmake`, named by
  `CMAKE_TOOLCHAIN_FILE_<Rust target>`, gives whisper.cpp's CMake the NDK, the ABI,
  Android 9, the shared C++ runtime and the processor features, and drops MSVC's
  `/utf-8`; `scripts/android-speech-build-environment.ps1` sets the variables (and
  the Ninja generator from the Android SDK's CMake) for Windows computers. Phones
  get whisper.cpp for ARMv8.2 with the dot product and half-precision arithmetic;
  `kadr_speech::missing_processor_features` lets the recognition refuse an older
  processor (`RecognitionError::ProcessorTooOld`) instead of crashing.
- `RecognitionSettings::thread_count`, to choose how many threads whisper.cpp
  uses (Kadr's choice by default: the processor's cores, eight at most).
- `kadr-engine`'s automatic subtitles test runs on Android with the platform's
  media backend; the example `transcription_speed` times the recognition with
  each number of threads and reports the memory used.
- `scripts/run-android-tests.ps1` runs `kadr-speech`'s tests too, builds the
  engine with `speech`, and pushes the NDK's `libc++_shared.so`, a speech model
  already on the computer (`-SpeechModel`, `KADR_SPEECH_TEST_MODEL` or the model
  folder; it never downloads one) and the spoken test clip to the device.
- MP3 export on Android: the MediaCodec backend writes MP3 with LAME, compiled
  from source by the `mp3lame-encoder` crate (256 kbit/s, joint stereo, an Info
  tag giving the exact length; sample rates MP3 lacks, such as 96 kHz, are
  resampled to 44.1 or 48 kHz), and its export capabilities list MP3.
- CI's Android job builds, lints and documents `kadr-speech` and the engine with
  `speech`, and links its test programs.

### Fixed (phase 9h: speech recognition and MP3 on Android)

- The MediaCodec backend read MP3 files (with a LAME tag, as most have) 37 ms late
  and 40 ms too long: Android's extractor counts the encoder's delay and padding in
  the duration, and the times on its decoder's buffers run ahead of their sound.
  The duration now leaves them out, and MP3 sound is timed from the first frame
  given to the decoder, so a read from a file's start is exact (decision 0126,
  "Reading MP3 back on Android"). Reads from the middle of an MP3 are still off by
  the extractor's jump (26 ms on a 4-second file).

### Added (phase 9h, part 2: automatic subtitles and MP3 in the mobile app)

- Automatic subtitles in the mobile editor: a captions button opens a sheet to
  choose the language spoken and the model, each with its size and whether it is
  on the phone. A missing model is downloaded only after the sheet has said its
  size and source and the user tapped the button that says so, and is kept in the
  app's `SpeechModels` folder. The phone offers the fast model (60 MB) first. The
  sheet shows the stage and its progress, with *Stop*; the cues are added on a new
  subtitle track as one undo step, and the preview and the export show them.
- The mobile export asks for the video (MP4) or the sound alone (MP3). An MP3 goes
  to the phone's music (`Music/Kadr`) and is shared as a sound.
- The APK carries whisper.cpp and the NDK's `libc++_shared.so`:
  `scripts/run-android-trial.ps1` sets the NDK's CMake up and copies the library
  into `jniLibs/<abi>`.
- The automatic subtitles' jobs (`speech_jobs`) move from the desktop app into
  `kadr-app-backend`, shared by both apps, each choosing its model folder and the
  model it offers first.

### Added (phase 9i: subtitle cues on the mobile timeline)

- The touch timeline shows each subtitle track as a lane of cues above the main
  track. A tap selects a cue, and a second tap (or *Change the words*) opens a
  sheet to correct its words, sent only with *Save*.
- The selected cue's handles move its start or end, on a frame start, between the
  cues around it; nothing else moves.
- With a cue selected, *Split* cuts it at the playhead and *Delete* removes it
  without moving the later cues.

## [0.7.0] — Phase 6: desktop app

### Added (phase 6a: desktop app design)

- `docs/ux.md`: the desktop app's screens and flows (import → edit → export), states,
  notifications, keyboard shortcuts, languages and accessibility.
- `docs/design-system.md`: colour, spacing, type and motion tokens for the dark and
  light themes, with measured WCAG contrast, and the component list.
- `docs/mockups/index.html`: static mockups of every key screen, in both themes and
  both languages.
- Decision records 0020 (Svelte 5 and TypeScript), 0021 (the app's layout in the
  repository) and 0022 (how the front end and the engine talk).

### Added (phase 6b: desktop app skeleton)

- `kadr-engine`: `preview` (the export's frame composition at any time, shrunk to a
  panel's size), `timeline_sound` (any range of the timeline's sound, mixed exactly
  like the export, decoded clips kept), `media_overview` (thumbnails with decoders kept
  open, waveform peaks) and `picture_scaling` (box-filter shrinking). Export behaviour
  is unchanged; its frame composer now takes the project per frame.
- `apps/desktop`: the Tauri 2 desktop app. Rust back end (crate `kadr-desktop`) owning
  the project, saved after every change, with preview and thumbnail threads; Svelte 5
  front end in French and English, dark and light themes, interface size setting.
- Home screen (new project with its format, open, recent projects), media import by
  drag and drop or dialog with reading and error tiles, + to add at the end of the
  timeline, automatic format from the first video, preview drawn with WebGL, playback
  with sound (Space, J/K/L, frame and second steps), timeline with zoom, undo and redo.
- CI: WebKitGTK on Linux for the desktop crate, and a job checking, testing and
  building the front end.

### Added (phase 6c: timeline editing)

- Clips on the timeline show thumbnails along pictures and a waveform along sound,
  with badges for a changed speed or volume.
- Drag a file from the library onto a track or onto the "new track" zone; move
  clips along their track, to another track or to a new one; trim either edge
  (the preview shows the frame at the edge). A ghost shows where the clip would
  land, or turns red and says why it cannot (overlap, wrong kind of track).
- Snapping to clip edges, the playhead and the start (N, or Alt held to drag
  without it); split at the playhead (S); delete the selection (Delete, with an
  Undo notice); previous and next cut (↑ / ↓); hide, mute and remove tracks.
- Every gesture is one undo step whose name appears in the undo button and notices.

### Added (phase 6d: inspector, titles and export)

- Inspector for the selected clip: picture (position, scale, rotation, opacity,
  crop), sound (volume), speed (0.5× to 2× or any value), colour (exposure, contrast,
  saturation, temperature) and text (words, font, size, colour, alignment, length),
  each with a Reset; number fields take typing, arrow keys and dragging.
- Titles: T, the timeline's button or three ready-made styles in the Text tab, on a
  Titles track.
- Export dialog (Ctrl+E): presets (project format, YouTube 1080p and 4K, TikTok ·
  Reels · Shorts, square), file name and folder, quality, encoder, estimated size;
  progress with time left, cancel, *Keep editing* with a progress pill; the finished
  file with *Show in folder* and *Play the video*, or a clear error with *Try again*.
- `kadr_engine::export_presets`: the export sizes and the scaling of a project to
  another size, shared by Claude's tools and the app, and `refit_clips_to_canvas`,
  which keeps titles in place when the canvas changes shape.

### Changed

- Build scripts and procedural macros are compiled with optimisations, so `bindgen`
  no longer overflows the stack of Windows build scripts.

### Fixed

- Desktop inspector: a change made just before the inspector closed (a click on the
  empty timeline or on another clip) was lost, often with an error in the console.
  It happened to a title's words typed and not yet confirmed, to a colour chosen in
  the picker and to every number field (position, scale, opacity, crop, volume,
  speed, colour, font size, length): the field sends its value while it is being
  removed, when the inspector no longer has its clip. The change now goes to the
  clip the inspector was showing.
- Number fields: after ↑ or ↓, leaving the field put the old value back.
- Number fields in English: a value of 1000 or more was shown as "1,200", read back
  as 1.2, so just entering and leaving the field changed it (Position X 1200 px
  became 1 px). Editable numbers are now shown without thousands separators.

## [0.6.0] — Phase 5: MCP server

### Added (phase 5: MCP server, file mode)

- `kadr-mcp`: a local MCP server over stdio, built on the official Rust SDK `rmcp`
  3.11, that Claude Desktop and Claude Code start with `--allowed-folder <folder>`
  arguments. Nothing but the protocol is written to stdout; logs go to stderr.
- `kadr-tools`: 35 tools defined once (name, description for a language model, JSON
  schema generated with `schemars`, code), independent of MCP: project
  (`create_project`, `open_project`, `save_project`, `get_project_info`,
  `set_project_settings`, `undo`, `redo`), media (`find_media_files`, `probe_media`,
  `import_media`, `list_media`), timeline (`get_timeline`, `get_clip`, `add_track`,
  `remove_track`, `add_clip`, `remove_clip`, `move_clip`, `trim_clip`, `split_clip`),
  clip properties (`set_clip_speed`, `set_clip_volume`, `set_transform`), content
  (`add_text`, `edit_text`, `add_transition`, `remove_transitions`,
  `add_color_adjustment`, `remove_effect`), pictures (`get_frame`,
  `get_contact_sheet`), sound (`detect_silences`) and export (`export`,
  `get_export_status`, `cancel_export`).
- One tool call is one undo step labelled "Claude: …"; the project file is saved
  after every change and never overwritten if another program changed it.
- File access limited to the allowed folders (links and `..` resolved), no file
  replaced without `"overwrite": true`, no file deleted.
- Pictures for Claude are JPEG with the longest side at most 1024 pixels, with the
  original size and the conversion factor stated.
- Exports run in the background with a task id; presets for TikTok / Reels / Shorts,
  YouTube 1080p and 4K, with automatic scaling when the shape matches.
- `kadr-engine::still_frames`: single pictures of a file, a clip or the finished
  timeline, and labelled contact sheets.
- Silence detection: `kadr-vision::silence_detection` (RMS level per 10 ms window,
  incremental), `kadr-engine::silence_analysis` (sound decoded piece by piece at
  16 kHz), the `detect_silences` tool.
- Integration tests driving the server through an MCP client, including the real
  binary as a child process; `docs/mcp-server.md`; decision records 0010–0012;
  README section "Editing with Claude".

## [0.5.0] — Phase 4: face blur by region tracking

### Added (phase 4a: region tracker)

- `kadr-vision`: `RegionTracker` follows a selected region frame after frame, without
  AI:
  - a MOSSE correlation filter finds its position;
  - the peak-to-sidelobe ratio rates each frame as confident, uncertain or lost;
  - pyramidal Lucas-Kanade optical flow predicts fast motion and measures changes of
    size (Median Flow);
  - normalised cross-correlation with the memorised appearance finds a lost region
    again.
- `smooth_track`: One Euro smoothing, forwards and backwards, so the blur neither
  shakes nor lags.
- `GreyImage`: brightness images built straight from a video's Y plane, optionally
  shrunk to about 640 pixels wide (`shrink_factor_for_tracking`).
- `synthetic_scenes`: textured scenes with a known truth, for tests and benchmarks.
- Tracking scenarios (motion, acceleration, coming closer, moving away, camera pan,
  occlusion, leaving the frame, backwards) and `criterion` benchmarks
  (`cargo bench -p kadr-vision`).
- `docs/tracking-and-blur.md`, decision record 0007.

### Added (phase 4b: blur analysis)

- `kadr-engine`: `region_tracking`:
  - `RegionTrackingRequest::for_clip` turns a selection on a clip into a request;
  - `track_region` tracks it forwards and backwards from the selected frame. The
    backward pass decodes in chunks. It reports progress and can be cancelled;
  - the result is smoothed and stored as few samples as possible (within a pixel);
  - `export_tracking_debug_video` draws the tracked box and its confidence.
- `TrackedBlur::unsure_ranges` lists where the tracker was uncertain or lost.
- `kadr-vision`: `TrackingError::RegionWithoutDetail` for a uniform region on a
  textured background. A recovered region now counts as uncertain, and the
  recovery search starts at exactly one region size.
- `kadr-cli blur video.mp4 --at 2.5 --rect 420,180,160,200 -o out.mp4 [--debug]`.
- `scripts/generate-tracking-benchmark.ps1`, the `track_video` example and
  `scripts/compare-tracking-with-truth.py`: measure the tracker on a 60 s 1080p video
  whose true path is known.

### Fixed (phase 4b: tracking drift on a real video)

On the 1080p benchmark the region slid off the object by 2 to 4 pixels per second
while every frame stayed "confident" (mean centre error 197 px, size error 24 %). Now
2 px and 1.7 % (decision record 0008):

- Median Flow measures the size only from points moving with the region, and the
  correlation filter's window is weighted towards the region.
- The correlation filter learns at 0.02 instead of 0.125: it no longer forgets the
  selection within a few frames.
- Every confident frame is anchored to the selection's appearance: searched a few
  cells around the answer at three sizes, the region is pulled towards it where it
  matches clearly.
- A confident frame that does not look like the selection at all is reported as
  uncertain, and the region is re-anchored where the selection is found again nearby.

## [0.4.0] — Phase 3: GPU rendering

### Added (phase 3a: GPU rendering)

- `VideoFrame` is now `Rgba` or `Yuv420`: decoders hand over their YUV planes and the
  encoder takes YUV planes, so most pictures are never converted on the CPU.
- `YuvColorSpace` (BT.601 / BT.709, limited / full range) with one set of conversion
  coefficients shared by the CPU code and the GPU shaders.
- `kadr-render`: `FrameRenderer` with a `GpuRenderer` (`wgpu` 30: Vulkan, DirectX 12,
  Metal, OpenGL ES) and the `CpuRenderer` reference; the GPU is used when available.
- A single video already at canvas size is passed through without drawing.
- Tests checking the GPU draws the same pictures as the CPU (WARP / lavapipe in CI).
- `criterion` benchmarks of 1080p and 4K frames (`cargo bench -p kadr-render`).
- `kadr-cli render --cpu`; the export report names the renderer.
- `docs/rendering.md`, decision record 0006.

### Added (phase 3b: text)

- Text clips are drawn: `TextRasterizer` (`cosmic-text`) lays out and rasterises the
  words, with left, centre or right alignment and line breaks.
- The Inter font is bundled (SIL Open Font License 1.1); system fonts serve other
  families and characters Inter lacks, such as emoji.
- `LayerSizing::NativePixels`: texts are drawn at their size in canvas pixels, videos
  and images keep fitting inside the canvas.
- Export tests drawing a title with the CPU and the GPU renderers.

### Added (phase 3c: effects)

- Colour adjustment (exposure, contrast, saturation, temperature) on the GPU and the
  CPU with the same formula; up to four per layer, in order.
- Tracked blur rendering: gaussian blur, pixelation or solid fill, in a rectangle or an
  ellipse with soft edges, applied in the source picture's space on YUV or RGBA.
- `TrackedBlur::region_at` and `hidden_area_at` in `kadr-core`: the area at any source
  time, interpolated between samples, with a wider margin where tracking was unsure.
- The export reports tracked blurs without regions and ignored colour adjustments.
- Tests: region effects, colour formula, GPU/CPU parity with adjustments, exports of a
  moving hidden area and of a black-and-white adjustment.

### Changed

- Exports are BT.709 limited range and tagged as such in the MP4 (phase 2 exports were
  BT.601 untagged, which shifted HD colours).
- FFmpeg only prints fatal messages; Kadr reports every failure itself.
- Measured on the owner's laptop: GPU frames take 10 ms (1080p) and 25 ms (4K); a mixed
  1080p export runs at 1.6× real time instead of 0.6×.

## [0.3.0] — Phase 2: media and export

### Added

- `kadr-media`: the `MediaBackend` traits (probe, frame-accurate video source, audio
  segment decoding, export sink) and their FFmpeg implementation (`ffmpeg-next`,
  FFmpeg 7 or newer):
  - probing of video, audio and image files;
  - frame-accurate reading, in order or with jumps, keeping one frame ahead;
  - sound decoding of any range at any speed, pitch preserved (`atempo`), stereo,
    padded or cut to the exact clip length;
  - MP4 writing (H.264 + AAC) choosing the first working encoder: NVIDIA NVENC,
    Intel Quick Sync, AMD AMF, Apple VideoToolbox, then libx264.
- `kadr-media::test_patterns`: barcode frames and beeps to check exports exactly.
- `kadr-render`: CPU compositor with fit, position, scale, rotation, crop and
  opacity, rows rendered in parallel.
- `kadr-engine`: atomic `.kadr` saving and loading, timeline sound mixing with
  animated volume, frame-by-frame export with progress and cancellation (a failed or
  cancelled export never leaves a broken file), and quick assembly of files end to end.
- `kadr-cli`: `probe`, `assemble` and `render` commands; Ctrl+C cancels an export cleanly.
- `FrameRate::frame_count_covering` in `kadr-core`.
- Acceptance test: three cuts, a 1.5× speed change and a music track export with
  every frame taken from the exact expected source frame and every beep within 20 ms.
- CI installs FFmpeg 9 on Windows, Linux and macOS.
- Decision record 0005 (FFmpeg through `ffmpeg-next`).

## [0.2.0] — Phase 1: data model

### Added

- `kadr-core` data model:
  - exact time in integer ticks (flicks) with `Timestamp`, `TimeSpan` and exact
    `FrameRate` fractions;
  - one identifier counter for media, tracks, clips and effects, with a distinct type
    per kind;
  - project settings with landscape, vertical and square presets;
  - media assets (video, audio, image), tracks stacked bottom to top, media and text
    clips with exact playback speeds;
  - volume, opacity, position, scale and rotation animatable by keyframes (linear,
    ease-in-out, hold), and crop;
  - colour adjustment and tracked blur effects, the blur regions indexed by source time.
- 22 undoable commands covering media, tracks, clips, keyframes, effects and settings.
- `EditSession` with undo, redo, a history limit, and transactions that group several
  commands into one undo step, all or nothing.
- `validate_project`: every rule of a valid project in one place, run after every
  command and on every loaded file. Error messages name the objects involved and list
  what exists when something is missing.
- Versioned `.kadr` JSON file format with a migration mechanism, refusing files from
  newer versions.
- Tests: unit tests for every module and command (apply, revert and redo must give
  identical projects), an end-to-end editing scenario, 400 pseudo-random edits fully
  undone, and a snapshot of a complete project file.
- `docs/data-model.md`.

## [0.1.0] — Phase 0: foundations

### Added

- Cargo workspace with eight documented crates: `kadr-core`, `kadr-media`,
  `kadr-render`, `kadr-vision`, `kadr-engine`, `kadr-tools`, `kadr-mcp`, `kadr-cli`.
- Workspace-wide lints: missing documentation, `unsafe`, `unwrap` and `expect` are
  reported; CI fails on any warning.
- `kadr-cli` with `--help` and `--version`, and its tests.
- Continuous integration on Windows, Linux and macOS: formatting, build, clippy, tests,
  documentation, and test video generation.
- `scripts/setup-windows.ps1`: read-only check of the Windows development environment.
- `scripts/generate-test-fixtures.ps1`: synthesises the test videos with FFmpeg.
- Documentation: README, architecture, contribution guide, first architecture decision
  records, third-party licenses.
- GPL-3.0-or-later license.

### Changed

- CI uses `actions/checkout` v7, which runs on Node 24.

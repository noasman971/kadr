# 0076. Edits answered at once: saved just after, viewed in one pass, drawn where they show

- Status: Accepted
- Date: 2026-12-24

## Context

The owner asked for both apps to be as fast as possible. After every edit, the user waited
for all of this, whatever the edit:

- the whole project written to its file, then renamed over it, before the answer;
- the whole project view built again, with a search through the timeline for each clip
  (0.3 to 0.5 s with 5,000 clips), and a question to the disk for each media file;
- each value of the view compared and followed by the front end, clip by clip, and every
  clip of the timeline kept in the page, seen or not.

With 500 clips, that was 160 to 210 ms between a key press and its result; with the 2,000
cues of a long video's subtitles, 240 to 310 ms.

## Decision

1. **An edit is answered before the project is written.** A writer thread
   (`kadr-app-backend`, `project_writer.rs`) starts at once after each edit and writes the
   newest project it was given; a project replaced before its turn is never written. The
   file is still replaced in one go.
   - Whoever leaves the project or reads its file waits until its newest state is on the
     disk: closing or replacing the project, *Save*, a rename, "save as", opening the file
     again, Claude's answer, the window closing and the app's exit. A project being closed is
     held until it is written, so an exit in the middle waits for it.
   - A failed save is told as before. The front end asks how the save ended after each view
     (`wait_until_saved`), so it is told without waiting for the next edit, which tries again;
     a save longer than a second shows *Saving…*.
   - **A project whose last changes cannot be saved is not left without asking.** The answer to
     an edit used to say that it was not saved; now the last one may not know yet. Going home
     and closing the window are refused, and the user chooses: save the project elsewhere,
     leave without its last changes, or go on. Claude cannot replace such a project.
   - One project file is written at a time in the program.
   - On a phone, going to the background only has a failed save tried again: Android does not
     wait for the app's answer (`tao` passes `onPause` on to another thread and returns). The
     changes are on their way to the disk since the edit, 4 to 200 ms before.
2. **The view is built in one pass.** Clips are sorted and never overlap, so the ones
   touching another are found by bisection; each cut's longest transition is worked out once.
   The search per clip stays as a test, which compares both on generated projects.
3. **What an edit left alone is not drawn again.** The front end holds the view without
   following each of its values (`$state.raw`), and keeps the objects of the clips, tracks
   and media files that are the same as in the view before.
4. **Only the clips on screen are in the page**, with a margin, and those a gesture, the
   keyboard's focus or the selection holds wherever they are.
5. **A blur's samples are shared** between the copies of a project (`Arc<[RegionSample]>`),
   as a stabilisation's camera path already was. The file is the same.
6. **Opening a project describes its videos eight at a time** (four on a phone), then
   corrects them in the project's order (decision record 0070).
7. **No view asks the disk for missing files.** The answers are kept, and asked again in the
   background by the first view after two seconds. When one changed, the answer about the
   save says so, and the front end asks for the view again.

## Measurements

On the desktop PC, old and new programs in turn, three rounds, while other builds ran: the
ratios count more than the times. Medians of each round, in milliseconds.

The back end, from the edit asked to its answer written (`examples/edit_speed.rs`):

| Project | Answer, before | Answer, after | Of which the view | On the disk after |
|---|---|---|---|---|
| 30 clips | 7.3 to 17 | 0.23 to 0.25 | 0.14, now 0.06 to 0.08 | 4 to 19 |
| 500 clips | 19 to 55 | 2.5 to 2.9 | 4.3 to 4.9, now 0.7 to 0.75 | 11 to 40 |
| 5,000 clips | 380 to 648 | 28 to 30 | 314 to 523, now 8.4 to 9.2 | 90 to 132 |
| 2,000 subtitle cues | 44 to 96 | 12 to 23 | 13 to 21, now 3.1 to 3.6 | 30 to 79 |
| 30 minutes of blur | 107 to 232 | 0.8 to 0.9 | 0.7 to 0.8, now 0.33 | 114 to 203 |

Most of what is left with 5,000 clips is the view's text (6.5 MB of JSON, 16 ms), which the
view still sends whole.

The front end, from the answer received: the work it makes, and the page drawn (Edge, the
real page with a stand-in for the back end):

| Project | Work, before | Work, after | Drawn, before | Drawn, after |
|---|---|---|---|---|
| 30 clips | 14 to 15 | 2.3 to 2.7 | 24 | 23 to 24 |
| 500 clips | 77 to 90 | 5.1 to 5.3 | 144 to 152 | 30 |
| 5,000 clips | 593 to 708 | 30 to 36 | 593 to 713 | 30 to 37 |
| 2,000 subtitle cues | 197 to 218 | 13 to 19 | 198 to 219 | 18 to 20 |

One step of a scroll through the timeline, drawn:

| Project | Before | After | Clips in the page |
|---|---|---|---|
| 30 clips | 3.5 to 3.8 | 1.2 to 2.3 | 32 |
| 500 clips | 16.5 to 17.8 | 9.9 to 10.6 | 502, now 61 |
| 5,000 clips | 61 to 78 | 10.7 to 13.8 | 5,002, now 69 |
| 2,000 subtitle cues | 17.7 to 19.0 | 2.4 to 3.5 | 2,032, now 53 |

Fifty 1080p videos (`examples/open_speed.rs`; their files were already in the system's
memory, a disk read for the first time is slower):

| | Before | After |
|---|---|---|
| Opening the project | 1,780 to 2,600 | 320 to 460 |
| The same, the computer busier | 4,400 to 8,600 | 550 to 840 |
| A view, the disk asked for each file | 7.7 to 20 | 0.2 |
| A view after a pause of two seconds | 14 to 31 | 0.2 to 0.45 |

On the five generated projects, the views before and after 21 edits are the same bytes as
those of the program before, and every file caught on the disk between two edits is one that
program wrote.

## Consequences

- **A crash in the moments after an edit can lose it**, and so can an Android that ends the
  app then: the file is written 4 to 200 ms after the edit was asked, longer on a slow disk.
  The file itself is never half written.
- **A new way of leaving the project must ask** `OpenProject::save_before_leaving()`, and say
  so when it refuses. It holds the project until it is gone: taken out of its place first, an
  exit would not wait for it.
- **A new way of reading its file must wait** for `OpenProject::saving().finish()`, without
  holding the project. A test that reads the file after an edit too.
- **A view is replaced, never changed in place**: the index of its clips is made once per
  view, and a value changed inside a view draws nothing.
- A clip off the screen has no element in the page: code that looks for one must expect
  none, and a very fast scroll may show a lane empty for a frame.
- A file deleted while its project is open is said missing a moment after the first edit
  that follows by two seconds or more, not with it. When the disk takes more than a second to
  say so, it waits for the edit after. The phone's front end, whose files are in the app's own
  folder, learns it with the next edit.
- The phone shares the back end's part. Its front end still draws every value of a view.

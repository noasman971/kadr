# 0161. The sound of a YouTube video, from its link

- Status: Accepted
- Date: 2026-12-28

## Context

The owner asked that a YouTube link given to Kadr become an MP3 file. The sound search
(decision record [0156](0156-music-and-sound-search.md)) finds free music on sites that
give files. YouTube gives none: its pages must be read as a browser reads them, and they
change every few weeks, on purpose.

YouTube's terms forbid downloading a video without its authorisation, except where the
service itself offers it. Videos of one's own, and those their author publishes under a
Creative Commons licence, are what this is for. The owner was told so, and that a known
song may get their video blocked, before choosing.

## Options considered

1. **Reading YouTube's pages in Kadr's own code.** Nothing to download, but the feature
   would break with every change of the site until a new Kadr is released.
2. **A web service that converts links.** Sees every link, is full of advertising, and
   often serves something else than the sound.
3. **yt-dlp shipped with Kadr's installer.** 20 MB more for everyone, and out of date a
   few weeks after each release.
4. **yt-dlp downloaded once, when the user first asks**, from its own releases, and
   updated when it no longer reads a video. The speech models already work this way
   (decision record [0057](0057-automatic-subtitles-with-local-whisper.md)).

## Decision

Option 4. In the *Sounds* tab, a link takes the place of a search: a card says what it
leads to, and one button adds the video's sound at the playhead, as an MP3 file.

**The two programs.** [yt-dlp](https://github.com/yt-dlp/yt-dlp) reads the pages. Some
videos need a JavaScript engine too: [QuickJS-ng](https://github.com/quickjs-ng/quickjs)
is the smallest that yt-dlp knows (2 MB, against 40 for Deno). Both are free software,
published on github.com by their authors, and Kadr distributes neither. The first time,
the card says their names, their size and where they come from; nothing is fetched before
the button that says *Download and add* is pressed. `video_tool.rs` takes yt-dlp's latest
release, and checks it against the list of checksums published with it. QuickJS-ng is of
one version, whose checksums are in Kadr. Both go in Kadr's cache folder: emptying it only
asks for them again.

**One run.** `video_reading.rs` runs yt-dlp once per video: it says what the video is,
then receives the sound, without a JavaScript engine first (5 s for the whole of a
10-minute video, measured on the laptop). When YouTube refuses the sound it has just given
the address of, which it does for some of the visits
([0162](0162-the-link-of-a-youtube-video-on-the-phone.md)), it is run again, three times in
all. Only then, or when a video is not understood, is it run with QuickJS-ng, which took a
minute on a busy computer. A live, a video over two hours, a private or deleted one is
refused before anything is received.

**What yt-dlp is given.** Never what was pasted: only the eleven signs that name the
video are kept (`video_link.rs`), and the address is written again from them. No
configuration of the user's own yt-dlp, no plug-in, no cookie, no account; a folder of its
own to work in, removed at the end. Stopping, or closing the project, ends the program
and those it started: the Windows one starts a second copy of itself.

**MP3.** YouTube gives AAC or Opus. Kadr turns it into MP3 with its own encoder, the one
of its MP3 exports (`kadr-engine`, `sound_conversion.rs`), rather than have yt-dlp ask for
a FFmpeg program that the user may not have. The owner asked for MP3, and it is what every
other program reads; the loss is small at 256 kbit/s.

**The file, the credit, the landing** are those of any sound found (0156):
`<project> - Sounds/<title> - <channel>.mp3`, its `.credit.json` beside it, one undo step,
refused when the project changed. The same link asked again finds the file. The credit of
a Creative Commons video is owed and listed. For any other, the licence is written down
as *Standard YouTube License*, and no text to paste is offered: naming the author would
not make its use allowed.

**What the user is told.** Under the card, always: *Only for your own videos and free
music: YouTube forbids downloading anything else, and a known song can get your video
blocked.*

**When YouTube changes.** A video that is not understood, with a yt-dlp more than a day
old, offers *Update yt-dlp and try again*. The new one takes its place once no video is
being read: Windows refuses to replace a program that runs. With one of the day, it says that the video
could not be read.

## Consequences

- The feature depends on yt-dlp keeping up with YouTube, not on a new Kadr.
- Kadr runs a program it did not build. It is fetched over HTTPS from its authors' own
  releases and compared with their checksums, which guards against a broken download, not
  against the authors' account being taken over.
- An antivirus may block yt-dlp, whose Windows program unpacks itself when it starts: the
  message says so.
- The page can hand a link to the back end, which 0156 forbids for sounds: only a video's
  name is taken from it, and `web.rs` still refuses every host that is not on its list
  (github.com and its two file servers were added, for these programs alone).
- A phone cannot run yt-dlp: `video_sounds.rs`, `video_tool.rs` and `video_reading.rs` are
  left out of Android builds. Reading links there needs another way.
- Tests reach neither YouTube nor GitHub: a script stands in for yt-dlp
  (`kadr-sounds/tests/support/video_program.rs`), and a local server for the releases.
  Whether YouTube can still be read is only seen by trying.

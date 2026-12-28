# 0162. The link of a YouTube video, on the phone

- Status: Accepted
- Date: 2026-12-28

## Context

On the computer, the link of a YouTube video becomes an MP3 file on the timeline (decision
record [0161](0161-the-sound-of-a-youtube-link.md)): Kadr downloads yt-dlp and runs it. The
owner asked for the same on the phone. Android refuses to run a program that an app
downloaded: only what came in the APK runs. YouTube's pages must still be read, and they
change every few weeks.

What 0161 says of YouTube's terms, and of what the feature is for, holds here too.

## Options considered

1. **yt-dlp inside the app**, with a Python made for Android and its own FFmpeg. The
   projects that do it add 50 to 80 MB to the APK, which weighs 46 MB.
2. **Reading the pages in Kadr's own Rust code.** It would break with each change of
   YouTube, and be repaired by nobody else.
3. **[NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor)**, the library of
   the free app NewPipe: Java, under Kadr's own licence (GPL-3.0 or later), followed by a
   project whose whole purpose it is.
4. **The web view**: opening the page there and taking its sound. Runs all of YouTube's
   code in Kadr, with its cookies and its advertising.

## Decision

Option 3. The owner allowed the download of the library and of what it needs, on
2026-12-28.

**Kotlin reads the page, Rust does the rest.** `VideoPagePlugin.kt` answers with what the
video is (title, channel, length, licence, live or not) and the addresses of its sounds.
`kadr-sounds` (`video_pages.rs`) chooses the sound, refuses what 0161 refuses, and receives
the file; the engine turns it into MP3 with LAME; the landing, the credit and the undo step
are those of any found sound. The back end asks one `VideoSource` whether it is yt-dlp or
the pages, and everything after is one path for both apps, the words on the screen
included.

**AAC first.** Android reads YouTube's AAC (`.m4a`) as a file like any other. The best of
the video's own language is taken, not a dubbed one; another format only when there is no
AAC.

**What is asked, and to whom.** The library asks through Kadr's `YouTubeDownloader`, which
refuses every host but YouTube's own, redirections included, keeps no cookie and says
nothing of the user. Rust then receives the sound from YouTube's file servers
(`*.googlevideo.com`), a name added to the list of `web.rs` for this alone. As on the
computer, what was pasted never leaves: the address is written again from the eleven signs
that name the video.

**Receiving.** YouTube sends what is asked at full speed up to about 10 MB, and more than
that at the pace of listening. Measured on 2026-12-28 on a sound of 14 MB: its first 10 MB
came at 6 MB per second, all of it in one request at 31 kB. The sound is therefore asked
for in pieces of 8 MB, one after the other. A connection that cuts, or a server busy for a
moment, is asked again from there, until five tries in a row bring nothing new, each wait
twice the one before.

**An address that is refused.** The page is read again, up to five times in all, and each
visit gives new addresses. Two reasons, both seen or known:

- YouTube tries something out on some of its visits, drawn each time. Measured on
  2026-12-28: in 5 visits of 14 it refused (403) the address it had just given, always
  those whose address carried the number `52227522` in `fexp`; the others all gave the
  whole sound. Five visits in a row are refused about once in 170. Kadr does not look at
  that number, which will change.
- An address is good for the connection it was given to only: a phone that goes from Wi-Fi
  to its mobile network in the middle needs another one.

**The library, pinned.** Its files come from jitpack.io, which builds them from GitHub on
request and could give others tomorrow: `gradle/verification-metadata.xml` holds the
SHA-256 of each, and Gradle refuses any other. Nothing else is taken from that site. What
Kadr does not use is left out (an engine for Java's scripting, annotations, a newer copy of
Kotlin's own library). Below Android 13, parts of Java it needs come from Google's
`desugar_jdk_libs_nio`.

## Consequences

- **The phone is repaired by a new Kadr**, not by a button: when YouTube changes in a way
  the library does not know, reading fails until its next version is in an APK. The
  computer's yt-dlp is updated by a button. The message says that the video could not be read, and
  proposes to try again.
- The library runs a small script of YouTube's page, inside Rhino, a JavaScript engine in
  Java without access to Android. It is the page's own code that names the sound's address.
- The APK grows by 1.2 MB, the library and what it needs once R8 has removed what is unused
  (its Java and Kotlin code goes from 1.5 to 2.7 MB).
- Tests never reach YouTube: a local server stands in for its file servers
  (`kadr-sounds/tests/video_pages.rs`), and the plugin's unit tests check the errors and the
  addresses. Whether YouTube can still be read is only seen by trying.
- Sharing a link to Kadr from the YouTube app (Android's *Share* menu) would fit here; it
  is not done.

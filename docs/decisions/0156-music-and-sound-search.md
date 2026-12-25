# 0156. Music and sound effects searched on the internet, without a server or a key

- Status: Accepted
- Date: 2026-12-25

## Context

The owner asked for a place where one types a genre, a mood or a noise and puts the
sound found straight into the project. Until now, the sounds of a video had to be
files already on the device.

Kadr is free software with no server, no account and no key, and it sends nothing
about its user anywhere. The sound must be usable in a published video: its licence
known, and its author credited when the licence asks for it.

Catalogues with the best results for some genres (Freesound, Jamendo's own service)
need a key per application, which free software cannot keep secret, or an account.

## Options considered

1. **A service of Kadr's** in front of those catalogues: keeps a key, ranks well, but
   costs money, sees every search, and the feature dies with it.
2. **Ask each user for their own key**: a page of settings before the first sound.
3. **Files shipped with the app**: works offline, but a few hundred megabytes for a
   choice that is soon too small.
4. **Ask public catalogues that need no key**, from the device itself: slower and less
   tidy answers, nothing to run, nothing between the user and the sites.

## Decision

Option 4, in a crate of its own, `kadr-sounds`, which knows nothing of projects:

| Source | For | Licence | How |
|---|---|---|---|
| [incompetech.com](https://incompetech.com) | music | CC BY 4.0 | Its catalogue (1,443 pieces, 880 KB) is read once a week, then searched on the device |
| [Internet Archive](https://archive.org), the collections `jamendo-albums` and `freemusicarchive` only | music | CC BY, CC0 | One search per page, then the description of each album found |
| USC Sound Effects Library, on the Internet Archive | effects | CC0 | The names of 3,799 effects are shipped with Kadr (300 KB of text, `scripts/build-sound-effects-index.py`) and searched on the device; only the sound chosen is fetched |
| [Wikimedia Commons](https://commons.wikimedia.org) | effects | CC BY, CC0, public domain | Its search is often busy: an extra that nothing waits for |

**Licences.** `licence.rs` reads the address of each licence. Public domain and CC BY
are shown. Non-commercial and share-alike licences appear only once a switch is on,
with a sentence saying what they forbid. Licences without derivatives, and those Kadr
does not know, are never shown: a video is a derivative. The licence is read again in
the album's own description, never only in the search's answer.

**Words.** The sites are in English and most users type in French: `vocabulary.rs`
gives the English words of a few hundred genres, moods and noises, written by hand (no
service translates). When nothing says every word typed, a second search keeps only
those of the vocabulary: "chien qui grommelle" then finds dogs. Single words read aloud
for dictionaries, thousands of files of Wikimedia Commons, are left out by their
category.

**Known songs.** The sites asked hold none, except by mistake: titles such as "type
beat", "remix" or "cover" are dropped, because that is where unlicensed songs hide. The
list says that Kadr cannot provide known songs, and what to do instead.

**What leaves the device.** The words typed, to those sites, over HTTPS, with
`Kadr/<version> (open source video editor)` as the program's name. No cookie, no
referrer, no identifier, nothing about the project. `web.rs` is the only file of the
crate that opens a connection: it accepts a short list of hosts and follows redirects
by hand, at most four, each checked against the same list. The interface only ever sends the back
end the identifier of a sound the back end gave: a page cannot make it fetch an
address.

**A site that is busy** (429, 503, or an answer that says so) is left alone for the
time it asks. The other sources go on, and the list says that some results may be
missing. A search left for another one asks nothing more. Rows are only added under those shown: none moves under the pointer.

**The file.** A sound chosen is fetched to a temporary file, continued with a `Range`
request when it was cut, and checked: size, first bytes, then a real reading by the
app's media backend. It then goes beside the project, in `<project> - Sounds/`
(on a phone, in the app's media folder), and becomes an ordinary media of the project:
nothing in the project file depends on this feature, whose format does not change.

**The credit** is a small text file beside the sound (`<file>.credit.json`), not a new
field of the project: the format stays at 15, and a project given to an older Kadr
loses nothing. The credits of a project are those of the sounds its clips really play,
in English whatever the interface's language, as the licences write them. They are
offered at the two moments they are useful: in the *Sounds* tab, and once an export is
finished, for the sounds that file holds.

**Length.** Music usually lasts longer than the video, and an edit lasts as long as its
longest track: three minutes of music under twenty seconds of pictures would export
three minutes. Music added therefore ends with the last picture, with a one-second
fade, when at least one second of picture follows the playhead. *End with the video*
does the same for any sound. The video may also be cut while a sound is on its way: one
asked for at a moment that is gone starts with the video, instead of going on alone
over black (`start_still_in_video`).

### On the phone

The search, the files and the credits are the same crate and the same five commands
(`apps/mobile/src-tauri/src/sound_search_commands.rs`). What is the phone's own:

- **One way in.** *Music* and the empty sound lane, which opened the file picker, open
  one sheet instead: *From my phone* is its first line, the search is under it. The
  keyboard waits for a tap in the field, and the list stands on it while one types
  (`BottomSheet`, `answersTyping`).
- **The files** go to the app's media folder, as those of the photo picker do. The part
  of a file being fetched is in the app's cache folder, which Android may empty.
  Their names are limited in bytes too, as Android counts them.
- **Opening, creating or closing a project** stops the downloads
  (`MobileState::replace_project`), and so does a page that starts again: it has
  forgotten what the last one asked for.
- **A sound that lands** closes the sheet and is selected on its lane, with a light
  vibration, when the user only waited for it. If anything else was done since the
  tap, a scroll of the list included, only a notice says that it is there. The sheet
  never closes within half a second of the tap: a file already on the phone lands at
  once, and the second tap of a double tap would fall on the timeline. While a sound is
  downloaded, the screen stays on, and a line under the top bar says how far it is, that
  sheet closed or not. The export's sheet says that the sound will not be in the file,
  and leaving the project says that it was not added.
- **Music asked for with the playhead on the last picture starts with the video.** The
  playhead stays there once everything has played, and cannot go further: three
  minutes of music would follow the last picture. An effect goes where it is asked.
- **The credits** are offered in the export's sheet, for the sounds of that file.
  They are copied with the page's old *copy* command, which needs no permission: the
  clipboard's own interface may ask for one, and a web view has nobody to ask. When
  neither way works, the text itself is shown, to copy with a long press.
- **HTTPS.** The certificates trusted are compiled into Kadr (`rustls` with
  `webpki-roots`), so nothing of Android's own store is asked. The `INTERNET`
  permission is in the main manifest: release builds have it too.

## Consequences

- The search depends on sites Kadr does not control. Each source is one file behind one
  trait (`SoundSource`): one that changes its answers breaks alone, and is fixed or
  removed alone. The effects are found without a connection.
- The sites' own classification decides what is found: for some genres (lo-fi, hip-hop)
  the choice is smaller than on services that need a key.
- A sound is heard from the first 1.5 MB of a piece of music, not whole: enough to
  choose, and four times less to fetch.
- Moving a project to another computer takes its sounds folder too, like any media.
  Without the `.credit.json` files the sounds play, but the credits are no longer listed.
- `kadr-app-backend` has the feature `sound-search`, so an app can be built without any
  of this.
- Tests never reach the sites: they read answers saved in the repository, given by a
  server on `127.0.0.1`. A site that changes its answers is therefore seen by users
  first; `cargo run -p kadr-sounds --example search_sounds` asks the real ones by hand.

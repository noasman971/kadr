# Resuming Kadr on the laptop (written on the desktop PC on 2026-12-23)

This branch, `handoff/session-2026-12-23`, only carries notes and small tools. **Never merge it.**
Once the phone has the APK, delete it and the draft release `apk-2026-12-23`, with the owner's OK. Never
publish that release: it would create a tag.

## Where things stand on 2026-12-24 (read this first; the rest is from the 23rd)

- **All the code is in `main`** (`8a3c30f`, #88), and no pull request is open. Since the 23rd: a phone's
  preview reads originals small and its GPU reads large videos (decisions 0073 and 0074), clicks that are
  felt and edges that hold on the timeline (0148, #86), the preview zoomed to place a blur (0149, #87),
  and CI jobs started again when GitHub has no computer for them (#88, checked on GitHub).
- **The owner accepted the redesigned editor on their phone** (the APK "v3"). The APK "v4" of the 24th
  (#86 and #87) was sent to them as a file, and was only checked on the emulator. **Next step: hear how
  the clicks feel.** If they are still too faint, the choice is in `HapticFeedback.kt`.
- **The phone's Kadr carries the laptop's debug key**, which is not in this repository and never goes
  there (it is public). An APK built on the desktop PC is refused by the phone until it is signed with
  that key: sign it again on the laptop (`handoff/scripts/resign-apk.ps1`), or have the owner carry the
  laptop's `debug.keystore` to the desktop PC themselves, kept beside that computer's own, not over it.
- APKs reach the phone as files the owner opens there; there is no USB cable. `adb` works over Wi-Fi
  only, with a port that changes each time.
- `main`'s checks are all green, macOS included, at the second attempt: "Retry CI" (#88) started the
  macOS job again by itself.
- Still waiting for the owner: the end test of phase 7 (`v0.8.0`), the checks of 8h and 8i (`v0.9.0`),
  and their OK before this branch and the draft release `apk-2026-12-23` are deleted.

To resume on the desktop PC: `git switch main`, `git pull --ff-only`, `git fetch --prune`, then read
`docs/status.md` and this page.

## In one minute

- **All the code is in `main`.** The phone's redesigned editor (phase 9t) is merged: #78, #79, #80,
  #81, and #82 for the notes. No pull request with code is open, no work is half done, and nothing
  was left uncommitted on the desktop PC.
- **CI is green on `main`** (fea90d2), macOS included. The two failures before it were macOS jobs
  cancelled because GitHub had no machine to give.
- **The APK is built, and has never run on a real phone.** That is the next step, and it is the owner's.
- Nothing else starts before the owner has tried it, unless they ask.

## Never uninstall Kadr from the phone

Uninstalling erases the projects on the phone. The owner's trial APK of 2026-12-22 was made on the
laptop, so the phone's Kadr should carry the **laptop's** debug key (step 4 below checks it), and the
new APK carries the desktop PC's: Android refuses one over the other.

- **`scripts/run-android-trial.ps1` uninstalls by itself** when the signatures differ
  (`Install-Apk`, "uninstalling it first"), and makes a new key when the computer has none. Until that
  is fixed (see below), on the owner's phone it is only used with `-BuildOnly` or `-SkipInstall`.
- `adb install -r` alone is safe: it refuses, and changes nothing.

## Installing the APK from the laptop

The laptop has the right key: no USB stick and no new build are needed. `adb` is in
`%LOCALAPPDATA%\Android\Sdk\platform-tools` when it is not on the `Path`; `<phone>` is the phone's
name in `adb devices`. The folders are examples: keep them outside any Git repository.

1. Bring the laptop's copy up to date. If `git status` shows work that is not committed or not
   pushed, stop there and tell the owner.

   ```powershell
   git status
   git switch main
   git pull --ff-only
   git fetch --prune --tags
   ```

2. Get this branch and the APK (a draft release, which only the owner's GitHub account sees), and
   check the APK:

   ```powershell
   git worktree add D:/kadr-work/handoff origin/handoff/session-2026-12-23
   gh release download apk-2026-12-23 --repo noasman971/kadr --dir D:/kadr-work/apk
   (Get-FileHash D:/kadr-work/apk/kadr-2026-12-23-telephone.apk).Hash
   ```

   It must say `671386E02635B52ECBB14416AC8211CA8E6C24A0A59FA18204C63D208B599DE4`.
3. **Copy the phone's projects to the laptop first**, with the owner's OK: their videos come with
   them, so it can be large. Then look that `Projects` and `Media` arrived.

   ```powershell
   adb -s <phone> pull /sdcard/Android/data/org.kadr.mobile/files D:/kadr-work/phone-backup
   ```

4. Take the phone's own Kadr, and sign the new one with the laptop's key. The script says whether
   both signatures are the same, and stops when they are not:

   ```powershell
   $installed = (adb -s <phone> shell pm path org.kadr.mobile) -replace '^package:', ''
   adb -s <phone> pull $installed D:/kadr-work/apk/phone-kadr.apk
   powershell -ExecutionPolicy Bypass -File D:/kadr-work/handoff/handoff/scripts/resign-apk.ps1 -Apk D:/kadr-work/apk/kadr-2026-12-23-telephone.apk -PhoneApk D:/kadr-work/apk/phone-kadr.apk
   ```

5. Only when it says "The same signature":

   ```powershell
   adb -s <phone> install -r D:/kadr-work/apk/kadr-2026-12-23-telephone-resigned.apk
   ```

There is no way back to the old Kadr for a project once the new one has saved it (file format 15; the
old one read 13 at most): one more reason for the copy of step 3.

The phone only answers with USB debugging on, and with Samsung's *Auto Blocker* off: the owner
turns it off, never Claude. **Remind them to turn it back on afterwards.** The USB link dropped
often on 2026-12-10: try again once `adb devices` lists the phone.

## What waits for the owner

1. **Try the APK on their phone.** What made them ask for the redesign on 2026-12-22, to look at first:
   several videos at once; real colours; no lag when a project starts; transitions never longer than
   the pictures left; a look that is neither "cheap" nor "IA"; alignment guides that vibrate; as many
   texts and transitions as in CapCut, and that kind of export panel.
2. **A two-second video straight from the phone's camera**: something colourful, no face, not sent
   through a messaging app. It says whether HDR caused the wrong colours, which is likely and not
   proven. Open it in Kadr with `adb logcat -s Kadr` running (docs/android.md, "Colours, and the log
   line of each video"), and compare with the gallery. `reports/hdr-checks.md` lists the other
   possible causes, and which are already dealt with.
3. From before: the end test of phase 7 (then `v0.8.0`), the checks of 8h and 8i (then `v0.9.0`), and
   the choice of the features that need AI, "lot 3" (docs/status.md). **No tag without their word.**

## What was checked, and what was not

On the final code (76a4d8e): `cargo test --workspace` without a failure, `cargo fmt` clean, clippy and
`cargo doc` clean in CI. On the API 36 emulator with the same code: playing, the timeline, the
transitions and their length limit, the texts, the guides, pinching, the screen kept on only while
playing, settings changed around the app, music through the real picker, a 90-second video exported
to the gallery (its pictures, title, transitions and sound looked at), an MP3 export, a freeze frame.

Not done:

- anything on a real phone: speed, hardware decoders and encoder, HEVC HDR videos, vibrations, sound;
- the engine's device tests (`scripts/run-android-tests.ps1`) and the Kotlin unit tests on the final code.

Known and left as they are:

- nothing checks the free space before a chosen file is copied into the app;
- in landscape, a camera cut-out on the side of the screen is not taken into account;
- a photo that Android's picker hands over cut short is taken as it is: the app then says that the
  picture could not be shown, and an export names the file. Seen only with a photo rewritten through
  `adb` while the picker was open (CLAUDE.md has the pitfall).

## A fix to propose first

`Install-Apk` in `scripts/run-android-trial.ps1` should refuse, and say why, instead of uninstalling,
unless a switch asks for it by name (on an emulator, for example). The warnings about it then change
too: the top of docs/status.md, docs/android.md ("Building and running it") and CLAUDE.md. The owner was
told about it on 2026-12-23: look in `main` whether it is done.

## The owner's standing instructions

They hold on every computer. Save them in the laptop's memory if they are not there.

- Answer them in **French**. Everything in the repository is in English.
- **Auto-merge without asking** (`gh pr merge <n> --auto --merge`) on every pull request Claude opens.
  Never merge someone else's.
- **Delete a session's build folder** (and its WebView2 folder) once its pull request is merged,
  without asking, after checking that no program uses it. Never one that a running session needs, nor
  the main checkout's. Any other deletion waits for a yes.
- **Usage cap:** on 2026-12-23 they asked to stop when the weekly limit reaches 60 %. Look at it before
  heavy work; after the next weekly reset, ask whether the cap still holds.
- For the phone's redesign: go fast, with several agents; wait for CI only at the end; show real
  screenshots before calling a screen done.
- **Ask before any download** (name, source, size): speech models, Android images, tools.
- Never touch the parent Git repository, the owner's own emulator (`emulator-5554`), a Kadr they have
  open, or the security settings of the computer or the phone.
- **Never put in the repository** their screen recordings, a signing key, an email address, or the
  name Windows gives their phone. The repository is public.

## What is in this branch

| Folder | Content |
|---|---|
| `scripts/` | Signing an APK again, the build environment, the Android lint, a scan for private data before a push |
| `emulator/` | The checks with real touches on an emulator, and how to run them |
| `mockup/` | The mobile front end in a browser, without an APK |
| `reports/hdr-checks.md` | The possible causes of wrong colours, each with where it stands in `main` |
| `reports/phone-trial-2026-12-10.txt` | The phone's measurements before proxies, to compare the next ones with |

What is **not** here: the conversation itself (it holds private details), the owner's screen recordings, the
signing keys, the build folders (deleted: the next build is a full one, about 25 minutes for an APK),
and the emulator's test videos.

## Which computer has what

| | Laptop | Desktop PC |
|---|---|---|
| Signing key of the phone's Kadr | yes, to confirm with step 4 | no |
| Android NDK | `ndk\30.0.16248370` | `ndk\27.1.12297006` |
| Build folders | `D:/kadr-build/<session>` | `D:/kadr-build/<session>` |

A new checkout or worktree needs its own `.cargo/config.toml` naming its build folder (CLAUDE.md,
"Repository inside OneDrive"). Decision numbers still free for the phone: 0148, 0149, 0156 to 0159.

## The prompt to start with

> Reprends Kadr sur ce PC portable. Lis d'abord `handoff/README.md` sur la branche
> `origin/handoff/session-2026-12-23`, puis aide-moi à installer l'APK sur mon téléphone sans
> désinstaller l'ancien Kadr.

# 0048. Videos from the phone: the system's photo picker, copied into the app's folder

- Status: Accepted
- Date: 2026-12-11

## Context

The mobile editor (decision 0047) starts a project from a video the user picks on
the phone. Kadr's engine and its `.kadr` files name media by **file path**, and the
MediaCodec backend opens them with `std::fs::File` (decision 0042). Android does not
give apps paths to the user's videos by default:

- the system's **photo picker** (`ActivityResultContracts.PickVisualMedia`; on
  phones without it, AndroidX falls back to the document picker) needs no
  permission and returns a `content://` address, readable through the
  `ContentResolver`, for as long as the app runs;
- reading the gallery's files by path needs the `READ_MEDIA_VIDEO` permission
  (Android 13 and later; `READ_EXTERNAL_STORAGE` before), asked at run time, and
  Google Play allows it only to apps whose main purpose needs the whole gallery.

Tauri's dialog plugin opens the document picker and returns the `content://`
address; Tauri's file system plugin can open it. Neither gives a path.

## Options considered

1. **Copy the picked video into the app's folder** (`Media/` beside the projects)
   and use the copy's path. No permission, works the same on every Android version,
   the project keeps working when the original is moved or deleted. A phone's
   storage holds the video twice, and copying takes a moment (about a second per
   100 MB on a phone's flash).
2. **Read the original by path** with `READ_MEDIA_VIDEO`: no copy, but a
   permission prompt before the first project, a Play Store justification, and a
   project that breaks when the user deletes the original from the gallery.
3. **Keep the `content://` address** in the project and open it through the
   `ContentResolver` each time (a file descriptor handed to the engine): no copy,
   but `.kadr` files would name something that is not a path (the format, the
   desktop and the validation rules expect paths), and the access lasts only
   until the app stops unless the picker's address can be kept
   (`takePersistableUriPermission`, which the photo picker allows only on recent
   Android versions).

## Decision

**Option 1.** A small Kotlin plugin of the app itself (`MediaPickerPlugin`,
registered from Rust with `register_android_plugin`, kept by Tauri's ProGuard rules
for `@TauriPlugin` classes) opens the photo picker for videos and copies the
chosen one into the app's `Media` folder, under its own name (a number added if
the name is taken), on a background thread. The Rust command that started it then
creates the project from the copy. Cancelling the picker is not an error. The
app's folder is the app's own external folder (`Android/data/org.kadr.mobile/files`),
where `adb` reaches the projects, copies and exports for tests.

## Consequences

- Each video edited on the phone takes its size again in the app's folder, until
  the user deletes the project (a later slice) or uninstalls the app. The copy
  is what proxies (decision 0046) and exports read.
- No permission is asked to start editing.
- Option 2 or 3 can come later for very long videos, if copying them proves too
  slow or too large on a phone; the projects made by then keep their copies.
- On the computer, where the mobile app runs to work on its interface, there is no
  photo picker: the app offers the videos of its folder instead, as the trial did,
  which is also how tests and measurements start a project on a phone.

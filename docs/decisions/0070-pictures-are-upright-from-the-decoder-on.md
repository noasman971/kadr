# 0070. Pictures are upright from the decoder on

- Status: Accepted
- Date: 2026-12-02

## Context

A phone held vertically stores pictures lying on their side and writes a rotation (a
*display matrix*) in the file. Players apply it. Kadr did not: the owner's phone
videos (iPhone and Android, all 1920 × 1080 or 3840 × 2160 with a quarter turn) were
shown lying down in the preview, the thumbnails and the proxies, and projects stored
their size as 1920 × 1080.

Questions to answer: where the rotation is applied, what picture sizes, crops and blur
regions mean, and what happens to projects and proxies made before.

## Options considered

1. **Where to apply it.**
   1. In the clip's transform, at import: no decoding work, but every clip of the file
      would carry a 90° rotation and a scale the user never asked for, "Reset" would
      lay it down again, and Claude's pictures, thumbnails and the blur analysis would
      still see a lying picture.
   2. In the renderer, as a property of the source: free on the GPU, but each reader of
      pictures (CPU renderer, tracker, thumbnails, Claude's pictures, blur overlay)
      must remember it, and regions are in lying coordinates somewhere.
   3. In the media backend, right after decoding: one place, and nothing above it knows
      rotations exist. It costs a copy of each shown frame.
2. **Old projects.**
   1. A new file format version and a migration: a migration only sees JSON, and the
      rotation is in the media file. Two open pull requests also change the format.
   2. Correct the project when an interface opens it, by asking the media backend.
   3. Nothing: the user re-imports. Blurs would be in the wrong place, showing a face
      that was hidden.

## Decision

- **Option 1.3.** Every picture, picture size and proxy a `MediaBackend` gives is
  upright. The FFmpeg backend reads the stream's display matrix
  (`ffmpeg/display_matrix.rs`) and turns frames after their conversion
  (`picture_turning.rs`): whole pixels are copied, in parallel blocks. Only turns that
  show in the size are applied: quarter turns, mirrored or not, of pictures that are
  not square. Half turns and mirrors are left as stored, as before: an old project
  with a blur on such a video could not be recognised, and its blur would silently
  leave the face it hides.
- `PictureOrientation` (`kadr-core`) says how stored pictures are turned, and turns
  sizes, regions and crops.
- Proxies are written upright, without a rotation; `PROXY_FORMAT_VERSION` is 2, so
  older ones are remade.
- **Option 2.2.** `kadr_engine::project_files::open_project_file` corrects media files
  whose project size is exactly the stored, lying one: their size, and the crops,
  blur regions and stabilisations (camera paths measured on the lying pictures, since
  phase 8d) of their clips. The file format does not change. Positions, scales and
  rotations are the user's, relative to the canvas, and are kept.
- Opening a project in file mode only describes files Claude may read. In the app, the
  window's project is corrected with the app's own access, which shows and exports all
  its media anyway.
- **Pictures always have the shape the project describes.** A file that cannot be read
  at opening (unplugged drive, folder not allowed) keeps its lying size. Everything
  that uses a project's crops, blurs and stabilisations opens pictures with
  `open_video_source_as_described`, which then gives them lying too, and the composer
  skips its (upright) proxy. Nothing is half turned; the project is corrected the next
  time it is opened with the file. A proxy's size is the file's, not the project's.

## Consequences

- A portrait video is portrait everywhere, and the "Automatic" format becomes 9:16.
- A clip the user turned by hand to compensate (rotation 90°) is now turned twice: the
  user resets it. Nothing tells such a rotation from a wanted one.
- Half turns, mirrors and square videos still show as stored. Applying them needs the
  project file to say whether its coordinates are upright: a format change, after the
  open pull requests that also change the format.
- Opening a project opens each media file once more (about 5 ms each on the desktop PC).
- The rotation of photos (EXIF) is not applied yet.
- A MediaCodec backend must follow the same contract.

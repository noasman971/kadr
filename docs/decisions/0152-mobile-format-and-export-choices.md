# 0152. The project's format and the export's choices on the phone

- Status: Accepted
- Date: 2026-12-21

## Context

Slice 9p of the mobile catch-up (decision 0140) brings the project's format
and the export's choices to the phone. On the computer the project
inspector sets the canvas's shape or size, the frame rate and the
background colour, and the export dialog offers MP4 (H.264 or HEVC, sizes
from 480p to 4K and fixed presets of other shapes, frame rates, five
qualities, a bit rate typed by hand, the software encoder), GIF, the sound
in M4A, WAV or MP3, and the picture at the playhead in PNG or JPEG.

Until now the phone exported an MP4 at the project's size and the
recommended quality, or the sound alone in MP3 (decisions 0049 and 0126).
Its export command took only that choice. A phone's screen fits a few rows
of chips, not the computer's dialog, and its encoders differ from phone to
phone: some write HEVC in hardware, some not at all.

## Options considered

1. The computer's whole dialog — every choice reachable, but a long sheet
   whose rarer rows (a bit rate typed by hand, the software encoder, sizes of
   another shape that change the project's format first) phone editors do
   not offer.
2. The choices phone editors offer, sent as optional fields that the back
   end lays over the phone's defaults — a short sheet; what is left out
   stays as before.

## Decision

**The second.** *Format* (with nothing selected, after *Automatic
subtitles*) opens a sheet for the shape (9:16, 16:9, 1:1, 4:5, the shorter
side kept, with the desktop's `canvasInShape`), nine background colours and
the eight frame rates the computer offers; each choice is one undo step
naming only what changes (`setCanvasSize`, `setProjectSettings`).

**The export sheet first asks what to export**: the video, its sound alone,
a GIF or the picture at the playhead. A video then chooses its resolution
(the project's size, then 480p to 4K in its shape: `exportChoicesFor` of the
desktop, its sizes of other shapes left out), its frame rate (the project's,
24, 25, 30, 50 or 60), its quality (smaller, recommended, sharper) and, only
when the phone has an encoder for it, HEVC (`get_export_formats`, the
desktop's `export_formats_of`, asked once when the sheet first opens; the
media backend measures it once per program). A GIF chooses its shorter side
(240, 320, 480) and frames per second (10 to 25), and lasts the whole
timeline or, past a minute (the engine's longest GIF), the minute from the
playhead. A picture chooses JPEG or PNG and its size. The sheet estimates
the file's size with the desktop's formulas.

**The back end takes the choices as optional fields** (`ExportChoices` in
`export_choices.rs`, `deny_unknown_fields`), laid over the phone's settings
(`editor::export_settings`: the project's size, the hardware encoder, the
recommended quality, the engine's default GIF size). `ExportJobs::start`
checks the whole export with `check_file_export` before it starts, so an
HEVC the phone cannot write, or a GIF too long, is refused at once with the
engine's reason, never in the background.

**GIFs and pictures go to the gallery's `Pictures/Kadr`** (`GalleryPlugin.kt`
chooses the `MediaStore` collection and type by the file's extension), and
are shared as pictures.

## Consequences

- Since 2026-12-22 (the redesign, decision 0147) the sheet is a panel with a tab for
  each thing to export and sliders with named steps. The bit rate, 5 to 100 Mbit/s or
  the recommended one, took the place of the three qualities.
- No bit rate typed by hand, no draft quality, no software-only encoding and
  no size of another shape on the phone: the computer keeps them.
- The sound alone is MP3 only on the phone (M4A and WAV stay on the
  computer).
- A 4K export is offered on every phone; one whose encoder cannot take that
  size fails when the encoder starts, with its reason in the sheet. The
  emulator's software encoders showed it: H.264 at 2160 × 2700 and HEVC at
  1080 × 1350 failed so. Its HEVC encoder starts at the small size the
  capabilities try, so HEVC is offered there and refused at 1080p; asking
  the encoder's sizes (`MediaCodecInfo.VideoCapabilities`) would refuse such
  an export at once.

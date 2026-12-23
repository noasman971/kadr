# 0072. HDR videos become SDR at the decoder

- Status: Accepted
- Date: 2026-12-22

## Context

Recent phones film in HDR: HEVC with 10 bits, BT.2020 colours, and an HLG or PQ curve
instead of an ordinary screen's gamma. Kadr read such a file's matrix, but knew only
BT.709 and BT.601: it dropped two of the 10 bits and showed the HLG or PQ values as if
they were BT.709, duller and greyer than filmed, in the preview, the thumbnails, the
proxies and the exports, on the computer and on Android. On a test chart, an HLG skin of
193, 149, 129 came out as 159, 141, 121.

The owner had reported that the phone's videos looked "as if a filter had been applied"
in Kadr. HDR read as SDR is the **likely** cause, not a proven one: no other fault found
in Kadr changes an ordinary video's colours that much, but none of the owner's own videos
has been examined. If they turn out to be ordinary SDR ones, the difference is elsewhere,
for example in how the phone's gallery brightens the videos it shows. The log line below
settles it.

Kadr edits and exports SDR: its renderers, colour tools, encoders and previews are
BT.709 with 8 bits. Questions to answer: where HDR becomes SDR, and how.

## Options considered

1. **Where.**
   1. In the renderers: free on a GPU, but 10-bit pictures would go through every
      layer above the decoder, and each reader of pictures (both renderers, the
      tracker, thumbnails, proxies, Claude's pictures) would have to know HDR.
   2. With FFmpeg's filters (`zscale`, `tonemap`): not in every FFmpeg build, and
      nothing for Android, where the same project would have other colours.
   3. With Android's own conversion (`color-transfer-request`): Android 12 and later,
      only on the decoders that have it, with each maker's own look.
   4. In `kadr-media`, right after decoding, with Kadr's own maths for both backends:
      one place, as for rotations (decision record 0070). It costs processor time on
      each shown frame.
2. **How to compute it.**
   1. A 3D table of the whole conversion (65 × 33 × 33 entries of Y, U, V), read with
      interpolation.
   2. The maths for each pixel, its curves read from one-dimensional tables.
3. **How bright.**
   1. The whole range scaled to fit: nothing is lost, everything is dark.
   2. The reference white shown a little under white, and highlights compressed.

## Decision

- **Option 1.4**: `kadr-media/src/dynamic_range/`, plain Rust. Pictures of videos
  tagged HLG or PQ, or with a BT.2020 matrix or primaries, leave the backend as
  BT.709, limited range, 8 bits. Every other video takes the same path as before, to
  the byte.
- **Option 3.2.** Light is counted in *reference whites*: 1.0 is 203 cd/m², the white
  of a page beside HDR video (ITU-R BT.2408). For each pixel:
  1. the HLG or PQ signal becomes light. HLG: inverse OETF, then the OOTF of a
     1000 cd/m² screen (gamma 1.2). PQ: the ST 2084 EOTF;
  2. BT.2020 light becomes BT.709 light. A colour BT.709 cannot show gets just enough
     grey, at the same luminance, to come back inside;
  3. one gain for the three colours, from the brightest of them: 1 up to 0.5, then
     an extended Reinhard curve that shows 1000 cd/m² as white. One gain keeps hues;
  4. the signal of an SDR screen, gamma 2.2, then BT.709 YUV.

  So everything up to half the reference white keeps the light the file asks for, the
  reference white is shown at 75 % of an SDR white's light (Y 209), and highlights
  keep their shapes. BT.2020 with an SDR curve only changes primaries (gamma 2.2 in
  and out).
- **The gamut comes before the tone mapping**, not after: tone mapped first, a bright
  saturated colour goes past 1 again in the matrix and has to be brought back a second
  time, abruptly. Below the knee both orders give the same colour.
- **Option 2.2.** The 3D table was measured first: HLG and PQ pack so much light into
  few codes that 65 × 33 × 33 entries were up to 7 (HLG) and 10 (PQ) codes off in Y on
  nearly grey colours, 20 to 35 on saturated ones; 65 × 129 × 129 entries were still
  up to 11 and 16 off. The maths read a table of 4096 entries from signal to light, and
  two tables with steps finer in the dark for HLG's gain and the SDR gamma. Checked
  against the exact maths on 80 586 colours of each kind: within 1 code for all but
  one in 6700 at worst, and 2.9 codes at most, on colours with a nearly black component, where half
  a code of the 10-bit source moves the exact result as much.
- **The source's precision is kept.** The FFmpeg backend reads `yuv420p10le` planes
  directly and brings other layouts to it with swscale. The MediaCodec backend asks the
  decoder for 10 bits (`COLOR_FormatYUVP010`) for these tracks only, and only when their
  profile has 10 bits or does not say. A decoder that refuses, fails, gives nothing for
  2 seconds or gives a layout Kadr cannot read before its first picture is closed, and
  another one started with 8 bits, converted the same way. Once those 8-bit pictures
  come, the failure is remembered until Kadr closes: the next videos of the same codec
  and profile are asked for 8 bits at once.
  A decoder is asked twice for 10 bits first, since a phone busy for a moment refuses
  too, and a failure is remembered for that decoder and that kind of video only, never
  once it has given a 10-bit picture.
- BT.2020 that only the decoder announces is doubted for videos of 8 or 10 bits at the
  sizes where Android guesses it (a side of 3840 pixels or more). The cost: a real
  BT.2020 SDR video of that size whose file does not say so is read as BT.709.
- **When the phone's decoder gives no picture at all**, Android's own is tried
  (`software_decoding.rs`: `c2.android.hevc.decoder` and its like for H.264, VP9, VP8 and
  AV1; none for Dolby Vision). It runs on the processor, so it is slower and only the
  second choice; without it the clip stays black and an export that holds it fails. A
  decoder that refuses to start may only be busy, so that is forgotten; one that starts
  and gives nothing is remembered until Kadr closes, by codec, profile and stored size,
  once Android's has given a picture. When neither works, the phone's failure is the one
  told.
- **On Android, what the values mean** is what the decoder's output format says, entry by
  entry (standard, range, curve), or else the track, or else what players assume. So is
  an ordinary video's matrix and range: a decoder that leaves out the range no longer
  makes a full-range video too contrasted. Two answers are not taken as they come:
  - BT.2020 without an HDR curve, for an 8-bit video whose track does not say BT.2020,
    counts as not said: Android takes untagged 4K videos to be BT.2020, and converting an
    ordinary one would redden it;
  - another standard than the track's, with no curve, means the decoder converted the
    pictures itself: the track's HDR curve is not applied a second time.
- **What is assumed** when nothing says the matrix, on every platform: BT.709 from 1280
  pixels wide or 720 lines up, BT.601 below. The width counts too since wide films
  (1280 × 534) were read as BT.601.
- **A Dolby Vision file's second track** (plain HEVC, H.264 or AV1), when Android lists
  one, is the one read, everywhere: few phones decode the first.
- **One log line per opened video** on Android (`reading_report`, given to the app by
  `MediaBackend::report_opened_videos_to`): codec type, profile and size; the track's
  standard, range and transfer; the decoder's name, the depth asked for, the depth
  obtained and why 10 bits, or the phone's decoder, were given up; the output's colour
  format, whether it has an
  `image-data`, and its own standard, range and transfer; then what Kadr made of them. No
  file name. It tells apart what looks the same on the screen: an SDR video, an HDR one
  decoded with 8 bits, and a decoder that announces other colours than the file.
- **Proxies** are shrunk with their 10 bits, then converted, then written as SDR BT.709:
  much less to convert than the original, and an ordinary video to read.
  `PROXY_FORMAT_VERSION` is 4: older ones, with the wrong colours, are remade.

## Consequences

- HDR clips match SDR clips, titles and colour tools, with nothing to set.
- Existing projects need no change, but a colour adjustment made to correct an HDR clip
  by hand now corrects a right picture: the user removes it.
- Exports are SDR. Exporting HDR would need 10 bits up to the encoders: not planned.
- The conversion costs time on each shown frame. Best of 60 frames on the owner's laptop,
  in two runs while other builds kept it busy (`conversion_speed`, an ignored test):

  | Picture | 22 threads | One thread |
  |---|---|---|
  | 3840 × 2160 | 25 to 54 ms | 71 to 99 ms |
  | 1920 × 1080 | 9 to 15 ms | 18 to 19 ms |

  The aim was 12 ms for a 4K frame; it was not reached in those conditions, and no
  quiet computer has been measured. It weighs on exports of 4K HDR clips; the preview
  plays 4K from proxies, already converted, once they are made. The desktop's preview
  thread runs its loops alone (decision 0131), so there the one-thread times count. The
  phone's preview runs them on rayon's shared threads, and the proxy maker on two or
  three of its own (`proxy_maker.rs`): before a video's proxy is ready, both convert HDR
  pictures at the same time, but the preview does not wait behind the proxy.
- Nothing was done for still pictures (HDR photos, gain maps). On the computer they
  share the videos' code, so one that FFmpeg gives as YUV with HDR tags is converted.
- Dynamic metadata (HDR10+, Dolby Vision) and a file's own peak are ignored: 1000 cd/m²
  is white for every file.
- Checked in the app on the API 36 emulator (2026-12-22), with an HLG chart in VP9 10-bit
  beside its SDR original: a skin of 194, 148, 129 is shown as 180, 141, 122, a grey of
  128 as 120, and white, 255, as 224, the reference white kept under white. HEVC could not
  be checked there: neither of the emulator's HEVC decoders (`c2.goldfish.hevc.decoder`,
  `c2.android.hevc.decoder`) reads 10 bits.
- To check on a phone, no emulator or computer can tell: what the log line says of the
  owner's own videos (above all whether they are HDR at all), that the phone's decoder
  gives P010 as Android describes it, how long a frame takes, and the look of the result.

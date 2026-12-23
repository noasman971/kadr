# Checks of the HDR conversion

## Where each point stands in `main` (read on 2026-12-23, at fea90d2)

Read in the code, not measured on a phone. The numbers follow the order of the findings below.

| | Finding | State | Where |
|---|---|---|---|
| 1 | Only the last of several videos gets a proxy | done | Every video is queued and made in turn (apps/mobile/src-tauri/src/proxy_queue.rs:51-62, proxy_maker.rs:362-373, app_state.rs:148); one small point left: a proxy already in the cache is only looked up when its turn comes (proxy_maker.rs:564). |
| 2 | Nothing on the phone says which decoding path was taken | done | One log line per opened video gives track, decoder, depths, fallback reasons and output entries (crates/kadr-media/src/mediacodec/reading_report.rs:64-119, sent at video_source.rs:473-505, wired to tag Kadr at apps/mobile/src-tauri/src/lib.rs:134). |
| 3 | Ordinary videos ignore the track's colours when the decoder is silent | partly done | The code is fixed: standard, range and curve come from the output, then the track, then the size (crates/kadr-media/src/mediacodec/color_tags.rs:208-234, unit test at 409); the full-range BT.601 device test asked for does not exist (only BT.709 limited, video_proxy.rs:630). |
| 4 | iPhone Dolby Vision 8.4 files: Kadr takes the first video track | done | A plain HEVC, H.264 or AV1 track beside the Dolby Vision one is chosen everywhere (crates/kadr-media/src/mediacodec/stream_details.rs:77-90, used by probe.rs:43-59); no trial with a real iPhone file is recorded. |
| 5 | HDR frames are always converted at full size | still open | VideoFrameSource has no size hint (crates/kadr-media/src/backend.rs:303-325), so previews and thumbnails from originals convert the whole frame (mediacodec/video_source.rs:726-727); only the proxy maker shrinks first (video_source.rs:750-757), and the lookup tables are unchanged. |
| 6 | Preview shares its threads with the proxy maker; decision 0072 wrong | done | The proxy thread has its own pool of 2 or 3 threads (apps/mobile/src-tauri/src/proxy_maker.rs:498-523) and the sentence is corrected (docs/decisions/0072-hdr-videos-become-sdr-at-the-decoder.md:141-145); the measurement on a phone is not done. |
| 7 | Fallback learnt per source; 8-bit HLG or PQ takes failing road | done | 10 bits are asked only for a 10-bit or unknown profile (crates/kadr-media/src/mediacodec/stream_details.rs:124-125), failures are remembered for the whole program (ten_bit_decoding.rs:163-194), and the first picture has a 2 s limit (video_source.rs:82, 510-513). |
| 8 | Fallback opens a second decoder while the failed one is open | done | The decoder is an Option, dropped before the new one starts (crates/kadr-media/src/mediacodec/video_source.rs:326-338). |
| 9 | 10-bit files not saying HDR get 8 bits, never 10 | still open | 10 bits are asked only when the track itself says HDR or BT.2020 (crates/kadr-media/src/mediacodec/color_tags.rs:274-281), and the fallback only goes from 10 to 8 (video_source.rs:408-415); new since: Android's software decoder is tried when the phone's gives no picture (416-438). |
| 10 | 10-bit 4:2:2 (APV) not handled; unknown layout guessed over | partly done | An unreadable 10-bit image-data is now an error, so 8 bits are tried (crates/kadr-media/src/mediacodec/picture_layout.rs:249-260, test at 1081); P210 is still never asked for (video_source.rs:838-841) and video/apv has no message of its own. |
| 11 | Merged entries can mix decoder SDR colours with the track's HDR curve | done | An ordinary standard other than the track's, with no curve, now means SDR (crates/kadr-media/src/mediacodec/color_tags.rs:226-228 and 246-253, test at 525); a decoder that converts and says nothing stays undetectable. |
| 12 | Update remakes every phone proxy and leaves old files on disk | partly done | Older versions' files are deleted when the cache is first used (crates/kadr-engine/src/proxies.rs:711-724, called at 500 and 540); SDR proxies are still remade too, version 4 applying to all (proxies.rs:78 and 508). |
| 13 | Nothing on the phone shows a video's real colours | partly done | Same finding as the second one: the log line exists (crates/kadr-media/src/mediacodec/reading_report.rs:64-119), but the Measure screen shows only the renderer and proxy, no HDR or 10-bit (apps/mobile/src/lib/components/MeasureScreen.svelte:65-66). |
| 14 | Samsung's gallery may be the one boosting colours | not verifiable | Not a code defect: decision 0072 names the gallery's brightening as a possible cause (docs/decisions/0072-hdr-videos-become-sdr-at-the-decoder.md:17-20); the comparison on the owner's phone is still to do, and the Video brightness setting to check is written nowhere but in this report. |
| 15 | HDR videos stay dimmer in Kadr than in the gallery | still open | The knee is still 0.5 (crates/kadr-media/src/dynamic_range/transfer_curves.rs:25), white 255 is shown as 224 (docs/decisions/0072-hdr-videos-become-sdr-at-the-decoder.md:150-152), and neither app's front end says HDR is shown and exported in SDR; the owner has to choose. |
| 16 | Ordinary video's matrix and range come from the decoder only | done | Same finding as the third one; the fix asked here is complete, merge and unit test included (crates/kadr-media/src/mediacodec/color_tags.rs:208-234 and 258-270, test at 409-442). |
| 17 | Untagged wide videos under 720 lines are read as BT.601 | done | BT.709 is assumed from 1280 pixels wide or 720 lines up, for both backends (crates/kadr-media/src/video_frame.rs:38-46, used at ffmpeg/picture_conversion.rs:95 and mediacodec/color_tags.rs:265); an untagged 848x480 file stays BT.601. |
| 18 | Android's extended colour-standard numbers treated as not said | done | Extended and vendor numbers are decoded into matrix and primaries (crates/kadr-media/src/mediacodec/color_tags.rs:83-133, test at 549). |
| 19 | BT.2020 with ordinary curve believed on the decoder's word alone | done | It counts as not said when the track does not say it and the video has 8 bits, or is of a size Android guesses as BT.2020 (crates/kadr-media/src/mediacodec/color_tags.rs:218-224, tests at 461 and 491). |
| 20 | Proxies rely on colour tags surviving; only BT.709 limited tested | still open | An ordinary proxy is still written in its source's matrix and range (crates/kadr-media/src/mediacodec/video_proxy.rs:173-183), its description stores no colour space (crates/kadr-engine/src/proxies.rs:334-343), and the test covers BT.709 limited only (video_proxy.rs:630-650). |
| 21 | Samsung Log videos look flat in Kadr | still open | Any curve but HLG and PQ is still read as SDR (crates/kadr-media/src/mediacodec/color_tags.rs:175-180), and the documentation line suggested is missing: docs/rendering.md:258-259 only says log LUTs suit log footage. |
| 22 | Video players may use a slightly lighter curve than Kadr's canvas | not verifiable | The shader still writes BT.709 values straight to the canvas (apps/desktop/src/lib/preview/yuvFrameRenderer.ts:36-45), unchanged as the report advised; only a side-by-side on the phone can tell. |
| 23 | Photos: colour profile ignored, Display P3 loses saturation | partly done | Photos the phone app rewrites (HEIC, turned, too large) become sRGB (apps/mobile/src-tauri/gen/android/app/src/main/java/org/kadr/mobile/MediaPickerPlugin.kt:476); JPEG, PNG and WebP copied as they are (437) are still decoded without their profile (crates/kadr-media/src/mediacodec/still_image.rs:117-121). |
| 24 | Preview shader reads texture coordinates in medium precision | still open | The fragment shader still says precision mediump float (apps/desktop/src/lib/preview/yuvFrameRenderer.ts:30). |

Still worth asking the owner about: HDR videos look dimmer in Kadr than in the gallery (15), and
the gallery itself brightens videos (14).

---

**What follows was written on 2026-12-22, on the branch `fix/hdr-colours`, before it was corrected
and merged.** Its "not fixed" and its line numbers are of that day.

None of these findings was fixed on the branch then. The main one to remember: that HDR is the cause of the owner's wrong colours is **likely, not proven**. Decision record 0072 says it as a fact and must be reworded. A short video straight from the phone's camera settles it.

# Android path

## In a phone project with several videos, only the last one gets a proxy, so HDR clips are previewed from their HDR originals (high, traced in the code)

- **Where:** apps/mobile/src-tauri/src/proxy_maker.rs:139-143 and 189-193; caller apps/mobile/src-tauri/src/editor_commands.rs:387-393 (also :147)
- **Evidence:** Older than the branch: the same `is_latest` test is in 219c56a. It undoes the branch's cost argument, 'the preview plays 4K from proxies, already converted' (decision 0072).

`show_project` calls `make_proxy_of` in a loop for every video. Each call raises `latest_request`, and the proxy thread skips every request that is not the latest. The skipped videos are not even looked up in the cache, so a proxy that already exists is not listed. Their status stays 'Making 0 %'. Adding a second video also stops the first one's proxy.

What the user sees: after reopening a project of several videos, all but the last (at best also the first, if the thread wins the race) are decoded from the original. On this phone a jump in a 1080p original takes 191 to 214 ms in the engine (docs/android.md). Every frame shown now also gets a full-size HDR conversion.
- **Fix:** Queue the videos instead of keeping only the latest request. List every proxy already in the cache first, then make the missing ones one by one. Cancel only when the project changes. Keep 'latest wins' for the Measure screen.

## Nothing on the phone says which path was taken, so the unproven cause stays unproven after a trial (medium, traced in the code)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:616-621 and 323-333
- **Evidence:** A refused P010 set-up is dropped by `if let Ok(decoder)`. A failure before the first picture is dropped by `decoded_frame.is_err()`. Neither the reason, the depth obtained, the track's colour entries nor the output format's entries are logged or shown. No code in apps/mobile or kadr-app-backend shows the depth or codec either.

If the owner still finds the colours wrong, these cases look the same: SDR file; HDR file decoded with 8 bits; decoder that says other colours than the track; conversion that works but looks different from the gallery's HDR display.
- **Fix:** Before the trial, record once per opened source: codec type, profile, the track's standard/range/transfer, decoder name, depth asked and obtained, the output format's colour-format/standard/range/transfer, whether image-data was present, and the fallback's reason. Write it to logcat (tag Kadr) or show it on the Measure screen. It needs no personal data.

## Ordinary videos do not use the track's colour entries when the decoder says nothing: a second possible cause of 'as if a filter' (medium, suspected)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:436-444 and crates/kadr-media/src/mediacodec/codec_support.rs:183-194
- **Evidence:** The branch adds `.or(self.track_colors)`, but only for `colors_to_convert`. The `color_space` of an ordinary picture is still read from the output format alone. A missing range becomes Limited, and a missing standard becomes a guess from the height.

For a full-range BT.601 file (yuvj420p), a decoder that leaves out `color-range` would show it with too much contrast and crushed blacks. That is another way to get 'not the original colours', although the file said the right thing.

Missing fallback: traced. A phone decoder that leaves these entries out: suspected. No test covers a full-range file or its proxy on Android.
- **Fix:** Build the ordinary `YuvColorSpace` from the merged tags (output, then track, then height). Add a full-range BT.601 fixture to the device tests, read directly and through its proxy.

## iPhone Dolby Vision files (profile 8.4) probably cannot be opened: Kadr takes the first video track (medium, suspected)

- **Where:** crates/kadr-media/src/mediacodec/probe.rs:37-52, used at video_source.rs:171
- **Evidence:** Older than the branch, but the branch counts `video/dolby-vision` among the formats it handles.

AOSP's MPEG4Extractor gives a backward-compatible Dolby Vision file two video tracks: `video/dolby-vision` first, then a plain HEVC one linked right after it (frameworks/av main, media/module/extractors/mp4/MPEG4Extractor.cpp). An AOSP-derived commit maps the `dvvC` box to the Dolby Vision type, and iPhone files carry it on an `hvc1` track.

`find_track` returns the first `video/` track. With no Dolby Vision decoder, `start_decoder` fails with 'this phone has no decoder for video/dolby-vision', although the HLG HEVC track beside it is readable. Whether the owner's phone has such a decoder was not checked.
- **Fix:** In `find_track`, when the first video track is Dolby Vision and an HEVC, AVC or AV1 video track follows, choose that one. Its base layer is ordinary HLG or PQ, which the conversion handles. Use the same choice in probing, `describe_video_stream`, the source and the proxy maker.

## HDR frames are always converted at full size, even for a thumbnail or a preview composed at half size (medium, suspected)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:448-470 and 531-550; crates/kadr-engine/src/media_overview.rs:89-91
- **Evidence:** Only the proxy maker shrinks before converting. A 4K HDR thumbnail about 100 pixels wide converts 8.3 million pixels, then averages them. A 4K canvas composed at 1920 × 1080 converts four times too many.

Measured on the computer: 71 to 99 ms per 4K frame and 18 to 19 ms per 1080p frame on one thread (about 9 to 12 ns per pixel), 25 to 54 ms and 9 to 15 ms on 22 busy threads.

Estimate for this phone, within a factor of 2 to 3:
- 4K frame on all cores: 15 to 60 ms.
- 1080p frame on all cores: 4 to 15 ms.
- 4K HDR export at 30 fps: 27 to 108 s more per minute of video.
- 1080p HDR preview before its proxy: about 12 to 30 ms per frame, against 7 to 13 ms measured for SDR. That just fits a 33 ms frame, with no margin while a proxy is being made.
- 4K HDR preview before its proxy: probably under 30 fps.
- Thumbnail: 4 to 60 ms on top of a jump of about 200 ms.
- Decoder-buffer copy: twice as large with P010, 24.9 MB per 4K frame, paid for every frame decoded on the way of a jump.
- **Fix:** In order of gain:
1. Give `VideoFrameSource` a 'size needed' hint and use the existing `StoredPicture::shrunk_to` first. That is 4 times fewer pixels for a 4K preview, and hundreds of times fewer for thumbnails.
2. Replace the HLG gain table and the gamma 2.2 table with a vectorised power (log2/exp2 on the float's bits). HLG reads 7 table entries per pixel, and NEON has no gather instruction, so those reads are scalar. The gain, perhaps 1.5 to 2 times, needs measuring on the phone.
3. Store the gamma table as 8 or 16 bits: the three tables take 56 KB, more than some cores' L1 cache.

Little to expect from the other ideas: U and V offsets are already computed once per 2 × 2 block, rows already go 32 pixels at a time in two-row tasks, and real 10-bit pictures rarely repeat values.

## The phone's preview shares its processor threads with the proxy maker; decision 0072 says the opposite (medium, traced in the code)

- **Where:** apps/mobile/src-tauri/src/preview_engine.rs:166-220; docs/decisions/0072-hdr-videos-become-sdr-at-the-decoder.md, Consequences
- **Evidence:** Decision 0072 says 'The preview's thread runs its loops alone (decision 0131), so there the one-thread times count'. That holds only for the desktop's worker (kadr-app-backend/src/media_workers.rs:276). The mobile preview thread never calls `run_parallel_loops_on_this_thread`: its conversion runs on rayon's global pool.

The proxy maker's shrinking and conversion run on that same pool, at the very moment the preview has no proxy yet. Decision 0131 measured the effect on the laptop with other programs busy: 64 ms median (390 ms at 95 %) on the shared pool, against 21 to 30 ms on one thread. The new conversion adds work to both sides.
- **Fix:** Give the proxy maker its own small pool (2 to 3 threads), so it never holds up a preview frame. Then measure the preview with one thread and with the pool on the phone, and correct the decision's sentence.

## The fallback is learnt per opened source, and HLG or PQ files with 8 bits always take the failing road (low, traced in the code)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:186-197; crates/kadr-media/src/mediacodec/stream_details.rs:62-77
- **Evidence:** Within one source it is right: `requested_depth` stays at 8 bits after a fallback, so later jumps do not try again. But each clip has its own source in the frame composer, as do the thumbnails, the proxy maker and the export, and each one tries P010 again.

`sample_layout_for` answers 10 bits as soon as the curve is HLG or PQ, even when the profile says 8 bits (its unit test asserts HEVC Main with HLG gives 10). Such a file, for example re-encoded to 8 bits with its tags kept, is asked for P010. On Android 13 and later, AOSP then refuses the 8-bit picture and reports a fatal error after 6 tries, so every opening starts two decoders. If a decoder hung instead of failing, each opening would wait the 10 s of `STALLED_CODEC_TIMEOUT` (suspected).
- **Fix:** Ask for P010 only when the profile is a 10-bit one or unknown. Remember a failure for the whole program, by codec type and profile, so later sources start with 8 bits. Use a shorter stall limit, about 2 s, before the first P010 picture.

## The fallback opens a second decoder while the failed one is still open (low, traced in the code)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:272-285
- **Evidence:** `start_decoder_again` creates and starts the new decoder before `self.decoder = decoder` drops the old one. For a 4K 10-bit HEVC video, two hardware decoders are briefly held, beside those of the preview, the proxy maker and up to six kept by the thumbnail maker. If the first failure came from a lack of codec resources, the second attempt is likely to fail for the same reason, and the video is reported as unreadable.

The order existed before for jumps; the branch now relies on it for recovery. Order: traced. Failure on a real phone: suspected.
- **Fix:** Hold the decoder in an `Option`, drop it, then start the new one.

## 10-bit files that do not say HDR in the container are asked for 8 bits, with no attempt at 10 if that fails (low, suspected)

- **Where:** crates/kadr-media/src/mediacodec/color_tags.rs:72-80; video_source.rs:325-330
- **Evidence:** Two cases:
- A Main10 file whose HDR tags are only in the HEVC stream, not in the container. The track says nothing, so 8 bits are asked for. The decoder's output format may then say HLG, and the picture is converted from 8 bits: right colours, more banding.
- A 10-bit BT.709 file. AOSP (Android 13 release) refuses a 10-bit picture for a client that asked for an 8-bit format ('Bit depth of client: %d and component: %d differs'). A decoder that cannot reduce to 8 bits therefore fails, and Kadr has no attempt from 8 to 10. The same happens on main.
- **Fix:** Ask for P010 for every 10-bit profile, falling back to 8 bits. `read_picture` already rounds P010 to 8 bits for ordinary colours. Or at least try P010 when 8 bits fail before the first picture.

## 10-bit 4:2:2 video, such as the APV this phone can record, is not handled, and an unknown layout description is guessed over (low, suspected)

- **Where:** crates/kadr-media/src/mediacodec/picture_layout.rs:205-213 and 250-254
- **Evidence:** The owner's phone records APV 4:2:2 10-bit, HDR by default in that mode according to Samsung's developer page. Android's format for it is P210 (`COLOR_FormatYUVP210`, API 36), which Kadr never asks for. From AOSP's depth and sampling checks, both the P010 and the 8-bit requests should end in an error, so the clip is unreadable, as on main (suspected).

Separately, traced: when `image-data` is present but not understood, `from_format` falls back to `color-format`. After a P010 request that entry can simply echo 54 (Android 12 passes it through), so a 4:2:2 or planar 16-bit picture would be read as P010 4:2:0 and shown scrambled, with no error.
- **Fix:** If `image-data` is present but unusable, return an error so the 8-bit attempt runs. Later, ask for P210 for 4:2:2 10-bit tracks and average the colour rows. Until then, give a clear message for `video/apv`.

## Colour entries are merged one by one, which can mix the decoder's SDR colours with the track's HDR curve (low, suspected)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:436-438; crates/kadr-media/src/dynamic_range/source_colors.rs:95-102
- **Evidence:** A decoder that converts to SDR and announces everything is believed: `sdr_output` in the unit test gives no conversion, so nothing is converted twice.

One that announces only BT.709 and leaves the curve out gets the track's HLG or PQ curve on a BT.709 matrix and primaries: converted twice, dull and wrong. One that says nothing at all is also converted twice, and that cannot be detected. No decoder doing this was found: Kadr sends no `color-transfer-request`, and AOSP then passes 0.
- **Fix:** When the output names a standard different from the track's and no curve, take SDR as its curve. Log the case.

## The update remakes every phone proxy, SDR ones included, and leaves the old files on disk (low, traced in the code)

- **Where:** crates/kadr-engine/src/proxies.rs:78 and 292-300; apps/mobile/src-tauri/src/proxy_maker.rs (PROXY_FOLDER_LIMIT_IN_BYTES)
- **Evidence:** On a phone every video has a proxy, so version 4 throws them all away although only HDR and BT.2020 ones were wrong. Until each is remade, scrubbing goes back to about 200 ms per jump.

The old files are never found again, because the version is part of the name. They go only when the folder passes 2 GB and a new proxy has just been made.
- **Fix:** Delete proxies whose description has another version when the proxy thread starts. Optionally keep version 3 proxies of videos that need no conversion.

**What is right:** Method: I read the code of commit d9af107 and AOSP / Android documentation, the latter through a page-reading tool that summarises, so check exact AOSP lines before quoting them. No build, no device, no file changed.

**When P010 is asked.** Only when the track is tagged HLG, PQ or BT.2020 and counted as 10 bits (color_tags.rs:72-80). Ordinary files take the old path. The constant is right: Android documents `COLOR_FormatYUVP010` as 54, added in API 33, 24 bits per pixel, little-endian, the 10 bits in the high part of 16. `P010_UNUSED_LOW_BITS = 6` matches.

**What decoders answer.**
- AOSP sits between Qualcomm's decoder and Kadr. In byte-buffer mode it describes the picture in `image-data` (10 bits in 16, offsets and steps in bytes, size already cropped). Kadr reads that first and correctly.
- UBWC and Qualcomm's own formats should therefore not reach Kadr on Android 13 and later.
- The buffer length AOSP gives covers the last 2-byte sample, so the size check does not refuse good pictures.
- `stride` is in bytes. The guess for a stride counted in pixels cannot misfire on a valid one.
- Setting up a decoder with an unsupported colour format is not an error in AOSP's CCodec. The useful check is therefore the second one, before the first picture, and the branch has it.

**Decoder that accepts P010 but gives 8 bits.** Android 13 and later: AOSP refuses the picture, retries 5 times, then reports a fatal error, and Kadr restarts with 8 bits. Android 12 has no such check there, and `image-data` then says 8 bits, which Kadr reads as 8 bits.

**Is P010 likely on this phone?** Yes. A CTS commit (platform/cts eb289add187) requires P010 from codecs with 10-bit profiles on devices launched with Android 13 or later that have an HDR display.

**Fallback.**
- No leak: dropping a codec calls `AMediaCodec_delete`, which releases it and always returns OK, so the `ndk` crate's `unwrap` in `Drop` cannot panic.
- It goes back to the last jump and is tried once per opened source, not at each jump.

**Kinds of files.**
- HLG and PQ in HEVC Main10, HDR10+ included (its dynamic data is ignored): right.
- BT.2020 with an SDR curve: only the primaries change.
- Full-range 8-bit BT.601: untouched by the branch.
- 10-bit BT.709: decoded with 8 bits, as before.

**Encoders.** They refuse 10-bit layouts and are tagged BT.709, limited range, SDR.

**Proxies.** The version is in both the file name and the description, so version 3 proxies can never be shown again. Meanwhile the preview, thumbnails and project covers read the original, correctly converted. Phone thumbnails are only kept in memory. No old wrong colour survives the update.

**The suspected cause is plausible.**
- A Samsung community post says HDR recording in HLG became the default with the Galaxy S25. I found no source for the owner's phone.
- Android hands the original file to an app that declares nothing about HDR, and Kadr's manifest declares nothing, so the picker does not turn it into SDR.
- On main such a file was read as BT.709, which gives a washed-out look.

Main sources:
- https://android.googlesource.com/platform/frameworks/av/+/refs/heads/main/media/codec2/sfplugin/CCodec.cpp
- https://android.googlesource.com/platform/frameworks/av/+/refs/heads/android13-release/media/codec2/sfplugin/Codec2Buffer.cpp
- https://android.googlesource.com/platform/frameworks/av/+/refs/heads/main/media/codec2/sfplugin/CCodecBuffers.cpp
- https://raw.githubusercontent.com/LineageOS/android_frameworks_av/lineage-22.2/media/codec2/sfplugin/CCodecBufferChannel.cpp
- https://android.googlesource.com/platform/frameworks/av/+/refs/heads/main/media/ndk/NdkMediaCodec.cpp
- https://developer.android.com/reference/android/media/MediaCodecInfo.CodecCapabilities
- https://developer.android.com/media/platform/transcoding
- https://android.googlesource.com/platform/cts/+/eb289add187
- https://community.samsung.com/my/conversations/camera-camcyclopedia/10bit-hdr/r1_33973456
- https://developer.samsung.com/mobile/apv.html

# Other causes of wrong colours

## Nothing on the phone shows which colours a video really has, so the HDR diagnosis can be neither proven nor refuted there (medium, traced in the code)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:431
- **Evidence:** read_picture_format reads the decoder's colour-standard, colour-range and colour-transfer, but neither it nor any other mediacodec module logs them. The app's own log lines (apps/mobile/src-tauri/src/preview_engine.rs:190 and :263, proxy_maker.rs:245) carry no colour information. If the owner's videos are 8-bit SDR, the branch changes nothing for them and nobody would know why. LOOK / LIKELIHOOD: not a cause in itself. By computed size, HDR read as SDR remains the best match for 'a filter'. On main, PQ turns skin 194,150,130 into 128,120,113 (dE 22) and white into 148: grey, flat, washed out. HLG turns skin into 161,142,121 (dE 12, greenish-yellow) and white into 191. Every other in-app candidate below is at most about dE 7 on skin and needs an unusual file, except finding 7, which only the branch can cause.
- **Fix:** Log once per opened video, under the tag Kadr: MIME type, profile, and standard, range, transfer and pixel format from both the track and the decoder. Show 'HDR / 10-bit' in the Measure screen. Until then the owner can test without code: (1) look in the gallery's details for HDR, HDR10+ or 10-bit; (2) film one clip with HDR off and compare; (3) export an untouched clip from Kadr and open it in the gallery beside the original. If the export also looks wrong there, Kadr's decoding is at fault. If it looks right there, the difference is how the phone displays the two apps (next finding).

## The gallery may be the one applying a filter: Samsung boosts video colours per app, and Kadr's web view shows plain sRGB (medium, suspected)

- **Where:** apps/mobile/src/lib/components/PreviewSurface.svelte (canvas); not a defect in Kadr
- **Evidence:** Public pages found by web search quote Samsung describing its 'Video brightness: Bright' setting as raising the screen brightness and making colours more vibrant while videos play. They say it is per app and covers Samsung's own player, TikTok and YouTube; the default is Normal. The gallery also has a 'Super HDR' display. Kadr paints a canvas in a web view, with the default sRGB window and no video surface, so I expect it to get none of this. LOOK: the same SDR file looks duller and dimmer in Kadr than in the gallery or TikTok, with no colour cast. LIKELIHOOD: moderate, the most likely cause if the videos turn out to be ordinary SDR. Nothing was checked on the phone.
- **Fix:** Nothing to change in the pixels. Ask the owner to compare with Settings > Advanced features > Video brightness on Normal and the screen mode on Natural. If the difference goes away, this was the cause: document it and do not 'correct' the preview, or exports would be wrong.

## Even with the branch, an HDR video stays dimmer in Kadr than in the gallery, so the owner may still complain (medium, traced in the code)

- **Where:** crates/kadr-media/src/dynamic_range/transfer_curves.rs:25
- **Evidence:** Computed with the branch's curve (knee at 0.5, 1000 cd/m2 shown as white): skin 194,150,130 becomes 193,149,130 (dE 0.6) and red 200,30,30 becomes 198,30,30 (dE 0.9), both right. Reference white 255 becomes 224 (about -11 L*). The gallery can show the same highlights brighter than SDR white. LOOK: right hues, but whites and skies slightly grey and flat. LIKELIHOOD: high if the owner films in HDR and compares side by side.
- **Fix:** Decide this with the owner on real clips. Either raise the knee (for example 0.7 to 0.8) so that paper white lands nearer 240, at the cost of highlight detail, or keep it and say in the app that an HDR video is shown and exported in SDR. Do not present the branch as making Kadr match the gallery.

## An ordinary video's matrix and range come from the decoder's output only; what the track says is ignored if the decoder is silent (medium, traced in the code)

- **Where:** crates/kadr-media/src/mediacodec/video_source.rs:442 and codec_support.rs:183
- **Evidence:** color_space_of(&output_format, crop.height) reads only the decoder's output format, while three lines above colors_to_convert falls back with .or(self.track_colors). Same on main. If a decoder leaves out the range, a full-range file is read as limited: dark grey 40 becomes 28, skin becomes 207,156,134 (dE 4.3), red becomes 211,17,18 (dE 9.1). A full-range BT.601 file that loses everything gives skin 212,160,133 (dE 6.7), red 228,37,14 (dE 15.9). LOOK: too contrasted and saturated, crushed blacks, slightly orange. LIKELIHOOD: low, because Codec 2 normally carries the track's entries into the output, but no phone decoder was checked. The opposite error, limited read as full (washed out), has no path in the code.
- **Fix:** Take standard and range entry by entry: decoder's output, then track, then the assumption. The branch already has ColorTags::or for this. Add a unit test with an output format that says nothing and a track that says full range.

## Untagged videos wider than 1280 but lower than 720 lines are read as BT.601 (low, measured)

- **Where:** crates/kadr-media/src/video_frame.rs:37
- **Evidence:** assumed_for_height looks at height only. Android's data_space.h says BT.709 when width is 1280 or more OR height is 720 or more. AOSP's ColorUtils keeps BT.601 for PAL size or smaller. Measured on the computer with an already-built kadr-mcp (FFmpeg backend, same function): an untagged BT.709 1280x534 file and an 848x480 one both came out with skin 189,147,132 instead of 194,150,130 (dE about 3), red 186,11,31 instead of 200,30,30 (dE about 7) and green 39,157,61 instead of 30,140,60; greys exact. LOOK: skin slightly pinker and duller, reds darker and more crimson, blacks and whites unchanged. LIKELIHOOD: low for camera videos, which I expect to be tagged and 1080p or more; possible for wide or 480p videos from messengers and downloads.
- **Fix:** Pass the width too and use Android's rule (width >= 1280 or height >= 720). An untagged 848x480 file stays ambiguous: either follow AOSP's 'PAL size or smaller' or accept it. Change it for both backends together.

## Android's 'extended' colour-standard numbers for mixed tags are treated as 'not said' (low, suspected)

- **Where:** crates/kadr-media/src/mediacodec/codec_support.rs:183
- **Evidence:** Kadr knows standards 1, 2 and 4 (and 6 for BT.2020); any other number falls to assumed_for_height. AOSP's wrapColorAspectsIntoColorStandard returns kColorStandardExtendedStart + primaries + matrix * n when primaries and matrix are not a standard pair, for example BT.709 primaries with a BT.601 matrix. Such a 1080p file is then read as BT.709: skin 198,153,129 (dE 2.5), red 215,46,28 (dE 7.3). By reading, FFmpeg gives the matrix itself, so the computer would show the file right and the phone would not. LOOK: skin a little yellower, reds more orange. LIKELIHOOD: low; never seen on a device.
- **Fix:** Decode the extended numbers into primaries and matrix (the rule is in AOSP's ColorUtils.cpp) and use the matrix. At least log an unknown number.

## Branch only: BT.2020 with an ordinary curve is believed on the decoder's word alone, even for an 8-bit video (low, suspected)

- **Where:** crates/kadr-media/src/dynamic_range/source_colors.rs:81
- **Evidence:** colors_to_convert converts as soon as primaries or matrix say BT.2020, whatever the curve or bit depth, and the decoder's output wins over the track. AOSP assigns BT.2020 by default to untagged pictures of 4K or larger. In the current CCodecConfig that default is applied only when decoding to a surface, which Kadr does not do, but a vendor's or older decoder may do it itself. A BT.709 4K video wrongly announced so would become skin 216,141,127 (dE 13.4) and red 212,0,61 (dE 17.4), where main shows it right. LOOK: strongly reddish and oversaturated, clearly 'a filter'. LIKELIHOOD: very low, but it would be a regression, and the CHANGELOG says other videos are read exactly as before.
- **Fix:** With an SDR or missing curve, convert only when the track itself says BT.2020 or the picture has 10 bits; otherwise treat BT.2020 from an 8-bit decoder output as unsaid. Test it with an 8-bit output saying BT.2020 and a silent track.

## Proxies rely on the phone's encoder, MP4 writer and decoder all keeping the colour tags, and only BT.709 limited is tested (low, suspected)

- **Where:** crates/kadr-media/src/mediacodec/video_proxy.rs:172
- **Evidence:** The proxy keeps the source's matrix and range and is tagged with them (lines 172-182), which is right on paper. The test small_proxies_keep_the_colour_matrix_of_their_source covers BT.709 limited only and ran only on the emulator. If a phone drops a tag, a full-range source gets the look of finding 4, and a 1280x534 proxy that of finding 5. LOOK: colours change a few moments after import, when the proxy becomes ready, and the export (made from the original) does not match the preview. LIKELIHOOD: low for tagged BT.709 limited camera videos. The owner can recognise it: right at first, wrong afterwards.
- **Fix:** Always write proxies in BT.709 limited range (convert when the source is not), so that a lost tag is harmless above 720 lines, or store the colour space in the proxy's description and use it when reading. Extend the test to full range and BT.601 and run it on the phone.

## Samsung Log videos look flat in Kadr, on main and on the branch (low, suspected)

- **Where:** crates/kadr-media/src/dynamic_range/source_colors.rs:80
- **Evidence:** Samsung's pages say Log is recorded in 10-bit HEVC, looks flat and washed out until a LUT is applied, and must be chosen by the user. I found no source for the transfer tag in the file. Kadr knows only the SDR, HLG and PQ curves, so a Log file keeps its log curve. With S-Log3 as a stand-in, white 255 is shown at about 159 and mid grey 128 at about 109. LOOK: grey, low contrast, desaturated, very much 'a filter'. LIKELIHOOD: low, because it is off by default and the gallery shows the file flat too, though the camera's own preview does not.
- **Fix:** Ask the owner whether Log is on in the camera. Kadr can already apply a .cube file, and Samsung publishes a Log to Rec.709 one: a line in the documentation is enough for now.

## Video players may use a slightly lighter curve than Kadr's sRGB canvas (low, suspected)

- **Where:** apps/desktop/src/lib/preview/yuvFrameRenderer.ts:30
- **Evidence:** Kadr sends BT.709 values to the canvas as sRGB, as browsers do. Android's data_space.h gives an unspecified YCbCr curve as SMPTE 170M. If the gallery decodes with that camera curve literally, it shows grey 128 at 140, dark grey 40 at 56, skin at 200,160,142 and red at 206,46,46 (dE 4 to 7 from Kadr). LOOK: Kadr slightly darker and more contrasted than the gallery, no colour cast. LIKELIHOOD: low to moderate as a small part of the difference. It cannot explain a washed-out look, and any web view would show it.
- **Fix:** Change nothing without a side-by-side photo or screenshot from the phone. The export's tags are right, so its look in the gallery is the reference.

## Photos only: the colour profile is ignored, so Display P3 photos lose saturation (low, traced in the code)

- **Where:** crates/kadr-media/src/mediacodec/still_image.rs:121
- **Evidence:** StillPictureSource decodes with the image crate and to_rgba8, which does not apply the ICC profile. A Display P3 photo then shows skin 187,152,133 (dE 4.0) and red 184,50,41 (dE 12.9). LOOK: duller, slightly brown reds. LIKELIHOOD: real for photos in P3, but it cannot explain a complaint about videos.
- **Fix:** Read the ICC profile and convert Display P3 to sRGB when opening a photo. On Android, asking ImageDecoder for an sRGB bitmap would do it for the photos the app rewrites. Separate pull request.

## The preview shader reads its texture coordinates in medium precision (sharpness, not colour) (low, suspected)

- **Where:** apps/desktop/src/lib/preview/yuvFrameRenderer.ts:30
- **Evidence:** precision mediump float also covers 'in vec2 textureCoordinate' (line 31). With real 16-bit floats, a coordinate near 1 is off by up to about 0.6 pixel on a 1236-line frame. Colours are not affected: at most 1 code, computed. LOOK: slight softness or uneven edges, no colour change. LIKELIHOOD as a cause of the complaint: very low.
- **Fix:** Use precision highp float in the fragment shader; WebGL2 guarantees it.

**What is right:** VERDICT: no other cause inside Kadr matches 'as if a filter had been applied' for an ordinary tagged camera video. HDR read as SDR stays the best explanation by size and look, but it is unproven on the phone. If the owner's videos are plain SDR, the likeliest explanation is the gallery's own processing, not Kadr.

MEASURED, on this computer only
- With an already-built desktop kadr-mcp.exe (D:/kadr-build/main, exact commit not checked, FFmpeg backend), I made a new project per test video, added the clip untouched and exported a PNG at the video's size and at 1920x1080.
- Asked: 128,128,128 / 40,40,40 / 255,255,255 / 194,150,130 / 200,30,30 / 30,140,60.
- BT.709 limited and BT.709 full, tagged: greys exact, 194,150,131 / 201,30,30 / 30,140,60.
- BT.601 limited, tagged: greys exact, 195,149,130 / 200,29,29 / 30,140,60.
- BT.601 full, tagged: greys exact, 196,150,131 / 201,30,30 / 32,139,62.
- Kadr's own web renderer in headless desktop Edge (WebGL2): 194,150,131 and 201,30,30, greys exact. Under a simulated Display P3 screen, the canvas and ordinary CSS patches of the same colours matched within 1 code (187,152,134 against 187,152,133; 185,50,42 against 184,50,41), so a wide-gamut screen alone does not oversaturate the canvas there.

COMPUTED
- Whole chain (decode, 8-bit renderer, BT.709 limited frame, web shader) for tagged 709/601, limited/full: greys exact, skin within 2 codes (dE 1.0 at most), red within 1 code. The shader in 16-bit floats: 1 code at worst.

READ IN THE CODE, main and branch
- Videos are copied byte for byte by the picker; Kadr declares no media capabilities, so Android has no reason to transcode HDR for it.
- Tagged 709/601 and limited/full are mapped correctly from the decoder's output; ordinary 8-bit videos ask for the same 8-bit format on both branches.
- The GPU shaders use the right matrices and no sRGB texture formats. A lone clip is copied through only when already BT.709 limited. The frame message carries BT.709 limited planes and the frame protocol does not touch them.
- The web canvas is opaque (alpha: false, no premultiplied alpha issue) and sRGB, with no CSS filter or opacity on it. The Android window has the default colour mode, and the dark theme rules out Android's forced dark mode.
- Thumbnails and covers are raw RGBA converted with the picture's own colour space, with no JPEG step.
- Exports are converted to BT.709 limited and tagged BT.709 / limited / SDR (mp4_sink.rs:501 and :862); docs/android.md:868 records an export read back as BT.709 limited.
- NOTHING IS APPLIED BY DEFAULT: Clip::new has no effect, no background fill, opacity 1, normal blend, no transition, identity transform; the project background is black; the phone's 'new project from a video' only imports and adds the clip. The untouched project's timeline listed no effect either.

# Comparison with an outside reference (stopped before its report)

The third check was stopped when the work moved to another computer. What it had measured with
FFmpeg's `zscale` and `libplacebo` on test charts, on the computer only (FFmpeg backend):

- **HLG colours are close to the ideal ones where they fit in SDR.** In 8-bit RGB, for the same patch:

  | Patch | Ideal | `main` | `fix/hdr-colours` |
  |---|---|---|---|
  | dark skin | 114, 83, 70 | 103, 84, 69 | 114, 83, 69 |
  | skin | 193, 149, 129 | 159, 141, 121 | 192, 148, 129 |
  | red | 174, 57, 62 | 146, 73, 61 | 174, 57, 64 |
  | green | 72, 147, 74 | 94, 134, 76 | 72, 147, 75 |
  | white | 243, 243, 242 | 187, 187, 186 | 220, 220, 218 |

  So `main` does show an HLG video duller, and the branch gives the colours back. Whites stay a
  little darker than the ideal: the room kept for highlights.
- Every 10-bit grey, HLG, PQ and SDR, limited and full range: within 0.7 of the exact 8-bit value,
  no colour in the greys, steps of 2 at most (PQ).
- The ordinary videos compared so far (BT.601, BT.709, full range, 4:4:4, 10-bit 4:2:2, GIF) are
  read byte for byte as on `main`.
- An 8-bit video in BT.2020 colours comes out close, less exactly than `zscale` on very saturated
  patches.
- Exports of the HLG chart by the GPU and by the processor give the same patches as the reading.

Not finished: its own list of findings, the proxies of HDR videos, and any repair.

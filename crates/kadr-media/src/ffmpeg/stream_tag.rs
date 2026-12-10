//! Marking an HEVC stream as `hvc1` in MP4 files.
//!
//! FFmpeg's MP4 writer marks HEVC as `hev1` unless told otherwise, and Apple's
//! players (QuickTime, iPhone, Apple TV) refuse to play `hev1`: they need
//! `hvc1`, where the parameter sets live in the file's header, which is where
//! Kadr's encoders put them (global header). `ffmpeg-next` has no safe way to
//! set a stream's codec tag, so this module writes the field itself and opts
//! out of the workspace's `unsafe` ban for that single write (decision record
//! 0100). The rule it relies on: the stream belongs to an output context that
//! `StreamMut` borrows mutably, and FFmpeg allocates its `codecpar` with the
//! stream, so both pointers are valid for the duration of the write.

#![allow(unsafe_code)]

use ffmpeg_next as ffmpeg;

/// The `hvc1` four-character code, as FFmpeg stores it (first character in the
/// lowest byte).
const HVC1_TAG: u32 = u32::from_le_bytes(*b"hvc1");

/// Marks the stream's codec as `hvc1`; call it after copying the encoder's
/// parameters into the stream, before writing the file header.
pub(super) fn tag_hevc_stream_as_hvc1(stream: &mut ffmpeg::format::stream::StreamMut<'_>) {
    // SAFETY: `as_mut_ptr` gives the stream owned by the output context that
    // `stream` borrows mutably; FFmpeg allocates `codecpar` with every stream
    // (`avformat_new_stream`) and frees it only with the context. Nothing else
    // reads or writes the field during this call.
    unsafe {
        let stream_pointer = stream.as_mut_ptr();
        if let Some(parameters) = (*stream_pointer).codecpar.as_mut() {
            parameters.codec_tag = HVC1_TAG;
        }
    }
}

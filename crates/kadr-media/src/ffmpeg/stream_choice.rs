//! Reading one stream of a file and passing over the others.
//!
//! A video's sound is a hundredth of its file, stored in pieces among the pictures.
//! Reading every packet to keep the sound's reads the whole file from the disk; told
//! that a stream is not wanted, FFmpeg's demuxers jump over its packets (decision
//! record 0078). `ffmpeg-next` reads a stream's `discard` field but cannot set it, so
//! this module writes it itself and opts out of the workspace's `unsafe` ban for that
//! single write. The rule it relies on: the stream belongs to an input context that
//! `StreamMut` borrows mutably, so its pointer is valid for the duration of the write.

#![allow(unsafe_code)]

use ffmpeg_next as ffmpeg;
use ffmpeg_next::ffi::AVDiscard;

/// From now on, `input` only gives packets of its stream `wanted_index`.
///
/// Call it once the first packet of that stream has come: a jump looks for a keyframe
/// of the pictures, and some demuxers (Matroska's) pass over everything until they have
/// met it. Not wanting the pictures before that would change where the sound starts.
pub(super) fn read_only_stream(input: &mut ffmpeg::format::context::Input, wanted_index: usize) {
    for index in 0..input.nb_streams() as usize {
        let Some(mut stream) = input.stream_mut(index) else {
            continue;
        };
        let discard = if index == wanted_index {
            AVDiscard::AVDISCARD_DEFAULT
        } else {
            AVDiscard::AVDISCARD_ALL
        };
        // SAFETY: `as_mut_ptr` gives the stream owned by the input context that `stream`
        // borrows mutably, allocated until that context closes. Demuxers read the field
        // while reading a packet, which nobody does during this call: that takes the
        // same mutable borrow.
        unsafe {
            (*stream.as_mut_ptr()).discard = discard;
        }
    }
}

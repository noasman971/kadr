//! Opening the pictures or the sound of a file, and opening it again at once.
//!
//! When FFmpeg opens a file, it examines it: it decodes the first frames of each stream
//! to complete what the header says. For an ordinary video that takes about a tenth of
//! a second, and Kadr opens the same file again and again: for each of its clips, and
//! for each piece of its sound. What was found about a stream is therefore kept, for the
//! last files opened, and the next opening only reads the header (decision record 0078).
//!
//! This is for MP4 and MOV files alone. Their header describes every stream and lists
//! every frame, so what is read afterwards does not depend on the examination. A file
//! recorded in fragments, whose header lists no frame, is examined each time, as those
//! of other formats are.
//!
//! Nothing keeps a file open: it can still be moved, replaced or deleted. One that has
//! changed (its length or its date) is examined again.
//!
//! `ffmpeg-next` always examines what it opens: this module calls FFmpeg itself for that
//! one step, and opts out of the workspace's `unsafe` ban for it.

#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use ffmpeg_next::codec::Parameters;
use ffmpeg_next::ffi::avformat_open_input;
use ffmpeg_next::format::context::Input;
use ffmpeg_next::format::stream::Stream;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::FrameRate;

use super::display_matrix::asked_orientation_of;
use super::probe::read_frame_rate;
use super::{find_picture_stream, open_input_file};
use crate::error::MediaError;

/// How many streams are remembered: a few hundred bytes each.
const KNOWN_STREAM_LIMIT: usize = 128;

/// FFmpeg's name of the format of MP4 and MOV files.
const MP4_AND_MOV_FORMAT_NAME: &str = "mov,mp4,m4a,3gp,3g2,mj2";

/// What is read of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StreamKind {
    Pictures,
    Sound,
}

/// What is needed of a stream to read and decode it.
#[derive(Clone)]
pub(super) struct ExaminedStream {
    pub(super) index: usize,
    pub(super) time_base: Rational,
    /// Times are measured from here (negative starts count as zero).
    pub(super) start_in_stream_units: i64,
    pub(super) parameters: Parameters,
    /// The nominal frame rate of pictures, when the file gives a plausible one.
    pub(super) nominal_frame_rate: Option<FrameRate>,
    /// How the file asks for pictures to be turned.
    pub(super) asked_orientation: PictureOrientation,
}

impl ExaminedStream {
    fn of(stream: &Stream<'_>) -> Self {
        Self {
            index: stream.index(),
            time_base: stream.time_base(),
            start_in_stream_units: stream.start_time().max(0),
            // A copy: the stream's own go away with the file.
            parameters: stream.parameters().clone(),
            nominal_frame_rate: read_frame_rate(stream),
            asked_orientation: asked_orientation_of(stream),
        }
    }

    /// Whether `input`, whose header alone was read, has this stream.
    fn is_in(&self, input: &Input) -> bool {
        input.stream(self.index).is_some_and(|stream| {
            stream.time_base() == self.time_base && stream.parameters().id() == self.parameters.id()
        })
    }
}

/// Which file it was, and whether it is still the same.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileIdentity {
    path: PathBuf,
    length_in_bytes: u64,
    modified: SystemTime,
}

impl FileIdentity {
    /// `None` when the file cannot be asked: opening it then says why.
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(Self {
            path: path.to_path_buf(),
            length_in_bytes: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

struct KnownStream {
    file: FileIdentity,
    kind: StreamKind,
    stream: ExaminedStream,
}

/// The streams examined last, the most recently used at the end.
static KNOWN_STREAMS: Mutex<VecDeque<KnownStream>> = Mutex::new(VecDeque::new());

fn known_streams() -> MutexGuard<'static, VecDeque<KnownStream>> {
    // A list of plain facts, whole at any time.
    KNOWN_STREAMS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The stream of `file` as it was found last time.
fn recall(file: &FileIdentity, kind: StreamKind) -> Option<ExaminedStream> {
    let mut known_streams = known_streams();
    let position = known_streams
        .iter()
        .position(|known| known.kind == kind && known.file == *file)?;
    let known = known_streams.remove(position)?;
    let stream = known.stream.clone();
    known_streams.push_back(known);
    Some(stream)
}

fn remember(file: FileIdentity, kind: StreamKind, stream: ExaminedStream) {
    let mut known_streams = known_streams();
    known_streams.retain(|known| known.kind != kind || known.file.path != file.path);
    if known_streams.len() >= KNOWN_STREAM_LIMIT {
        known_streams.pop_front();
    }
    known_streams.push_back(KnownStream { file, kind, stream });
}

/// Whether `input` is an MP4 or MOV file whose header lists the pictures of its stream
/// `stream_index`.
pub(super) fn header_lists_pictures(input: &Input, stream_index: usize) -> bool {
    input.format().name() == MP4_AND_MOV_FORMAT_NAME
        && input
            .stream(stream_index)
            .is_some_and(|stream| stream.frames() > 0)
}

/// Opens `file_path` to read its pictures or its sound: the best stream of that kind.
pub(super) fn open_stream(
    file_path: &Path,
    kind: StreamKind,
) -> Result<(Input, ExaminedStream), MediaError> {
    let file = FileIdentity::of(file_path);
    let known_stream = file.as_ref().and_then(|file| recall(file, kind));
    if let Some(stream) = known_stream
        && let Some(input) = open_without_examining(file_path)
        && stream.is_in(&input)
    {
        return Ok((input, stream));
    }
    let input = open_input_file(file_path)?;
    let (stream, header_lists_frames) = {
        let stream = find_stream(&input, kind, file_path)?;
        (ExaminedStream::of(&stream), stream.frames() > 0)
    };
    if let Some(file) = file
        && input.format().name() == MP4_AND_MOV_FORMAT_NAME
        && header_lists_frames
    {
        remember(file, kind, stream.clone());
    }
    Ok((input, stream))
}

fn find_stream<'input>(
    input: &'input Input,
    kind: StreamKind,
    file_path: &Path,
) -> Result<Stream<'input>, MediaError> {
    let file_path = || file_path.to_path_buf();
    match kind {
        StreamKind::Pictures => {
            find_picture_stream(input).ok_or_else(|| MediaError::NoVideoStream {
                file_path: file_path(),
            })
        }
        StreamKind::Sound => input
            .streams()
            .best(ffmpeg::media::Type::Audio)
            .ok_or_else(|| MediaError::NoAudioStream {
                file_path: file_path(),
            }),
    }
}

/// Opens a file and reads its header, no further. `None` when that fails: opening it as
/// usual then says why.
fn open_without_examining(file_path: &Path) -> Option<Input> {
    let file_path = CString::new(file_path.to_str()?).ok()?;
    let mut context = ptr::null_mut();
    // SAFETY: `file_path` is a valid C string for the whole call, and `context` a valid
    // place for a pointer, null as the function asks to have it allocate the context.
    // The format and the options may be null. On failure, it frees what it allocated and
    // leaves `context` null.
    let result = unsafe {
        avformat_open_input(
            &raw mut context,
            file_path.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
        )
    };
    if result < 0 || context.is_null() {
        return None;
    }
    // SAFETY: `context` was just opened by `avformat_open_input` and nothing else holds
    // it: the `Input` owns it from now on and closes it, as those `ffmpeg-next` opens.
    Some(unsafe { Input::wrap(context) })
}

//! HDR and wide-gamut videos become ordinary BT.709 pictures right after decoding
//! (decision record 0072).
//!
//! Phones film in HDR: 10-bit pictures in the BT.2020 colours, whose brightness
//! follows the HLG or PQ curve. Read as if they were ordinary (SDR) pictures,
//! they look washed out, "as if a filter had been applied". Both media backends
//! convert such pictures here, so everything above `kadr-media` only ever sees
//! SDR pictures: BT.709, limited range, 8 bits.
//!
//! - `source_colors`: what a file says about its colours, and whether its
//!   pictures need converting. Ordinary videos do not: they never come here.
//! - `stored_picture`: reading decoded pictures of 8 or 10 bits as their
//!   decoder stores them.
//! - `transfer_curves`: the curves and matrices of the standards.
//! - `picture_conversion`: the conversion itself, fast enough for 4K.
//!
//! Plain Rust, with no FFmpeg nor Android: the same picture gives the same
//! colours on every platform.

mod picture_conversion;
mod source_colors;
mod stored_picture;
mod transfer_curves;

#[cfg(all(feature = "mediacodec", target_os = "android"))]
pub(crate) use picture_conversion::ConversionNumbers;
#[cfg(any(feature = "ffmpeg", all(feature = "mediacodec", target_os = "android")))]
pub(crate) use picture_conversion::SdrConverter;
pub(crate) use source_colors::{
    ColorTags, SourceColors, SourceMatrix, SourcePrimaries, TransferCurve,
};
pub(crate) use stored_picture::{PlaneSource, SampleStorage, StoredPicture};

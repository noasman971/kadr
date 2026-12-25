//! Proxies: smaller, easy-to-decode copies of videos that the preview shows
//! instead of the originals (decision records 0055 and 0046).
//!
//! - [`ProxyFormat`] says, for one kind of device, which videos get one and how
//!   proxies are made. [`ProxyFormat::for_this_platform`] is the computer's
//!   ([`ProxyFormat::COMPUTER`]) or the phone's ([`ProxyFormat::PHONE`]).
//! - On a computer, [`proxy_need_of`] is the rule saying which videos get one:
//!   larger than 1920 × 1080, or estimated to decode slower than 1080p H.264 at
//!   60 fps, or above 100 Mbit/s. [`proxy_picture_size_for`] and
//!   [`PROXY_FRAMES_PER_KEYFRAME`] are its proxy format: fitting inside
//!   1920 × 1080, H.264 without B-frames, a keyframe every few frames, every
//!   source frame kept at its time.
//! - On a phone every video gets one (each jump through the system's decoder
//!   starts at the keyframe before, too slow for scrubbing), fitting inside
//!   1280 × 720, a keyframe every 8 frames.
//! - [`ProxyCache`] is the folder of proxies, outside every project. A proxy's
//!   name comes from its source's full path, length and modification time, and a
//!   small description next to it is checked before use: a changed or moved
//!   source never gets an old proxy.
//! - [`ReadyProxies`] lists the proxies the preview may use now. The preview
//!   ([`crate::preview`]) and thumbnails read proxies; the export, Claude's
//!   pictures and the blur analysis always read the originals, and blur regions
//!   stay in the original's pixels (the preview scales them to the proxy).
//!
//! Nothing about proxies goes into `.kadr` files: projects stay portable, and a
//! project opened on another computer simply makes its own proxies.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kadr_core::effect::{BlurStyle, PixelRegion};
use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_media::{
    MediaBackend, MediaError, VideoProxyOutcome, VideoProxySettings, VideoStreamDetails,
};
use kadr_render::HiddenRegion;
use serde::{Deserialize, Serialize};

use crate::picture_scaling::size_fitting_inside;

/// Videos whose longer side is larger than this get a proxy.
pub const LARGEST_LONG_SIDE_WITHOUT_PROXY: u32 = 1920;
/// Videos whose shorter side is larger than this get a proxy.
pub const LARGEST_SHORT_SIDE_WITHOUT_PROXY: u32 = 1080;
/// The most decoding work a video may need without a proxy, in "H.264 8-bit
/// 4:2:0 pixels" per second: 1080p at 60 fps.
pub const DECODING_BUDGET_IN_PIXELS_PER_SECOND: f64 = 1920.0 * 1080.0 * 60.0;
/// Videos above this bit rate get a proxy: reading and decoding so much data per
/// frame is slow, whatever the picture size.
pub const HIGHEST_BIT_RATE_WITHOUT_PROXY: u64 = 100_000_000;
/// How much more a codec costs to decode than H.264 in software (measured
/// ratios, rounded: see decision record 0055).
const SLOWER_CODECS: [(&str, f64); 3] = [("hevc", 2.0), ("vp9", 2.0), ("av1", 2.0)];
/// Pictures other than 8-bit 4:2:0 are converted on every frame: twice the work.
const CONVERTED_PICTURE_COST_FACTOR: f64 = 2.0;
/// Frame rate assumed when a file gives none.
const ASSUMED_FRAMES_PER_SECOND: f64 = 30.0;

/// The largest proxy picture, for landscape videos (portrait ones are turned).
pub const LARGEST_PROXY_SIZE: PictureSize = PictureSize {
    width_in_pixels: 1920,
    height_in_pixels: 1080,
};
/// One keyframe at least every this many frames: a jump decodes at most this many.
pub const PROXY_FRAMES_PER_KEYFRAME: u32 = 5;
/// Changes whenever proxies are made differently: older ones are then remade.
/// Version 2: pictures are turned upright (decision record 0070). Version 3:
/// videos that may be transparent get none (an older one would hide the alpha),
/// and RGB pictures are converted with the export's BT.709 coefficients. Version 4:
/// HDR and BT.2020 videos are converted to SDR (decision record 0072).
pub const PROXY_FORMAT_VERSION: u32 = 4;
/// How long the preview trusts that a source has not changed before looking again.
const SOURCE_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Why a video gets a proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyReason {
    /// Its picture is larger than 1920 × 1080.
    LargePicture,
    /// Its codec, frame rate or picture format make it slower to decode than
    /// 1080p H.264 at 60 fps.
    SlowToDecode,
    /// Its bit rate is above 100 Mbit/s.
    HighBitRate,
    /// Jumping in it is slow on this device: on a phone, each jump decodes from
    /// the keyframe before through the system's decoder (decision record 0046).
    /// Only [`ProxyFormat::PHONE`] gives it.
    SlowToJump,
}

/// Which videos get a proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyRule {
    /// Only videos too heavy to decode quickly: [`proxy_need_of`] (decision
    /// record 0055).
    HeavyVideos,
    /// Every video whose pictures cannot be transparent (decision record 0046).
    EveryVideo,
}

/// How proxies are made, and which videos get one, on one kind of device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProxyFormat {
    /// The largest proxy picture, for landscape videos (portrait ones are turned).
    pub largest_size: PictureSize,
    /// One keyframe at least every this many frames: a jump decodes at most this many.
    pub frames_per_keyframe: u32,
    /// Which videos get one.
    pub rule: ProxyRule,
}

impl ProxyFormat {
    /// A computer's proxies (decision record 0055): heavy videos only, fitting
    /// inside 1920 × 1080, a keyframe every 5 frames.
    pub const COMPUTER: Self = Self {
        largest_size: LARGEST_PROXY_SIZE,
        frames_per_keyframe: PROXY_FRAMES_PER_KEYFRAME,
        rule: ProxyRule::HeavyVideos,
    };

    /// A phone's proxies (decision record 0046): every video, fitting inside
    /// 1280 × 720 (sharp enough for a phone's preview area, and quick to decode), a
    /// keyframe every 8 frames: a jump takes 15 ms on a phone, and the pictures have
    /// no visible blocks, as they had with the same bits and nothing but keyframes
    /// (decision record 0074).
    pub const PHONE: Self = Self {
        largest_size: PictureSize {
            width_in_pixels: 1280,
            height_in_pixels: 720,
        },
        frames_per_keyframe: 8,
        rule: ProxyRule::EveryVideo,
    };

    /// The proxies of the platform this build targets: the phone's on Android,
    /// the computer's elsewhere.
    pub const fn for_this_platform() -> Self {
        if cfg!(target_os = "android") {
            Self::PHONE
        } else {
            Self::COMPUTER
        }
    }

    /// Whether a video with these details gets a proxy, and why; `None` when it
    /// needs none, and always when its pictures may be transparent (an H.264
    /// proxy would show them opaque).
    pub fn need_of(&self, details: &VideoStreamDetails) -> Option<ProxyReason> {
        match self.rule {
            ProxyRule::HeavyVideos => proxy_need_of(details),
            ProxyRule::EveryVideo if details.has_transparency => None,
            ProxyRule::EveryVideo => {
                Some(proxy_need_of(details).unwrap_or(ProxyReason::SlowToJump))
            }
        }
    }

    /// The size of the proxy of a picture of `original_size`: the largest with
    /// its proportions inside [`Self::largest_size`] (turned for portrait
    /// pictures), with even sides. A smaller picture keeps its size (rounded
    /// down to even sides).
    pub fn picture_size_for(&self, original_size: PictureSize) -> PictureSize {
        let PictureSize {
            width_in_pixels: width,
            height_in_pixels: height,
        } = original_size;
        let largest = if height > width {
            PictureSize {
                width_in_pixels: self.largest_size.height_in_pixels,
                height_in_pixels: self.largest_size.width_in_pixels,
            }
        } else {
            self.largest_size
        };
        let fitted = size_fitting_inside(width, height, largest);
        let even_side = |side: u32| (side - side % 2).max(2);
        PictureSize {
            width_in_pixels: even_side(fitted.width_in_pixels),
            height_in_pixels: even_side(fitted.height_in_pixels),
        }
    }

    /// What a proxy made in this format says about it in its description.
    fn made_as(&self) -> MadeAs {
        MadeAs {
            largest_width_in_pixels: self.largest_size.width_in_pixels,
            largest_height_in_pixels: self.largest_size.height_in_pixels,
            frames_per_keyframe: self.frames_per_keyframe,
        }
    }
}

/// Whether a video with these details gets a proxy on a computer, and why;
/// `None` when it decodes fast enough as it is, or when its pictures may be
/// transparent (an H.264 proxy would show them opaque). A phone's rule is
/// [`ProxyFormat::need_of`] with [`ProxyFormat::PHONE`].
pub fn proxy_need_of(details: &VideoStreamDetails) -> Option<ProxyReason> {
    if details.has_transparency {
        return None;
    }
    let PictureSize {
        width_in_pixels: width,
        height_in_pixels: height,
    } = details.picture_size;
    let (long_side, short_side) = (width.max(height), width.min(height));
    if long_side > LARGEST_LONG_SIDE_WITHOUT_PROXY || short_side > LARGEST_SHORT_SIDE_WITHOUT_PROXY
    {
        return Some(ProxyReason::LargePicture);
    }
    if estimated_decoding_cost_of(details) > DECODING_BUDGET_IN_PIXELS_PER_SECOND {
        return Some(ProxyReason::SlowToDecode);
    }
    if details
        .bit_rate_in_bits_per_second
        .is_some_and(|bit_rate| bit_rate > HIGHEST_BIT_RATE_WITHOUT_PROXY)
    {
        return Some(ProxyReason::HighBitRate);
    }
    None
}

/// Decoding work per second, in "H.264 8-bit 4:2:0 pixels": pixels per second,
/// times the codec's cost, times two for pictures converted on every frame.
fn estimated_decoding_cost_of(details: &VideoStreamDetails) -> f64 {
    let pixels_per_frame = f64::from(details.picture_size.width_in_pixels)
        * f64::from(details.picture_size.height_in_pixels);
    let frames_per_second = details
        .frame_rate
        .map_or(ASSUMED_FRAMES_PER_SECOND, |rate| {
            rate.as_frames_per_second()
        });
    let codec_cost = SLOWER_CODECS
        .iter()
        .find(|(codec_name, _)| *codec_name == details.codec_name)
        .map_or(1.0, |(_, cost)| *cost);
    let format_cost = if details.is_eight_bit_yuv420() {
        1.0
    } else {
        CONVERTED_PICTURE_COST_FACTOR
    };
    pixels_per_frame * frames_per_second * codec_cost * format_cost
}

/// The size of a computer's proxy of a picture of `original_size`: the largest
/// with its proportions inside 1920 × 1080 (1080 × 1920 for portrait pictures),
/// with even sides. A smaller picture keeps its size (rounded down to even
/// sides). Any device's: [`ProxyFormat::picture_size_for`].
pub fn proxy_picture_size_for(original_size: PictureSize) -> PictureSize {
    ProxyFormat::COMPUTER.picture_size_for(original_size)
}

/// What identifies one version of a source file: its full path, its length and
/// its modification time. Moving, replacing or editing the file changes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceFingerprint {
    /// The file's canonical path (symbolic links and `..` resolved).
    pub canonical_path: PathBuf,
    /// Its length.
    pub length_in_bytes: u64,
    /// Its modification time, in nanoseconds since 1970.
    pub modified_nanoseconds: u128,
}

impl SourceFingerprint {
    /// The fingerprint of the file at `file_path` as it is now.
    ///
    /// # Errors
    ///
    /// When the file cannot be found or read.
    pub fn of(file_path: &Path) -> io::Result<Self> {
        let canonical_path = dunce::canonicalize(file_path)?;
        let metadata = fs::metadata(&canonical_path)?;
        let modified_nanoseconds = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since_epoch| since_epoch.as_nanos());
        Ok(Self {
            canonical_path,
            length_in_bytes: metadata.len(),
            modified_nanoseconds,
        })
    }

    /// What `read` makes of the file at `file_path`, given the file's version, and the
    /// version all of it was read from. When the file changes meanwhile, it is read
    /// once more: a front end that asked before the change is not shown the old one.
    /// The version is `None` when it cannot be told, or the file changed again.
    pub fn reading_one_version<Made>(
        file_path: &Path,
        mut read: impl FnMut(Option<&Self>) -> Made,
    ) -> (Made, Option<Self>) {
        let mut version = Self::of(file_path).ok();
        let mut made = read(version.as_ref());
        let mut version_after = Self::of(file_path).ok();
        if version_after != version {
            version = version_after;
            made = read(version.as_ref());
            version_after = Self::of(file_path).ok();
        }
        let is_one_version = version_after == version;
        (made, version.filter(|_| is_one_version))
    }

    /// The name of the proxy in the cache: a hash of the fingerprint and of the
    /// proxy format version, as 16 hexadecimal digits.
    fn cache_key(&self) -> String {
        self.cache_key_in_version(PROXY_FORMAT_VERSION)
    }

    /// The name the proxy had in version `format_version`: names have been made
    /// the same way in every version.
    fn cache_key_in_version(&self, format_version: u32) -> String {
        let mut hash = FnvHash::new();
        hash.write(&format_version.to_le_bytes());
        hash.write(self.canonical_path.to_string_lossy().as_bytes());
        hash.write(&[0]);
        hash.write(&self.length_in_bytes.to_le_bytes());
        hash.write(&self.modified_nanoseconds.to_le_bytes());
        format!("{:016x}", hash.finish())
    }
}

/// 64-bit FNV-1a: stable across Rust versions and machines, unlike `std`'s hasher.
pub(crate) struct FnvHash(u64);

impl FnvHash {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    pub(crate) fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(Self::PRIME);
        }
    }

    pub(crate) fn finish(&self) -> u64 {
        self.0
    }
}

/// What is written next to each proxy, and checked before it is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProxyDescription {
    format_version: u32,
    source: SourceFingerprint,
    width_in_pixels: u32,
    height_in_pixels: u32,
    /// Absent from descriptions written before phones made proxies: those are
    /// a computer's.
    #[serde(default = "MadeAs::computer")]
    made_as: MadeAs,
}

/// The [`ProxyFormat`] a proxy was made in, as far as its file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MadeAs {
    largest_width_in_pixels: u32,
    largest_height_in_pixels: u32,
    frames_per_keyframe: u32,
}

impl MadeAs {
    fn computer() -> Self {
        ProxyFormat::COMPUTER.made_as()
    }
}

/// A proxy ready to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyProxy {
    /// The source, as the project names it.
    pub source_path: PathBuf,
    /// The source's version the proxy was made from.
    pub source_fingerprint: SourceFingerprint,
    /// The proxy file.
    pub proxy_path: PathBuf,
    /// The size of the proxy's pictures.
    pub picture_size: PictureSize,
}

/// How far making a proxy has gone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProxyProgress {
    /// Source time of the last frame written.
    pub done: TimeSpan,
    /// Length of the source, when known.
    pub total: Option<TimeSpan>,
}

impl ProxyProgress {
    /// Between 0 and 1 (0 while the length is unknown).
    pub fn fraction(&self) -> f64 {
        match self.total {
            Some(total) if !total.is_zero() => self.done.fraction_of(total).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }
}

/// Why a proxy could not be made.
#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    /// The source could not be decoded or the proxy written.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// The cache folder or the source could not be read or written.
    #[error("{action}: {source}")]
    Disk {
        /// What was being done.
        action: String,
        /// What the system said.
        source: io::Error,
    },
    /// The source changed while its proxy was being made.
    #[error("\"{}\" changed while its proxy was being made", file_path.display())]
    SourceChanged {
        /// The source.
        file_path: PathBuf,
    },
    /// The video's pictures may be transparent: an H.264 proxy would lose it,
    /// so the preview always shows the original.
    #[error(
        "\"{}\" may be transparent, which a proxy would lose: the preview shows it from the original",
        file_path.display()
    )]
    TransparentVideo {
        /// The source.
        file_path: PathBuf,
    },
    /// The file written does not read back as expected.
    #[error("the proxy of \"{}\" does not read back as expected: {reason}", file_path.display())]
    UnreadableProxy {
        /// The source.
        file_path: PathBuf,
        /// What is wrong.
        reason: String,
    },
}

fn disk_error(action: String) -> impl FnOnce(io::Error) -> ProxyError {
    move |source| ProxyError::Disk { action, source }
}

/// How making a proxy ended, when it did not fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyMakingOutcome {
    /// The proxy is in the cache.
    Ready(ReadyProxy),
    /// Stopped on request; nothing was kept.
    Cancelled,
}

/// The folder of proxies: `<key>.mp4`, and `<key>.json` describing its source
/// and the format it was made in.
///
/// Proxies of an older format version are never found again, the version being
/// part of their name: the cache deletes them when it is first used.
#[derive(Debug, Clone)]
pub struct ProxyCache {
    folder: PathBuf,
    format: ProxyFormat,
    /// Shared by this cache's copies.
    has_looked_for_older_versions: Arc<AtomicBool>,
}

/// File name endings in the cache.
const PROXY_EXTENSION: &str = "mp4";
const DESCRIPTION_EXTENSION: &str = "json";
const UNFINISHED_SUFFIX: &str = ".making";

impl ProxyCache {
    /// The cache in `folder` (created when the first proxy is made), with this
    /// platform's proxies ([`ProxyFormat::for_this_platform`]).
    pub fn new(folder: PathBuf) -> Self {
        Self::with_format(folder, ProxyFormat::for_this_platform())
    }

    /// The cache in `folder`, making and using proxies in `format` only.
    pub fn with_format(folder: PathBuf, format: ProxyFormat) -> Self {
        Self {
            folder,
            format,
            has_looked_for_older_versions: Arc::default(),
        }
    }

    /// Where the proxies are.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// How this cache makes proxies, and which videos get one.
    pub fn format(&self) -> ProxyFormat {
        self.format
    }

    fn proxy_path_for(&self, key: &str) -> PathBuf {
        self.folder.join(format!("{key}.{PROXY_EXTENSION}"))
    }

    fn description_path_for(&self, key: &str) -> PathBuf {
        self.folder.join(format!("{key}.{DESCRIPTION_EXTENSION}"))
    }

    /// The proxy of `source_path` as the file is now, if the cache has one.
    /// Finding it marks it as used (the cache trims the least recently used).
    pub fn ready_proxy_of(&self, source_path: &Path) -> Option<ReadyProxy> {
        self.remove_older_versions_once();
        let fingerprint = SourceFingerprint::of(source_path).ok()?;
        let key = fingerprint.cache_key();
        let proxy_path = self.proxy_path_for(&key);
        let description_path = self.description_path_for(&key);
        let description: ProxyDescription =
            serde_json::from_slice(&fs::read(&description_path).ok()?).ok()?;
        let is_complete = proxy_path.is_file()
            && description.format_version == PROXY_FORMAT_VERSION
            && description.made_as == self.format.made_as()
            && description.source == fingerprint;
        if !is_complete {
            return None;
        }
        mark_as_used(&description_path);
        Some(ReadyProxy {
            source_path: source_path.to_path_buf(),
            source_fingerprint: fingerprint,
            proxy_path,
            picture_size: PictureSize {
                width_in_pixels: description.width_in_pixels,
                height_in_pixels: description.height_in_pixels,
            },
        })
    }

    /// Makes the proxy of the video `source`, reporting progress to `on_progress`,
    /// which stops the work by returning [`ControlFlow::Break`]. The proxy is
    /// written under a temporary name and only takes its real name once
    /// complete and checked.
    ///
    /// # Errors
    ///
    /// See [`ProxyError`].
    pub fn make_proxy(
        &self,
        backend: &dyn MediaBackend,
        source: &MediaAssetDescription,
        mut on_progress: impl FnMut(ProxyProgress) -> ControlFlow<()>,
    ) -> Result<ProxyMakingOutcome, ProxyError> {
        self.remove_older_versions_once();
        let source_path = source.file_path.as_path();
        if !source.has_picture() || source.kind != MediaKind::Video {
            return Err(MediaError::NoVideoStream {
                file_path: source_path.to_path_buf(),
            }
            .into());
        }
        let details = backend.describe_video_stream(source_path)?;
        if details.has_transparency {
            return Err(ProxyError::TransparentVideo {
                file_path: source_path.to_path_buf(),
            });
        }
        // The file's own upright size: a project may still describe it lying.
        let picture_size = details.picture_size;
        let fingerprint = SourceFingerprint::of(source_path)
            .map_err(disk_error(format!("reading \"{}\"", source_path.display())))?;
        let key = fingerprint.cache_key();
        fs::create_dir_all(&self.folder).map_err(disk_error(format!(
            "creating the proxy folder \"{}\"",
            self.folder.display()
        )))?;
        let proxy_size = self.format.picture_size_for(picture_size);
        let unfinished_path = self
            .folder
            .join(format!("{key}.{}{UNFINISHED_SUFFIX}", std::process::id()));
        let settings = VideoProxySettings {
            source_path: source_path.to_path_buf(),
            output_path: unfinished_path.clone(),
            picture_size: proxy_size,
            frames_per_keyframe: self.format.frames_per_keyframe,
        };
        let total = source.duration;
        let made = backend.make_video_proxy(&settings, &mut |source_time: Timestamp| {
            on_progress(ProxyProgress {
                done: source_time.span_since(Timestamp::ZERO).unwrap_or_default(),
                total,
            })
        });
        let outcome = match made {
            Ok(VideoProxyOutcome::Finished) => self.keep_finished_proxy(
                backend,
                source_path,
                &fingerprint,
                &key,
                &unfinished_path,
                proxy_size,
            ),
            Ok(VideoProxyOutcome::Cancelled) => Ok(ProxyMakingOutcome::Cancelled),
            Err(error) => Err(error.into()),
        };
        // Whatever happened, the temporary file goes (it was renamed on success).
        let _ = fs::remove_file(&unfinished_path);
        outcome
    }

    /// Checks a finished proxy, then gives it its name and its description.
    fn keep_finished_proxy(
        &self,
        backend: &dyn MediaBackend,
        source_path: &Path,
        fingerprint: &SourceFingerprint,
        key: &str,
        unfinished_path: &Path,
        proxy_size: PictureSize,
    ) -> Result<ProxyMakingOutcome, ProxyError> {
        let still_the_same =
            SourceFingerprint::of(source_path).is_ok_and(|now| now == *fingerprint);
        if !still_the_same {
            return Err(ProxyError::SourceChanged {
                file_path: source_path.to_path_buf(),
            });
        }
        let written =
            backend
                .probe(unfinished_path)
                .map_err(|error| ProxyError::UnreadableProxy {
                    file_path: source_path.to_path_buf(),
                    reason: error.to_string(),
                })?;
        if written.picture_size != Some(proxy_size) {
            return Err(ProxyError::UnreadableProxy {
                file_path: source_path.to_path_buf(),
                reason: format!(
                    "its pictures are {:?} instead of {proxy_size:?}",
                    written.picture_size
                ),
            });
        }
        let description = ProxyDescription {
            format_version: PROXY_FORMAT_VERSION,
            source: fingerprint.clone(),
            width_in_pixels: proxy_size.width_in_pixels,
            height_in_pixels: proxy_size.height_in_pixels,
            made_as: self.format.made_as(),
        };
        let proxy_path = self.proxy_path_for(key);
        fs::rename(unfinished_path, &proxy_path).map_err(disk_error(format!(
            "naming the proxy \"{}\"",
            proxy_path.display()
        )))?;
        write_description(&self.description_path_for(key), &description)?;
        Ok(ProxyMakingOutcome::Ready(ReadyProxy {
            source_path: source_path.to_path_buf(),
            source_fingerprint: fingerprint.clone(),
            proxy_path,
            picture_size: proxy_size,
        }))
    }

    /// The space the cache takes on disk.
    pub fn size_in_bytes(&self) -> u64 {
        self.entries()
            .iter()
            .map(|entry| entry.length_in_bytes)
            .sum()
    }

    /// Deletes every proxy except those in `kept_proxies`, and every unfinished
    /// one older than a day. Files in use elsewhere stay. Returns the space freed.
    pub fn remove_proxies_except(&self, kept_proxies: &HashSet<PathBuf>) -> u64 {
        self.remove_entries(self.entries(), kept_proxies)
    }

    /// Deletes the least recently used proxies (except `kept_proxies`) until
    /// the cache takes at most `largest_size_in_bytes`. Returns the space freed.
    pub fn trim_to_size(&self, largest_size_in_bytes: u64, kept_proxies: &HashSet<PathBuf>) -> u64 {
        let excess = self.size_in_bytes().saturating_sub(largest_size_in_bytes);
        self.remove_entries(
            self.oldest_entries_taking(excess, kept_proxies),
            kept_proxies,
        )
    }

    /// Deletes the least recently used proxies (except `kept_proxies`) until
    /// `needed_bytes` are freed; none when all of them together take less, since
    /// losing them would be for nothing. Returns the space freed.
    pub fn free_space(&self, needed_bytes: u64, kept_proxies: &HashSet<PathBuf>) -> u64 {
        let entries = self.oldest_entries_taking(needed_bytes, kept_proxies);
        let found: u64 = entries.iter().map(|entry| entry.length_in_bytes).sum();
        if found < needed_bytes {
            return 0;
        }
        self.remove_entries(entries, kept_proxies)
    }

    /// The least recently used entries (except `kept_proxies`) that take
    /// `size_in_bytes` together, or all of them when they take less.
    fn oldest_entries_taking(
        &self,
        size_in_bytes: u64,
        kept_proxies: &HashSet<PathBuf>,
    ) -> Vec<CacheEntry> {
        let mut entries = self.entries();
        entries.retain(|entry| !kept_proxies.contains(&entry.proxy_path));
        entries.sort_by_key(|entry| entry.last_used);
        let mut found = 0;
        let count = entries
            .iter()
            .take_while(|entry| {
                let is_needed = found < size_in_bytes;
                found += entry.length_in_bytes;
                is_needed
            })
            .count();
        entries.truncate(count);
        entries
    }

    /// Deletes the proxies of older format versions, the first time it is called.
    fn remove_older_versions_once(&self) {
        if self
            .has_looked_for_older_versions
            .swap(true, Ordering::Relaxed)
        {
            return;
        }
        let of_older_versions = self
            .entries()
            .into_iter()
            .filter(CacheEntry::is_a_proxy_of_an_older_version)
            .collect();
        self.remove_entries(of_older_versions, &HashSet::new());
    }

    fn remove_entries(&self, entries: Vec<CacheEntry>, kept_proxies: &HashSet<PathBuf>) -> u64 {
        let mut freed = 0;
        for entry in entries {
            if kept_proxies.contains(&entry.proxy_path) {
                continue;
            }
            // The proxy first: a description without its proxy is harmless.
            if fs::remove_file(&entry.proxy_path).is_ok() || !entry.proxy_path.exists() {
                freed += entry.length_in_bytes;
                if let Some(description_path) = &entry.description_path {
                    let _ = fs::remove_file(description_path);
                }
            }
        }
        freed
    }

    /// Every proxy, description and old unfinished file of the cache.
    fn entries(&self) -> Vec<CacheEntry> {
        let Ok(listing) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for item in listing.flatten() {
            let path = item.path();
            let Ok(metadata) = item.metadata() else {
                continue;
            };
            let name = item.file_name().to_string_lossy().into_owned();
            if name.ends_with(UNFINISHED_SUFFIX) {
                let is_old = metadata
                    .modified()
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age > Duration::from_secs(24 * 60 * 60));
                if is_old {
                    entries.push(CacheEntry {
                        proxy_path: path,
                        description_path: None,
                        length_in_bytes: metadata.len(),
                        last_used: SystemTime::UNIX_EPOCH,
                    });
                }
                continue;
            }
            let Some(key) = name.strip_suffix(&format!(".{PROXY_EXTENSION}")) else {
                continue;
            };
            let description_path = self.description_path_for(key);
            let last_used = fs::metadata(&description_path)
                .and_then(|description| description.modified())
                .or_else(|_| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let description_length = fs::metadata(&description_path).map_or(0, |m| m.len());
            entries.push(CacheEntry {
                proxy_path: path,
                description_path: Some(description_path),
                length_in_bytes: metadata.len() + description_length,
                last_used,
            });
        }
        entries
    }
}

/// One proxy in the cache folder.
struct CacheEntry {
    proxy_path: PathBuf,
    description_path: Option<PathBuf>,
    length_in_bytes: u64,
    last_used: SystemTime,
}

impl CacheEntry {
    /// Whether Kadr made this file, in an older version of the format: its
    /// description says so, and its name is the one that version gave it. Any
    /// other file stays, and so do the proxies of a newer Kadr.
    fn is_a_proxy_of_an_older_version(&self) -> bool {
        let Some(description) = self
            .description_path
            .as_deref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|text| serde_json::from_slice::<ProxyDescription>(&text).ok())
        else {
            return false;
        };
        let version = description.format_version;
        let name = self.proxy_path.file_stem().and_then(|stem| stem.to_str());
        version < PROXY_FORMAT_VERSION
            && name == Some(description.source.cache_key_in_version(version).as_str())
    }
}

/// Writes a proxy's description atomically (a temporary file, then a rename).
fn write_description(
    description_path: &Path,
    description: &ProxyDescription,
) -> Result<(), ProxyError> {
    let text = serde_json::to_vec_pretty(description).map_err(|error| ProxyError::Disk {
        action: "describing the proxy".to_string(),
        source: io::Error::other(error),
    })?;
    let temporary_path = description_path.with_extension(format!(
        "{DESCRIPTION_EXTENSION}.{}{UNFINISHED_SUFFIX}",
        std::process::id()
    ));
    fs::write(&temporary_path, text).map_err(disk_error(format!(
        "writing \"{}\"",
        temporary_path.display()
    )))?;
    fs::rename(&temporary_path, description_path).map_err(|error| {
        let _ = fs::remove_file(&temporary_path);
        ProxyError::Disk {
            action: format!("writing \"{}\"", description_path.display()),
            source: error,
        }
    })
}

/// Marks a proxy as just used, for trimming. Failing changes nothing.
fn mark_as_used(description_path: &Path) {
    if let Ok(file) = fs::File::options().write(true).open(description_path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// A proxy known to the preview, with when its source was last checked.
#[derive(Debug, Clone)]
struct RegisteredProxy {
    proxy: ReadyProxy,
    checked_at: Instant,
}

/// The proxies the preview may use now, by source path, shared between the
/// thread that makes them and the threads that show pictures.
///
/// Each lookup re-checks, at most every two seconds, that the source has not
/// changed since its proxy was made; a changed source loses its proxy.
#[derive(Debug)]
pub struct ReadyProxies {
    proxies: Mutex<HashMap<PathBuf, RegisteredProxy>>,
    are_enabled: AtomicBool,
}

impl Default for ReadyProxies {
    fn default() -> Self {
        Self {
            proxies: Mutex::new(HashMap::new()),
            are_enabled: AtomicBool::new(true),
        }
    }
}

impl ReadyProxies {
    /// No proxy yet, and proxies used once there are some.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets the preview use `proxy` for its source.
    pub fn add(&self, proxy: ReadyProxy) {
        self.lock().insert(
            proxy.source_path.clone(),
            RegisteredProxy {
                proxy,
                checked_at: Instant::now(),
            },
        );
    }

    /// Stops using the proxy of `source_path`, if any.
    pub fn remove(&self, source_path: &Path) {
        self.lock().remove(source_path);
    }

    /// Stops using every proxy.
    pub fn clear(&self) {
        self.lock().clear();
    }

    /// Stops using the proxies of every other source than `source_paths`: the
    /// ones of a project that was left.
    pub fn keep_only(&self, source_paths: &[PathBuf]) {
        self.lock()
            .retain(|source_path, _| source_paths.contains(source_path));
    }

    /// Turns the use of proxies on or off (they stay listed).
    pub fn set_enabled(&self, are_enabled: bool) {
        self.are_enabled.store(are_enabled, Ordering::Relaxed);
    }

    /// Whether proxies are used.
    pub fn are_enabled(&self) -> bool {
        self.are_enabled.load(Ordering::Relaxed)
    }

    /// The proxy files listed, used or not.
    pub fn proxy_paths(&self) -> HashSet<PathBuf> {
        self.lock()
            .values()
            .map(|registered| registered.proxy.proxy_path.clone())
            .collect()
    }

    /// The proxy of `source_path`, if one is listed for it.
    pub fn listed_proxy_of(&self, source_path: &Path) -> Option<ReadyProxy> {
        self.lock()
            .get(source_path)
            .map(|registered| registered.proxy.clone())
    }

    /// The proxy to read instead of `source_path`, when proxies are on and the
    /// source is unchanged since its proxy was made.
    pub fn proxy_for(&self, source_path: &Path) -> Option<ReadyProxy> {
        if !self.are_enabled() {
            return None;
        }
        let mut proxies = self.lock();
        let registered = proxies.get_mut(source_path)?;
        if registered.checked_at.elapsed() >= SOURCE_CHECK_INTERVAL {
            let is_unchanged = SourceFingerprint::of(source_path)
                .is_ok_and(|now| now == registered.proxy.source_fingerprint);
            if !is_unchanged {
                proxies.remove(source_path);
                return None;
            }
            registered.checked_at = Instant::now();
        }
        Some(registered.proxy.clone())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, RegisteredProxy>> {
        self.proxies
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// `region`, given in the pixels of a picture of `original_size`, moved to a
/// picture of `shown_size` (a proxy): the area, the blur radius, the pixel
/// blocks and the edge softness all scale, so the proxy shows the same result.
pub fn hidden_region_for_picture_size(
    region: &HiddenRegion,
    original_size: PictureSize,
    shown_size: PictureSize,
) -> HiddenRegion {
    if original_size == shown_size
        || original_size.width_in_pixels == 0
        || original_size.height_in_pixels == 0
    {
        return *region;
    }
    let horizontal = shown_size.width_in_pixels as f32 / original_size.width_in_pixels as f32;
    let vertical = shown_size.height_in_pixels as f32 / original_size.height_in_pixels as f32;
    let average = (horizontal + vertical) / 2.0;
    let style = match region.style {
        BlurStyle::GaussianBlur { radius_in_pixels } => BlurStyle::GaussianBlur {
            radius_in_pixels: radius_in_pixels * average,
        },
        BlurStyle::Pixelate {
            block_size_in_pixels,
        } => BlurStyle::Pixelate {
            block_size_in_pixels: ((block_size_in_pixels as f32 * average).round() as u32).max(1),
        },
        BlurStyle::SolidFill { color } => BlurStyle::SolidFill { color },
    };
    HiddenRegion {
        area: PixelRegion {
            left_in_pixels: region.area.left_in_pixels * horizontal,
            top_in_pixels: region.area.top_in_pixels * vertical,
            width_in_pixels: region.area.width_in_pixels * horizontal,
            height_in_pixels: region.area.height_in_pixels * vertical,
        },
        style,
        shape: region.shape,
        edge_softness_in_pixels: region.edge_softness_in_pixels * average,
    }
}

#[cfg(test)]
mod tests {
    use kadr_core::effect::BlurShape;
    use kadr_core::picture_orientation::PictureOrientation;
    use kadr_core::time::FrameRate;
    use kadr_media::ChromaSubsampling;

    use super::*;

    fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }

    fn video(
        codec_name: &str,
        picture_size: PictureSize,
        frames_per_second: u32,
    ) -> VideoStreamDetails {
        VideoStreamDetails {
            codec_name: codec_name.to_string(),
            picture_size,
            orientation: PictureOrientation::UPRIGHT,
            frame_rate: Some(FrameRate::new(frames_per_second, 1).unwrap()),
            bits_per_sample: 8,
            chroma_subsampling: ChromaSubsampling::Yuv420,
            bit_rate_in_bits_per_second: Some(20_000_000),
            has_transparency: false,
        }
    }

    #[test]
    fn pictures_larger_than_1080p_get_a_proxy() {
        for picture_size in [
            size(3840, 2160),
            size(2160, 3840),
            size(2560, 1440),
            size(2704, 1520),
        ] {
            assert_eq!(
                proxy_need_of(&video("h264", picture_size, 30)),
                Some(ProxyReason::LargePicture),
                "{picture_size:?}"
            );
        }
        for picture_size in [size(1920, 1080), size(1080, 1920), size(1280, 720)] {
            assert_eq!(proxy_need_of(&video("h264", picture_size, 30)), None);
        }
    }

    #[test]
    fn slow_codecs_frame_rates_and_formats_get_a_proxy() {
        let full_hd = size(1920, 1080);
        assert_eq!(proxy_need_of(&video("h264", full_hd, 60)), None);
        assert_eq!(
            proxy_need_of(&video("h264", full_hd, 120)),
            Some(ProxyReason::SlowToDecode)
        );
        assert_eq!(proxy_need_of(&video("hevc", full_hd, 30)), None);
        assert_eq!(
            proxy_need_of(&video("hevc", full_hd, 60)),
            Some(ProxyReason::SlowToDecode)
        );
        let ten_bit_hevc = VideoStreamDetails {
            bits_per_sample: 10,
            ..video("hevc", full_hd, 30)
        };
        assert_eq!(
            proxy_need_of(&ten_bit_hevc),
            Some(ProxyReason::SlowToDecode)
        );
        let ten_bit_hevc_720p = VideoStreamDetails {
            bits_per_sample: 10,
            ..video("hevc", size(1280, 720), 30)
        };
        assert_eq!(proxy_need_of(&ten_bit_hevc_720p), None);
    }

    #[test]
    fn very_high_bit_rates_get_a_proxy() {
        let intermediate = VideoStreamDetails {
            bit_rate_in_bits_per_second: Some(220_000_000),
            ..video("prores", size(1920, 1080), 30)
        };
        assert_eq!(proxy_need_of(&intermediate), Some(ProxyReason::HighBitRate));
    }

    #[test]
    fn videos_that_may_be_transparent_get_no_proxy() {
        let transparent = |details: VideoStreamDetails| VideoStreamDetails {
            has_transparency: true,
            chroma_subsampling: ChromaSubsampling::Other,
            ..details
        };
        let prores_4444 = VideoStreamDetails {
            bits_per_sample: 12,
            bit_rate_in_bits_per_second: Some(275_000_000),
            ..video("prores", size(1920, 1080), 25)
        };
        assert_eq!(proxy_need_of(&prores_4444), Some(ProxyReason::HighBitRate));
        assert_eq!(proxy_need_of(&transparent(prores_4444)), None);
        assert_eq!(
            proxy_need_of(&transparent(video("qtrle", size(3840, 2160), 30))),
            None
        );
    }

    /// A backend whose only video is 4K and may be transparent.
    struct TransparentVideoBackend;

    impl MediaBackend for TransparentVideoBackend {
        fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
            Err(MediaError::NoVideoStream {
                file_path: file_path.to_path_buf(),
            })
        }

        fn open_video_source(
            &self,
            file_path: &Path,
        ) -> Result<Box<dyn kadr_media::VideoFrameSource>, MediaError> {
            Err(MediaError::NoVideoStream {
                file_path: file_path.to_path_buf(),
            })
        }

        fn decode_audio_segment(
            &self,
            _request: &kadr_media::AudioSegmentRequest,
        ) -> Result<kadr_media::AudioBuffer, MediaError> {
            Err(MediaError::InvalidRequest {
                reason: "no sound here".to_string(),
            })
        }

        fn create_export_sink(
            &self,
            _settings: &kadr_media::ExportSinkSettings,
        ) -> Result<Box<dyn kadr_media::ExportSink>, MediaError> {
            Err(MediaError::InvalidRequest {
                reason: "no export here".to_string(),
            })
        }

        fn describe_video_stream(
            &self,
            _file_path: &Path,
        ) -> Result<VideoStreamDetails, MediaError> {
            Ok(VideoStreamDetails {
                has_transparency: true,
                ..video("prores", size(3840, 2160), 25)
            })
        }

        fn make_video_proxy(
            &self,
            _settings: &VideoProxySettings,
            _on_progress: &mut dyn FnMut(Timestamp) -> ControlFlow<()>,
        ) -> Result<VideoProxyOutcome, MediaError> {
            panic!("no proxy is made of a video that may be transparent");
        }
    }

    #[test]
    fn making_a_proxy_of_a_video_that_may_be_transparent_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("overlay.mov");
        fs::write(&source, b"pictures").unwrap();
        let cache = ProxyCache::new(folder.path().join("proxies"));
        let description = MediaAssetDescription {
            file_path: source.clone(),
            display_name: "overlay.mov".to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(2)),
            picture_size: Some(size(3840, 2160)),
            frame_rate: Some(FrameRate::new(25, 1).unwrap()),
            audio_format: None,
        };
        let refused = cache.make_proxy(&TransparentVideoBackend, &description, |_| {
            ControlFlow::Continue(())
        });
        assert!(
            matches!(refused, Err(ProxyError::TransparentVideo { ref file_path }) if *file_path == source),
            "{refused:?}"
        );
        assert!(!cache.folder().exists(), "nothing was written");
    }

    #[test]
    fn proxies_fit_inside_1080p_with_even_sides() {
        assert_eq!(proxy_picture_size_for(size(3840, 2160)), size(1920, 1080));
        assert_eq!(proxy_picture_size_for(size(2160, 3840)), size(1080, 1920));
        assert_eq!(proxy_picture_size_for(size(4096, 2160)), size(1920, 1012));
        assert_eq!(proxy_picture_size_for(size(1920, 1080)), size(1920, 1080));
        assert_eq!(proxy_picture_size_for(size(1279, 719)), size(1278, 718));
    }

    #[test]
    fn fingerprints_change_with_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("video.mp4");
        fs::write(&path, b"first").unwrap();
        let first = SourceFingerprint::of(&path).unwrap();
        assert_eq!(
            SourceFingerprint::of(&path).unwrap().cache_key(),
            first.cache_key()
        );
        fs::write(&path, b"second, longer").unwrap();
        let second = SourceFingerprint::of(&path).unwrap();
        assert_ne!(second.cache_key(), first.cache_key());
        let moved = folder.path().join("moved.mp4");
        fs::rename(&path, &moved).unwrap();
        assert_ne!(
            SourceFingerprint::of(&moved).unwrap().cache_key(),
            second.cache_key()
        );
    }

    #[test]
    fn proxies_of_older_versions_go_when_the_cache_is_first_used_and_nothing_else_does() {
        let folder = tempfile::tempdir().unwrap();
        let cache = ProxyCache::new(folder.path().join("proxies"));
        fs::create_dir_all(cache.folder()).unwrap();
        let put_proxy = |source_name: &str, format_version: u32, named_as_version: u32| {
            let source = folder.path().join(source_name);
            fs::write(&source, source_name).unwrap();
            let fingerprint = SourceFingerprint::of(&source).unwrap();
            let key = fingerprint.cache_key_in_version(named_as_version);
            let paths = [cache.proxy_path_for(&key), cache.description_path_for(&key)];
            fs::write(&paths[0], b"proxy").unwrap();
            let description = ProxyDescription {
                format_version,
                source: fingerprint,
                width_in_pixels: 1280,
                height_in_pixels: 720,
                made_as: cache.format().made_as(),
            };
            write_description(&paths[1], &description).unwrap();
            paths
        };
        let version = PROXY_FORMAT_VERSION;
        let older = put_proxy("older.mp4", version - 1, version - 1);
        let much_older = put_proxy("much_older.mp4", 1, 1);
        let current = put_proxy("current.mp4", version, version);
        let newer = put_proxy("newer.mp4", version + 1, version + 1);
        // Not under the name Kadr would have given it.
        let renamed = put_proxy("renamed.mp4", version - 1, version + 7);
        let holiday = cache.folder().join("holiday.mp4");
        fs::write(&holiday, b"a video someone put here").unwrap();

        let ready = cache.ready_proxy_of(&folder.path().join("current.mp4"));

        assert_eq!(ready.unwrap().proxy_path, current[0]);
        for path in older.iter().chain(&much_older) {
            assert!(!path.exists(), "{} is still there", path.display());
        }
        for path in current.iter().chain(&newer).chain(&renamed) {
            assert!(path.exists(), "{} is gone", path.display());
        }
        assert!(holiday.exists());

        // Once: a copy of the cache does not look again.
        let late = put_proxy("late.mp4", version - 1, version - 1);
        cache
            .clone()
            .ready_proxy_of(&folder.path().join("late.mp4"));
        assert!(late[0].exists());
    }

    #[test]
    fn a_proxy_whose_description_does_not_match_is_not_used() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("video.mp4");
        fs::write(&source, b"pictures").unwrap();
        let cache = ProxyCache::with_format(folder.path().join("proxies"), ProxyFormat::COMPUTER);
        fs::create_dir_all(cache.folder()).unwrap();
        let fingerprint = SourceFingerprint::of(&source).unwrap();
        let key = fingerprint.cache_key();
        fs::write(cache.proxy_path_for(&key), b"proxy").unwrap();
        let description = ProxyDescription {
            format_version: PROXY_FORMAT_VERSION,
            source: fingerprint,
            width_in_pixels: 1920,
            height_in_pixels: 1080,
            made_as: ProxyFormat::COMPUTER.made_as(),
        };
        write_description(&cache.description_path_for(&key), &description).unwrap();
        assert_eq!(
            cache.ready_proxy_of(&source).unwrap().picture_size,
            size(1920, 1080)
        );

        let older_format = ProxyDescription {
            format_version: PROXY_FORMAT_VERSION + 1,
            ..description.clone()
        };
        write_description(&cache.description_path_for(&key), &older_format).unwrap();
        assert_eq!(cache.ready_proxy_of(&source), None);

        // A phone's proxy is not a computer's, and the other way round.
        write_description(&cache.description_path_for(&key), &description).unwrap();
        let phone_cache = ProxyCache::with_format(cache.folder().to_path_buf(), ProxyFormat::PHONE);
        assert_eq!(phone_cache.ready_proxy_of(&source), None);
        let phone_description = ProxyDescription {
            made_as: ProxyFormat::PHONE.made_as(),
            ..description
        };
        write_description(&cache.description_path_for(&key), &phone_description).unwrap();
        assert!(phone_cache.ready_proxy_of(&source).is_some());
        assert_eq!(cache.ready_proxy_of(&source), None);
    }

    #[test]
    fn descriptions_written_before_phones_made_proxies_are_a_computers() {
        let description = ProxyDescription {
            format_version: PROXY_FORMAT_VERSION,
            source: SourceFingerprint {
                canonical_path: PathBuf::from("videos/clip.mp4"),
                length_in_bytes: 8,
                modified_nanoseconds: 1,
            },
            width_in_pixels: 1920,
            height_in_pixels: 1080,
            made_as: ProxyFormat::PHONE.made_as(),
        };
        // The same description as it was written before `madeAs` existed.
        let mut written_before = serde_json::to_value(&description).unwrap();
        written_before
            .as_object_mut()
            .unwrap()
            .remove("madeAs")
            .unwrap();
        let read: ProxyDescription = serde_json::from_value(written_before).unwrap();
        assert_eq!(read.made_as, ProxyFormat::COMPUTER.made_as());
        assert_eq!(read.source, description.source);
    }

    #[test]
    fn a_phone_gives_every_opaque_video_a_small_proxy_that_is_quick_to_jump_in() {
        let phone = ProxyFormat::PHONE;
        assert_eq!(
            phone.need_of(&video("h264", size(1920, 1080), 30)),
            Some(ProxyReason::SlowToJump)
        );
        assert_eq!(
            phone.need_of(&video("h264", size(640, 360), 30)),
            Some(ProxyReason::SlowToJump)
        );
        assert_eq!(
            phone.need_of(&video("hevc", size(3840, 2160), 30)),
            Some(ProxyReason::LargePicture)
        );
        let transparent = VideoStreamDetails {
            has_transparency: true,
            ..video("h264", size(1920, 1080), 30)
        };
        assert_eq!(phone.need_of(&transparent), None);
        assert_eq!(phone.frames_per_keyframe, 8);
        // Proxies with nothing but keyframes, from before, are made again.
        let all_keyframes = ProxyFormat {
            frames_per_keyframe: 1,
            ..phone
        };
        assert_ne!(all_keyframes.made_as(), phone.made_as());
        assert_eq!(phone.picture_size_for(size(1920, 1080)), size(1280, 720));
        assert_eq!(phone.picture_size_for(size(1080, 1920)), size(720, 1280));
        assert_eq!(phone.picture_size_for(size(3840, 2160)), size(1280, 720));
        assert_eq!(phone.picture_size_for(size(640, 360)), size(640, 360));
        // A computer keeps its rule and its 1080p proxies.
        let computer = ProxyFormat::COMPUTER;
        assert_eq!(computer.need_of(&video("h264", size(1920, 1080), 30)), None);
        assert_eq!(
            computer.picture_size_for(size(3840, 2160)),
            size(1920, 1080)
        );
        assert_eq!(computer.frames_per_keyframe, PROXY_FRAMES_PER_KEYFRAME);
    }

    /// A cache in `folder` holding the proxies "old", "middle" and "new", of 102
    /// bytes each, last used in that order.
    fn cache_of_three_proxies(folder: &Path) -> ProxyCache {
        let cache = ProxyCache::new(folder.to_path_buf());
        let now = SystemTime::now();
        for (index, key) in ["old", "middle", "new"].into_iter().enumerate() {
            fs::write(cache.proxy_path_for(key), vec![0; 100]).unwrap();
            let description_path = cache.description_path_for(key);
            fs::write(&description_path, b"{}").unwrap();
            let file = fs::File::options()
                .write(true)
                .open(&description_path)
                .unwrap();
            file.set_modified(now - Duration::from_secs(1_000 - 100 * index as u64))
                .unwrap();
        }
        cache
    }

    #[test]
    fn freeing_space_deletes_no_more_than_needed_and_nothing_when_it_is_not_enough() {
        let folder = tempfile::tempdir().unwrap();
        let cache = cache_of_three_proxies(folder.path());
        let kept = HashSet::from([cache.proxy_path_for("old")]);
        // "old" is kept: the two others take 204 bytes.
        assert_eq!(cache.free_space(205, &kept), 0);
        assert_eq!(cache.size_in_bytes(), 306);
        assert_eq!(cache.free_space(0, &kept), 0);
        assert_eq!(cache.free_space(100, &kept), 102);
        assert!(cache.proxy_path_for("old").exists());
        assert!(!cache.proxy_path_for("middle").exists());
        assert!(cache.proxy_path_for("new").exists());
    }

    #[test]
    fn trimming_removes_the_least_recently_used_proxies_first() {
        let folder = tempfile::tempdir().unwrap();
        let cache = cache_of_three_proxies(folder.path());
        let kept = HashSet::from([cache.proxy_path_for("old")]);
        let freed = cache.trim_to_size(150, &kept);
        assert_eq!(freed, 102 * 2);
        assert!(cache.proxy_path_for("old").exists());
        assert!(!cache.proxy_path_for("middle").exists());
        assert!(!cache.proxy_path_for("new").exists());
        assert_eq!(cache.size_in_bytes(), 102);
        assert_eq!(cache.remove_proxies_except(&HashSet::new()), 102);
        assert_eq!(cache.size_in_bytes(), 0);
    }

    #[test]
    fn listed_proxies_are_dropped_when_their_source_changes() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("video.mp4");
        fs::write(&source, b"pictures").unwrap();
        let proxies = ReadyProxies::new();
        let proxy = ReadyProxy {
            source_path: source.clone(),
            source_fingerprint: SourceFingerprint::of(&source).unwrap(),
            proxy_path: folder.path().join("proxy.mp4"),
            picture_size: size(960, 540),
        };
        proxies.add(proxy.clone());
        assert_eq!(proxies.proxy_for(&source), Some(proxy.clone()));
        proxies.set_enabled(false);
        assert_eq!(proxies.proxy_for(&source), None);
        proxies.set_enabled(true);

        // Another project is open, which shows the same video, then one that does not.
        proxies.keep_only(&[PathBuf::from("other.mp4"), source.clone()]);
        assert_eq!(proxies.listed_proxy_of(&source), Some(proxy.clone()));
        proxies.keep_only(&[PathBuf::from("other.mp4")]);
        assert_eq!(proxies.listed_proxy_of(&source), None);
        proxies.add(proxy);

        fs::write(&source, b"other pictures").unwrap();
        // Pretend the last check was long ago.
        proxies.lock().get_mut(&source).unwrap().checked_at =
            Instant::now() - SOURCE_CHECK_INTERVAL;
        assert_eq!(proxies.proxy_for(&source), None);
        assert_eq!(proxies.listed_proxy_of(&source), None);
    }

    #[test]
    fn hidden_regions_scale_to_the_proxy() {
        let region = HiddenRegion {
            area: PixelRegion {
                left_in_pixels: 1000.0,
                top_in_pixels: 400.0,
                width_in_pixels: 200.0,
                height_in_pixels: 300.0,
            },
            style: BlurStyle::Pixelate {
                block_size_in_pixels: 25,
            },
            shape: BlurShape::Ellipse,
            edge_softness_in_pixels: 8.0,
        };
        let scaled = hidden_region_for_picture_size(&region, size(3840, 2160), size(1920, 1080));
        assert_eq!(scaled.area.left_in_pixels, 500.0);
        assert_eq!(scaled.area.top_in_pixels, 200.0);
        assert_eq!(scaled.area.width_in_pixels, 100.0);
        assert_eq!(scaled.area.height_in_pixels, 150.0);
        assert_eq!(
            scaled.style,
            BlurStyle::Pixelate {
                block_size_in_pixels: 13
            }
        );
        assert_eq!(scaled.edge_softness_in_pixels, 4.0);
        let unchanged = hidden_region_for_picture_size(&region, size(1920, 1080), size(1920, 1080));
        assert_eq!(unchanged, region);
    }
}

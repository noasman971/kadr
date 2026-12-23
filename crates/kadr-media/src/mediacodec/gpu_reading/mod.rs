//! Reading a decoder's pictures with the GPU, for those given smaller than the video
//! (decision record 0074).
//!
//! A phone's decoder can leave its pictures where the GPU reads them, without any
//! copy. A 4K picture of 10 bits is 25 MB: reading it with the processor to keep a
//! 1280 × 720 one was most of the time spent making a proxy. Here the GPU shrinks it,
//! turns it upright and converts its colours, and only the small picture is copied,
//! 1.4 MB.
//!
//! Every picture is asked of the decoder, waited for, drawn and read back before the
//! next: the decoder goes on with the following ones meanwhile.
//!
//! The colours are those of `dynamic_range`, whose numbers the shader uses. It needs
//! the picture's own YUV values (`GL_EXT_YUV_target`): left to itself, OpenGL converts
//! them to RGB in a way that depends on the phone. A GPU without that extension, or
//! that fails, is not asked again, and the processor reads the pictures as before.

mod graphics;
mod shaders;

use std::ffi::c_int;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use ndk::hardware_buffer::HardwareBufferUsage;
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use ndk::native_window::NativeWindow;

use self::graphics::{Graphics, GraphicsContext, PixelKind, Program, Target, Texture};
use super::color_tags::PictureColors;
use crate::dynamic_range::{ConversionNumbers, SourceColors, TransferCurve};
use crate::video_frame::YuvPicture;

/// The pictures the decoder may leave at once: the one being read, and the next.
const PICTURES_AT_ONCE: i32 = 3;
/// How long a picture may take to come once the decoder was asked to show it.
const PICTURE_TIMEOUT: Duration = Duration::from_secs(1);
/// The extension that gives a picture's own YUV values.
const YUV_TARGET_EXTENSION: &str = "GL_EXT_YUV_target";
/// The most reads averaged on each side of a pixel.
const MOST_READS_PER_SIDE: u32 = 8;

/// The environment variable that leaves the GPU out when it is `off`, to compare both
/// ways of reading on a phone.
const SWITCH: &str = "KADR_GPU_READING";

/// Why this phone's GPU cannot read pictures, once it is known.
static KNOWN_FAILURE: Mutex<Option<String>> = Mutex::new(None);

/// What the pictures of a decoder are, and what is wanted of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WantedPicture {
    /// The size to give, upright.
    pub(crate) size: PictureSize,
    /// How the decoder's pictures are turned upright.
    pub(crate) orientation: PictureOrientation,
    /// What their values mean.
    pub(crate) colors: PictureColors,
    /// The bits of each of their samples.
    pub(crate) bit_depth: u32,
}

/// Reads the pictures one decoder shows on its [`GpuPictureReader::window`].
pub(crate) struct GpuPictureReader {
    images: ImageReader,
    window: NativeWindow,
    /// A message for each picture that arrived.
    arrivals: Receiver<()>,
    context: GraphicsContext,
    programs: Programs,
    /// What is drawn on and read from, for the pictures wanted last.
    prepared: Option<(WantedPicture, PreparedDrawing)>,
    /// The bytes read back, reused.
    bytes: Vec<u8>,
}

/// The programs, and the texture showing the decoder's picture.
struct Programs {
    shrink_and_convert: Program,
    lay_out_planes: Program,
    decoded_picture: Texture,
}

/// What depends on the pictures wanted.
struct PreparedDrawing {
    small_picture: Target,
    planes: Target,
    light_table: Option<Texture>,
    /// The decoder's codes in 10 or 8 bits.
    layout: PlanesLayout,
}

/// Where the planes are in the picture read back, whose pixels hold four samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlanesLayout {
    width: usize,
    height: usize,
    chroma_width: usize,
    chroma_height: usize,
    /// The pixels a row of U takes; V's starts after them.
    chroma_width_in_pixels: usize,
    /// The pixels in a row of the whole.
    width_in_pixels: usize,
}

impl PlanesLayout {
    fn new(size: PictureSize) -> Self {
        let (width, height) = (
            size.width_in_pixels as usize,
            size.height_in_pixels as usize,
        );
        let chroma_width = width.div_ceil(2);
        let chroma_width_in_pixels = chroma_width.div_ceil(4);
        Self {
            width,
            height,
            chroma_width,
            chroma_height: height.div_ceil(2),
            chroma_width_in_pixels,
            width_in_pixels: width.div_ceil(4).max(chroma_width_in_pixels * 2),
        }
    }

    /// The Y, U and V planes in `bytes`.
    fn planes_in(&self, bytes: &[u8]) -> [Vec<u8>; 3] {
        let row_length = self.width_in_pixels * 4;
        let plane = |first_row: usize, start: usize, width: usize, height: usize| {
            let mut samples = Vec::with_capacity(width * height);
            for row in bytes
                .chunks_exact(row_length.max(1))
                .skip(first_row)
                .take(height)
            {
                samples.extend_from_slice(&row[start..start + width]);
            }
            samples
        };
        let v_start = self.chroma_width_in_pixels * 4;
        [
            plane(0, 0, self.width, self.height),
            plane(self.height, 0, self.chroma_width, self.chroma_height),
            plane(self.height, v_start, self.chroma_width, self.chroma_height),
        ]
    }
}

/// Why the GPU is not asked to read pictures on this phone, if it is known.
pub(crate) fn known_failure() -> Option<String> {
    if std::env::var_os(SWITCH).is_some_and(|value| value == "off") {
        return Some(format!("{SWITCH} is off"));
    }
    KNOWN_FAILURE.lock().ok()?.clone()
}

/// Never asks this phone's GPU again, until the app starts again.
pub(crate) fn remember_failure(reason: &str) {
    if let Ok(mut known) = KNOWN_FAILURE.lock() {
        known.get_or_insert_with(|| reason.to_string());
    }
}

impl GpuPictureReader {
    /// Prepares the GPU for a decoder whose pictures are `stored_size` large.
    ///
    /// # Errors
    ///
    /// Says why this phone cannot.
    pub(crate) fn new(stored_size: PictureSize) -> Result<Self, String> {
        let (width, height) = (
            c_int::try_from(stored_size.width_in_pixels).map_err(|error| error.to_string())?,
            c_int::try_from(stored_size.height_in_pixels).map_err(|error| error.to_string())?,
        );
        let context = GraphicsContext::new()?;
        let programs = context.with(|graphics| {
            if !graphics.has_extension(YUV_TARGET_EXTENSION) {
                return Err(format!("the GPU has no {YUV_TARGET_EXTENSION}"));
            }
            Ok(Programs {
                shrink_and_convert: graphics
                    .compile_program(shaders::WHOLE_TARGET, shaders::SHRINK_AND_CONVERT)?,
                lay_out_planes: graphics
                    .compile_program(shaders::WHOLE_TARGET, shaders::LAY_OUT_PLANES)?,
                decoded_picture: graphics.make_external_texture(),
            })
        })?;
        let mut images = ImageReader::new_with_usage(
            width,
            height,
            ImageFormat::PRIVATE,
            HardwareBufferUsage::GPU_SAMPLED_IMAGE,
            PICTURES_AT_ONCE,
        )
        .map_err(|error| format!("preparing the decoder's window: {error}"))?;
        let (sender, arrivals) = channel();
        images
            .set_image_listener(Box::new(move |_| {
                // The reader is gone when nobody listens: nothing to say.
                let _ = sender.send(());
            }))
            .map_err(|error| format!("listening to the decoder's window: {error}"))?;
        let window = images
            .window()
            .map_err(|error| format!("opening the decoder's window: {error}"))?;
        Ok(Self {
            images,
            window,
            arrivals,
            context,
            programs,
            prepared: None,
            bytes: Vec::new(),
        })
    }

    /// Where the decoder shows its pictures.
    pub(crate) fn window(&self) -> &NativeWindow {
        &self.window
    }

    /// The picture the decoder was just asked to show, whose time in the file is
    /// `time_in_microseconds`, as `wanted`.
    ///
    /// # Errors
    ///
    /// Says why it did not come, or could not be read.
    pub(crate) fn read_picture(
        &mut self,
        time_in_microseconds: i64,
        wanted: WantedPicture,
    ) -> Result<YuvPicture, String> {
        let image = self.wait_for_picture(time_in_microseconds)?;
        let buffer = image
            .hardware_buffer()
            .map_err(|error| format!("finding the decoder's picture: {error}"))?;
        let whole = buffer.describe();
        let visible_part = visible_part_of(&image, (whole.width, whole.height));
        let Self {
            context,
            programs,
            prepared,
            bytes,
            ..
        } = self;
        let layout = context.with(|graphics| {
            if prepared
                .as_ref()
                .is_none_or(|(prepared_for, _)| *prepared_for != wanted)
            {
                if let Some((_, former)) = prepared.take() {
                    former.delete(graphics);
                }
                *prepared = Some((wanted, PreparedDrawing::new(graphics, programs, wanted)?));
            }
            let Some((_, drawing)) = prepared.as_ref() else {
                return Err("nothing was prepared".to_string());
            };
            graphics.with_decoded_picture(programs.decoded_picture, &buffer, || {
                drawing.draw(
                    graphics,
                    programs,
                    wanted,
                    visible_part,
                    (whole.width, whole.height),
                );
                graphics.read_back(drawing.planes, bytes)
            })?;
            Ok(drawing.layout)
        })?;
        let [y_plane, u_plane, v_plane] = layout.planes_in(bytes);
        YuvPicture::from_planes(
            wanted.size.width_in_pixels,
            wanted.size.height_in_pixels,
            y_plane,
            u_plane,
            v_plane,
            wanted.colors.color_space,
        )
        .map_err(|error| error.to_string())
    }

    /// Waits for the picture of `time_in_microseconds`; earlier ones, asked for
    /// before a jump, are let go.
    fn wait_for_picture(&self, time_in_microseconds: i64) -> Result<Image, String> {
        loop {
            match self
                .images
                .acquire_next_image()
                .map_err(|error| format!("taking the decoder's picture: {error}"))?
            {
                AcquireResult::Image(image) => {
                    let image_time = image
                        .timestamp()
                        .map_err(|error| format!("reading a picture's time: {error}"))?;
                    if image_time.div_euclid(1000) == time_in_microseconds {
                        return Ok(image);
                    }
                }
                AcquireResult::MaxImagesAcquired => {
                    return Err("too many pictures were kept".to_string());
                }
                AcquireResult::NoBufferAvailable => {
                    match self.arrivals.recv_timeout(PICTURE_TIMEOUT) {
                        Ok(()) => {}
                        Err(RecvTimeoutError::Timeout) => {
                            return Err("the decoder did not show its picture".to_string());
                        }
                        Err(RecvTimeoutError::Disconnected) => {
                            return Err("the decoder's window is closed".to_string());
                        }
                    }
                }
            }
        }
    }
}

impl PreparedDrawing {
    fn new(
        graphics: &Graphics<'_>,
        programs: &Programs,
        wanted: WantedPicture,
    ) -> Result<Self, String> {
        let layout = PlanesLayout::new(wanted.size);
        let small_picture = graphics.make_target(
            PixelKind::TenBits,
            wanted.size.width_in_pixels,
            wanted.size.height_in_pixels,
        )?;
        let planes = graphics.make_target(
            PixelKind::FourBytes,
            layout.width_in_pixels as u32,
            (layout.height + layout.chroma_height) as u32,
        )?;
        let program = programs.shrink_and_convert;
        graphics.use_program(program);
        let largest_code = ((1_u32 << wanted.bit_depth) - 1) as f32;
        let codes_per_eight_bit_code = (1_u32 << (wanted.bit_depth - 8)) as f32;
        let PictureOrientation {
            is_transposed,
            is_flipped_horizontally,
            is_flipped_vertically,
        } = wanted.orientation;
        graphics.set_whole_numbers(program, c"decoded_picture", &[0]);
        graphics.set_whole_numbers(program, c"light_table", &[1]);
        graphics.set_whole_numbers(
            program,
            c"orientation",
            &[
                c_int::from(is_transposed),
                c_int::from(is_flipped_horizontally),
                c_int::from(is_flipped_vertically),
            ],
        );
        graphics.set_numbers(
            program,
            c"target_size",
            &[[layout.width as f32, layout.height as f32]],
        );
        graphics.set_numbers(program, c"largest_code", &[[largest_code]]);
        graphics.set_numbers(
            program,
            c"code_in_eight_bits",
            &[[1.0 / (codes_per_eight_bit_code * 255.0)]],
        );
        let light_table = match wanted.colors.to_convert {
            None => {
                graphics.set_whole_numbers(program, c"conversion", &[0]);
                None
            }
            Some(colors) => Some(set_conversion(graphics, program, colors, wanted.bit_depth)?),
        };
        let program = programs.lay_out_planes;
        graphics.use_program(program);
        graphics.set_whole_numbers(program, c"picture", &[0]);
        graphics.set_whole_numbers(
            program,
            c"picture_size",
            &[layout.width as c_int, layout.height as c_int],
        );
        graphics.set_whole_numbers(
            program,
            c"chroma_width_in_pixels",
            &[layout.chroma_width_in_pixels as c_int],
        );
        graphics.check("preparing the GPU's programs")?;
        Ok(Self {
            small_picture,
            planes,
            light_table,
            layout,
        })
    }

    fn delete(self, graphics: &Graphics<'_>) {
        graphics.delete_target(self.small_picture);
        graphics.delete_target(self.planes);
        if let Some(light_table) = self.light_table {
            graphics.delete_texture(light_table);
        }
    }

    /// Draws the decoder's picture, whose `visible_part` is in pixels, small, then
    /// its planes.
    fn draw(
        &self,
        graphics: &Graphics<'_>,
        programs: &Programs,
        wanted: WantedPicture,
        visible_part: [u32; 4],
        whole_size: (u32, u32),
    ) {
        let program = programs.shrink_and_convert;
        graphics.use_program(program);
        let [left, top, width, height] = visible_part;
        let (whole_width, whole_height) = (whole_size.0 as f32, whole_size.1 as f32);
        graphics.set_numbers(
            program,
            c"visible_part",
            &[[
                left as f32 / whole_width,
                top as f32 / whole_height,
                width as f32 / whole_width,
                height as f32 / whole_height,
            ]],
        );
        let upright_size = wanted.orientation.turned_size(PictureSize {
            width_in_pixels: width,
            height_in_pixels: height,
        });
        graphics.set_whole_numbers(
            program,
            c"reads_per_pixel",
            &[
                reads_per_pixel(upright_size.width_in_pixels, wanted.size.width_in_pixels),
                reads_per_pixel(upright_size.height_in_pixels, wanted.size.height_in_pixels),
            ],
        );
        if let Some(light_table) = self.light_table {
            graphics.show_texture(1, light_table);
        }
        graphics.draw_on(self.small_picture);
        graphics.use_program(programs.lay_out_planes);
        graphics.show_texture(0, self.small_picture.texture);
        graphics.draw_on(self.planes);
    }
}

/// How many reads are averaged on a side of each pixel of a picture shrunk from
/// `from` to `to` pixels on that side. Each read averages two samples itself: a
/// third of a 4K picture takes two reads a side and is as sharp as with three, in
/// 5.4 ms instead of 9 on a phone.
fn reads_per_pixel(from: u32, to: u32) -> c_int {
    from.div_ceil(to.max(1) * 2).clamp(1, MOST_READS_PER_SIDE) as c_int
}

/// Gives the shader what it needs to convert `colors` to SDR, and returns the table
/// of the light of each signal.
fn set_conversion(
    graphics: &Graphics<'_>,
    program: Program,
    colors: SourceColors,
    bit_depth: u32,
) -> Result<Texture, String> {
    let numbers = ConversionNumbers::new(colors, bit_depth);
    let conversion = match numbers.transfer {
        TransferCurve::Sdr => 1,
        TransferCurve::Pq => 2,
        TransferCurve::Hlg => 3,
    };
    graphics.set_whole_numbers(program, c"conversion", &[conversion]);
    graphics.set_numbers(program, c"luma_to_position", &[numbers.luma_to_position]);
    graphics.set_numbers(program, c"neutral_chroma", &[[numbers.neutral_chroma]]);
    graphics.set_numbers(
        program,
        c"position_from_chroma",
        &numbers.position_from_chroma,
    );
    graphics.set_numbers(program, c"luminance_weights", &[numbers.luminance_weights]);
    graphics.set_numbers(program, c"to_bt709", &numbers.to_bt709);
    graphics.set_numbers(program, c"scene_to_screen", &[numbers.scene_to_screen]);
    graphics.set_numbers(program, c"tone_mapping", &[numbers.tone_mapping]);
    graphics.set_numbers(program, c"sdr_luma_weights", &[numbers.sdr_luma_weights]);
    graphics.set_numbers(program, c"sdr_exponent", &[[numbers.sdr_exponent]]);
    graphics.make_table(&numbers.light_table)
}

/// The left, top, width and height of what is shown of `image`, in pixels of its
/// memory, which is `whole_size` large.
fn visible_part_of(image: &Image, whole_size: (u32, u32)) -> [u32; 4] {
    let (whole_width, whole_height) = whole_size;
    let whole = [0, 0, whole_width, whole_height];
    let Ok(crop) = image.crop_rect() else {
        return whole;
    };
    let side = |start: i32, end: i32, length: u32| {
        let start = u32::try_from(start).ok()?;
        let end = u32::try_from(end).ok()?.min(length);
        (end > start).then(|| (start, end - start))
    };
    match (
        side(crop.left, crop.right, whole_width),
        side(crop.top, crop.bottom, whole_height),
    ) {
        (Some((left, width)), Some((top, height))) => [left, top, width, height],
        _ => whole,
    }
}

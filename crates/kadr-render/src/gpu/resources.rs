//! GPU memory: pictures uploaded as textures, the canvas, the YUV output planes
//! and the buffers they are read back through.
//!
//! Textures are kept from one frame to the next and only re-created when a
//! picture changes size or kind, so a steady export allocates nothing per frame.

use std::sync::Arc;

use kadr_media::{VideoFrame, YuvPicture};

use super::pipelines::{CANVAS_FORMAT, OUTPUT_UNIFORM_SIZE_IN_BYTES, PLANE_FORMAT};
use super::read_back::FreeReadBacks;

/// Converts floats to the bytes the GPU expects (native endianness).
pub(crate) fn floats_as_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_ne_bytes())
        .collect()
}

/// A texture and the view shaders read it through.
pub(crate) struct TextureWithView {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
}

pub(crate) fn create_texture(
    device: &wgpu::Device,
    label: &str,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> TextureWithView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    TextureWithView { texture, view }
}

/// A 3D texture of `extent` (width, height, depth) for a colour LUT, filled
/// with `texels` (RGBA floats, x fastest, then y, then z).
pub(crate) fn create_color_lut_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    extent: [u32; 3],
    texels: &[f32],
) -> TextureWithView {
    let [width, height, depth] = extent.map(|side| side.max(1));
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Kadr colour LUT"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: depth,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: super::pipelines::COLOR_LUT_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes_per_texel = 4 * std::mem::size_of::<f32>() as u32;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &floats_as_bytes(texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * bytes_per_texel),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: depth,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    TextureWithView { texture, view }
}

/// Copies tightly packed rows into a texture.
fn write_texture_rows(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    bytes: &[u8],
    (width, height): (u32, u32),
    bytes_per_pixel: u32,
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * bytes_per_pixel),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// The three planes of a YUV picture on the GPU: Y at full size, U and V at half size.
pub(crate) struct YuvTextures {
    pub(crate) size: (u32, u32),
    pub(crate) luma: TextureWithView,
    pub(crate) chroma_u: TextureWithView,
    pub(crate) chroma_v: TextureWithView,
}

/// A picture uploaded to the GPU.
pub(crate) enum PictureTextures {
    /// One RGBA texture.
    Rgba {
        size: (u32, u32),
        rgba: TextureWithView,
    },
    /// Three single-channel textures (boxed: three times larger than the RGBA case).
    Yuv(Box<YuvTextures>),
}

const SAMPLED_TEXTURE_USAGE: wgpu::TextureUsages =
    wgpu::TextureUsages::TEXTURE_BINDING.union(wgpu::TextureUsages::COPY_DST);

impl PictureTextures {
    fn for_picture(device: &wgpu::Device, picture: &VideoFrame) -> Self {
        let size = (picture.width(), picture.height());
        match picture {
            VideoFrame::Rgba(_) => Self::Rgba {
                size,
                rgba: create_texture(
                    device,
                    "Kadr RGBA picture",
                    size,
                    wgpu::TextureFormat::Rgba8Unorm,
                    SAMPLED_TEXTURE_USAGE,
                ),
            },
            VideoFrame::Yuv420(_) => {
                let chroma_size = (
                    YuvPicture::chroma_width(size.0),
                    YuvPicture::chroma_height(size.1),
                );
                Self::Yuv(Box::new(YuvTextures {
                    size,
                    luma: create_texture(
                        device,
                        "Kadr Y plane",
                        size,
                        PLANE_FORMAT,
                        SAMPLED_TEXTURE_USAGE,
                    ),
                    chroma_u: create_texture(
                        device,
                        "Kadr U plane",
                        chroma_size,
                        PLANE_FORMAT,
                        SAMPLED_TEXTURE_USAGE,
                    ),
                    chroma_v: create_texture(
                        device,
                        "Kadr V plane",
                        chroma_size,
                        PLANE_FORMAT,
                        SAMPLED_TEXTURE_USAGE,
                    ),
                }))
            }
        }
    }

    /// Whether these textures can hold `picture` (same kind and size).
    fn fits(&self, picture: &VideoFrame) -> bool {
        let picture_size = (picture.width(), picture.height());
        match (self, picture) {
            (Self::Rgba { size, .. }, VideoFrame::Rgba(_)) => *size == picture_size,
            (Self::Yuv(textures), VideoFrame::Yuv420(_)) => textures.size == picture_size,
            _ => false,
        }
    }

    fn upload(&self, queue: &wgpu::Queue, picture: &VideoFrame) {
        match (self, picture) {
            (Self::Rgba { size, rgba }, VideoFrame::Rgba(image)) => {
                write_texture_rows(queue, &rgba.texture, image.as_raw(), *size, 4)
            }
            (Self::Yuv(textures), VideoFrame::Yuv420(yuv_picture)) => {
                let YuvTextures {
                    size,
                    luma,
                    chroma_u,
                    chroma_v,
                } = textures.as_ref();
                let chroma_size = (
                    YuvPicture::chroma_width(size.0),
                    YuvPicture::chroma_height(size.1),
                );
                write_texture_rows(queue, &luma.texture, yuv_picture.y_plane(), *size, 1);
                write_texture_rows(
                    queue,
                    &chroma_u.texture,
                    yuv_picture.u_plane(),
                    chroma_size,
                    1,
                );
                write_texture_rows(
                    queue,
                    &chroma_v.texture,
                    yuv_picture.v_plane(),
                    chroma_size,
                    1,
                );
            }
            // `fits` is always checked first, so the kinds always match here.
            _ => {}
        }
    }
}

/// What the renderer keeps for one layer position: its uniforms and textures.
pub(crate) struct LayerSlot {
    pub(crate) uniform_buffer: wgpu::Buffer,
    textures: Option<PictureTextures>,
    /// The picture the textures hold. Kept, not only its address: a picture
    /// freed and another one made in its place would look the same.
    uploaded_picture: Option<Arc<VideoFrame>>,
}

impl LayerSlot {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            uniform_buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Kadr layer uniforms"),
                size: super::pipelines::LAYER_UNIFORM_SIZE_IN_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            textures: None,
            uploaded_picture: None,
        }
    }

    /// The textures of the last uploaded picture.
    pub(crate) fn textures(&self) -> Option<&PictureTextures> {
        self.textures.as_ref()
    }

    /// Frees the picture last uploaded, which is not drawn any more.
    pub(crate) fn forget_picture(&mut self) {
        self.uploaded_picture = None;
    }

    /// Uploads `picture`, re-creating the textures only if needed. A title or a
    /// still picture is the same from one frame to the next: it is there already.
    pub(crate) fn upload_picture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        picture: &Arc<VideoFrame>,
    ) {
        if self
            .uploaded_picture
            .as_ref()
            .is_some_and(|uploaded| Arc::ptr_eq(uploaded, picture))
        {
            return;
        }
        let textures_still_fit = self
            .textures
            .as_ref()
            .is_some_and(|textures| textures.fits(picture));
        if !textures_still_fit {
            self.textures = None;
        }
        self.textures
            .get_or_insert_with(|| PictureTextures::for_picture(device, picture))
            .upload(queue, picture);
        self.uploaded_picture = Some(Arc::clone(picture));
    }
}

/// One output plane, rendered into then copied to be read on the CPU.
pub(crate) struct OutputPlane {
    pub(crate) target: TextureWithView,
    pub(crate) size: (u32, u32),
}

impl OutputPlane {
    fn new(device: &wgpu::Device, label: &str, size: (u32, u32)) -> Self {
        Self {
            target: create_texture(
                device,
                label,
                size,
                PLANE_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            ),
            size,
        }
    }
}

/// Everything sized after the canvas: the canvas itself, the copy of it that
/// blend modes read, the three output planes, and the bindings of the YUV
/// conversion passes.
pub(crate) struct OutputTargets {
    pub(crate) canvas_size: (u32, u32),
    pub(crate) canvas: TextureWithView,
    /// The canvas as it was before a layer in a blend mode other than normal
    /// (copied just before it is drawn).
    pub(crate) backdrop: TextureWithView,
    pub(crate) luma: OutputPlane,
    pub(crate) chroma_u: OutputPlane,
    pub(crate) chroma_v: OutputPlane,
    pub(crate) output_bind_group: wgpu::BindGroup,
    /// Where frames of this size are read back, when none is being read.
    pub(crate) free_read_backs: FreeReadBacks,
}

impl OutputTargets {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output_bind_group_layout: &wgpu::BindGroupLayout,
        canvas_size: (u32, u32),
        rgb_to_yuv_rows: &[[f32; 4]; 3],
    ) -> Self {
        let canvas = create_texture(
            device,
            "Kadr canvas",
            canvas_size,
            CANVAS_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let backdrop = create_texture(
            device,
            "Kadr backdrop",
            canvas_size,
            CANVAS_FORMAT,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let chroma_size = (
            YuvPicture::chroma_width(canvas_size.0),
            YuvPicture::chroma_height(canvas_size.1),
        );
        let output_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Kadr output conversion"),
            size: OUTPUT_UNIFORM_SIZE_IN_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &output_uniform_buffer,
            0,
            &floats_as_bytes(rgb_to_yuv_rows.as_flattened()),
        );
        let output_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Kadr output bindings"),
            layout: output_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: output_uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&canvas.view),
                },
            ],
        });
        Self {
            canvas_size,
            canvas,
            backdrop,
            luma: OutputPlane::new(device, "Kadr output Y", canvas_size),
            chroma_u: OutputPlane::new(device, "Kadr output U", chroma_size),
            chroma_v: OutputPlane::new(device, "Kadr output V", chroma_size),
            output_bind_group,
            free_read_backs: FreeReadBacks::default(),
        }
    }

    /// The planes, in the order they are read back.
    pub(crate) fn planes(&self) -> [&OutputPlane; 3] {
        [&self.luma, &self.chroma_u, &self.chroma_v]
    }
}

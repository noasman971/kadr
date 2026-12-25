//! Reading the frames drawn on the GPU.
//!
//! The planes of a frame are copied to buffers of its own, which the CPU reads
//! once the GPU is done. The next frame can be sent meanwhile: the GPU draws one
//! while the CPU loads the pictures of the other (decision record 0075).

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use kadr_media::{VideoFrame, YuvColorSpace, YuvPicture};

use super::device::SharedGpu;
use super::resources::{OutputPlane, OutputTargets};
use crate::renderer::RenderError;

type MappingResult = Result<(), wgpu::BufferAsyncError>;

/// The buffer one plane is read from.
struct PlaneReadBack {
    size: (u32, u32),
    /// Row length in the buffer, padded to the GPU copy alignment (256 bytes).
    padded_bytes_per_row: u32,
    buffer: wgpu::Buffer,
}

impl PlaneReadBack {
    fn new(device: &wgpu::Device, plane: &OutputPlane) -> Self {
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = plane.size.0.div_ceil(alignment) * alignment;
        Self {
            size: plane.size,
            padded_bytes_per_row,
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Kadr plane read back"),
                size: u64::from(padded_bytes_per_row) * u64::from(plane.size.1),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
        }
    }

    fn record_copy(&self, plane: &OutputPlane, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &plane.target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_bytes_per_row),
                    rows_per_image: Some(self.size.1),
                },
            },
            wgpu::Extent3d {
                width: self.size.0,
                height: self.size.1,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Asks for the buffer to be readable; `on_mapped` receives the result.
    fn request_mapping(&self, on_mapped: Sender<MappingResult>) {
        self.buffer
            .map_async(wgpu::MapMode::Read, .., move |result| {
                // Nobody waits for it when the frame was abandoned.
                let _ = on_mapped.send(result);
            });
    }

    /// Copies the readable plane out, without the row padding, then gives the
    /// buffer back to the GPU.
    fn take_rows(&self) -> Result<Vec<u8>, RenderError> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let mut packed = Vec::with_capacity(width * height);
        {
            let mapped = self
                .buffer
                .slice(..)
                .get_mapped_range()
                .map_err(reading_failure)?;
            for row in mapped
                .chunks(self.padded_bytes_per_row as usize)
                .take(height)
            {
                packed.extend_from_slice(&row[..width]);
            }
        }
        self.buffer.unmap();
        Ok(packed)
    }
}

/// The buffers the three planes of a frame are read from.
pub(super) struct FrameReadBack {
    planes: [PlaneReadBack; 3],
}

impl FrameReadBack {
    /// Records the copies of the drawn planes of `targets` into the buffers.
    pub(super) fn record_copies(
        &self,
        targets: &OutputTargets,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        for (read_back, plane) in self.planes.iter().zip(targets.planes()) {
            read_back.record_copy(plane, encoder);
        }
    }
}

/// The buffers that no frame uses, for the next ones. A frame that was never
/// read, or could not be, does not bring its buffers back: the GPU may still
/// hold them.
#[derive(Clone, Default)]
pub(crate) struct FreeReadBacks(Arc<Mutex<Vec<FrameReadBack>>>);

impl FreeReadBacks {
    /// Free buffers for a frame of `targets`, or new ones.
    pub(super) fn take(&self, device: &wgpu::Device, targets: &OutputTargets) -> FrameReadBack {
        let free = self.0.lock().unwrap_or_else(PoisonError::into_inner).pop();
        free.unwrap_or_else(|| FrameReadBack {
            planes: targets
                .planes()
                .map(|plane| PlaneReadBack::new(device, plane)),
        })
    }

    fn give_back(&self, read_back: FrameReadBack) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(read_back);
    }
}

/// A frame the GPU was asked to draw.
pub(crate) struct FrameOnTheGpu {
    gpu: Arc<SharedGpu>,
    /// The commands that draw it.
    submission: wgpu::SubmissionIndex,
    read_back: FrameReadBack,
    mapping_results: Receiver<MappingResult>,
    free_read_backs: FreeReadBacks,
}

impl FrameOnTheGpu {
    /// Sends `commands`, which draw a frame on `targets` and copy it to
    /// `read_back`.
    pub(super) fn send(
        gpu: &Arc<SharedGpu>,
        commands: wgpu::CommandBuffer,
        read_back: FrameReadBack,
        targets: &OutputTargets,
    ) -> Self {
        let submission = gpu.queue.submit([commands]);
        let (sender, mapping_results) = mpsc::channel();
        for plane in &read_back.planes {
            plane.request_mapping(sender.clone());
        }
        Self {
            gpu: Arc::clone(gpu),
            submission,
            read_back,
            mapping_results,
            free_read_backs: targets.free_read_backs.clone(),
        }
    }

    /// Waits until the frame is drawn, and reads it.
    pub(crate) fn finish(self) -> Result<VideoFrame, RenderError> {
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(self.submission),
                timeout: None,
            })
            .map_err(reading_failure)?;
        for _ in &self.read_back.planes {
            // Another renderer's thread, waiting for its own frame, may be the
            // one that reports it.
            self.mapping_results
                .recv()
                .map_err(reading_failure)?
                .map_err(reading_failure)?;
        }
        let [luma, chroma_u, chroma_v] = &self.read_back.planes;
        let picture = YuvPicture::from_planes(
            luma.size.0,
            luma.size.1,
            luma.take_rows()?,
            chroma_u.take_rows()?,
            chroma_v.take_rows()?,
            YuvColorSpace::BT709_LIMITED,
        )
        .map_err(reading_failure)?;
        self.free_read_backs.give_back(self.read_back);
        Ok(VideoFrame::Yuv420(picture))
    }
}

fn reading_failure(error: impl std::fmt::Display) -> RenderError {
    RenderError::GpuFailure {
        reason: format!("reading the frame back: {error}"),
    }
}

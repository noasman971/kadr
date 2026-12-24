//! The GPU renderer, built on `wgpu` (Vulkan, DirectX 12, Metal, OpenGL ES).
//!
//! For each frame:
//!
//! 1. every layer's picture is uploaded as is — YUV pictures as three planes, so
//!    the colour conversion happens on the GPU, in the shader;
//! 2. layers are drawn onto an RGBA canvas, each as a quad placed by the same
//!    geometry as the CPU renderer, blended with straight alpha; a layer in
//!    another blend mode reads a copy of the canvas made just before it (the
//!    pass ends, the canvas is copied, a new pass starts); the two sides of a
//!    transition are first drawn into textures of their own, then combined over
//!    the canvas (`transitions.rs`);
//! 3. two passes convert the canvas into the Y, U and V planes the encoder takes
//!    (BT.709, limited range);
//! 4. the three planes are copied back to the CPU.
//!
//! Colours use the very same coefficients as the CPU renderer
//! (`YuvColorSpace::yuv_to_rgb` / `rgb_to_yuv`), so both give the same picture
//! within rounding.

mod device;
mod pipelines;
mod resources;
mod transitions;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, mpsc};

use kadr_media::{VideoFrame, YuvColorSpace, YuvPicture};

pub use device::ADAPTER_ENVIRONMENT_VARIABLE;
use device::{SharedGpu, shared_gpu};
use resources::{
    LayerSlot, OutputPlane, OutputTargets, PictureTextures, TextureWithView,
    create_color_lut_texture, create_texture, floats_as_bytes,
};

use crate::blend_modes::shader_index;
use crate::color_adjustment::{MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER, shader_values};
use crate::color_lookup_table::{LayerColorLut, NO_LUT_SHADER_ROWS};
use crate::layers::{COVERED_EDGE_MARGIN_IN_PIXELS, CanvasDescription, LayerGeometry, VisualLayer};
use crate::renderer::{FrameRenderer, RenderError, pass_through_frame};
use crate::transition_combining::{DrawingStep, LayerTransition, drawing_steps};
use kadr_core::compositing::BlendMode;
use transitions::{PreparedTransition, TransitionDrawing};

/// Renders frames on the GPU.
///
/// The renderers alive at one time share the GPU's device and programs; the
/// textures below are this one's.
pub struct GpuRenderer {
    gpu: Arc<SharedGpu>,
    picture_sampler: wgpu::Sampler,
    /// Bound in place of the U and V planes when drawing an RGBA picture.
    placeholder_plane: TextureWithView,
    /// Bound in place of a colour LUT when the layer has none.
    placeholder_color_lut: TextureWithView,
    /// The colour LUTs uploaded, by table fingerprint: uploaded once, kept while
    /// frames use them.
    color_lut_textures: HashMap<u64, TextureWithView>,
    layer_slots: Vec<LayerSlot>,
    output_targets: Option<OutputTargets>,
    transition_drawing: TransitionDrawing,
}

/// One thing to draw over the canvas, ready.
enum PreparedStep {
    Layer(PreparedLayer),
    Transition(PreparedTransition),
}

impl PreparedStep {
    /// Whether it reads the canvas below it, from a copy made just before.
    fn reads_backdrop(&self) -> bool {
        match self {
            Self::Layer(prepared_layer) => prepared_layer.reads_backdrop,
            Self::Transition(transition) => transition.reads_backdrop,
        }
    }

    /// Whether the canvas's pass must end before it: something is copied or
    /// drawn elsewhere first.
    fn starts_a_pass(&self) -> bool {
        self.reads_backdrop() || matches!(self, Self::Transition(_))
    }
}

/// A layer ready to draw: which program, with which bindings.
struct PreparedLayer {
    is_yuv: bool,
    /// Whether the layer's blend mode reads the backdrop (any but normal).
    reads_backdrop: bool,
    bind_group: wgpu::BindGroup,
}

impl GpuRenderer {
    /// Opens the most powerful GPU and prepares the programs, or shares those of
    /// the renderers already there.
    ///
    /// # Errors
    ///
    /// Fails when no graphics adapter can be opened.
    pub fn new() -> Result<Self, RenderError> {
        let gpu = shared_gpu()?;
        let device = &gpu.device;
        let picture_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Kadr picture sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let transition_drawing = TransitionDrawing::new(device);
        let placeholder_plane = create_texture(
            device,
            "Kadr placeholder plane",
            (1, 1),
            pipelines::PLANE_FORMAT,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let placeholder_color_lut =
            create_color_lut_texture(device, &gpu.queue, [1, 1, 1], &[0.0; 4]);
        Ok(Self {
            gpu,
            picture_sampler,
            placeholder_plane,
            placeholder_color_lut,
            color_lut_textures: HashMap::new(),
            layer_slots: Vec::new(),
            output_targets: None,
            transition_drawing,
        })
    }

    /// The canvas, output planes and conversion bindings for `canvas_size`.
    fn output_targets_for(&mut self, canvas_size: (u32, u32)) -> &OutputTargets {
        let still_fits = self
            .output_targets
            .as_ref()
            .is_some_and(|targets| targets.canvas_size == canvas_size);
        if !still_fits {
            self.output_targets = None;
        }
        let (device, queue, layout) = (
            &self.gpu.device,
            &self.gpu.queue,
            &self.gpu.pipelines.output_bind_group_layout,
        );
        self.output_targets.get_or_insert_with(|| {
            OutputTargets::new(
                device,
                queue,
                layout,
                canvas_size,
                &YuvColorSpace::BT709_LIMITED.rgb_to_yuv().rows,
            )
        })
    }

    /// Uploads one layer's picture and uniforms, to be drawn in `blend_mode`
    /// (the layer's own, or normal inside a transition's side); `None` if the
    /// layer shows nothing.
    fn prepare_layer(
        &mut self,
        slot_index: usize,
        canvas: &CanvasDescription,
        layer: &VisualLayer<'_>,
        blend_mode: BlendMode,
    ) -> Option<PreparedLayer> {
        let opacity = layer.placement.clamped_opacity();
        let picture = layer.picture;
        let geometry = LayerGeometry::new(
            canvas.size,
            picture.width(),
            picture.height(),
            &layer.placement,
        )?;
        if opacity <= 0.0 {
            return None;
        }
        while self.layer_slots.len() <= slot_index {
            self.layer_slots.push(LayerSlot::new(&self.gpu.device));
        }
        let color_lut = layer.color_lut.filter(LayerColorLut::is_visible);
        if let Some(color_lut) = color_lut {
            self.upload_color_lut(color_lut);
        }
        let uniforms = layer_uniforms(canvas, &geometry, layer, (opacity, blend_mode), color_lut);
        self.layer_slots[slot_index].upload_picture(&self.gpu.device, &self.gpu.queue, picture);
        let slot = &self.layer_slots[slot_index];
        self.gpu
            .queue
            .write_buffer(&slot.uniform_buffer, 0, &floats_as_bytes(&uniforms));
        let (first, second, third, is_yuv) = match slot.textures()? {
            PictureTextures::Rgba { rgba, .. } => (
                &rgba.view,
                &self.placeholder_plane.view,
                &self.placeholder_plane.view,
                false,
            ),
            PictureTextures::Yuv(textures) => (
                &textures.luma.view,
                &textures.chroma_u.view,
                &textures.chroma_v.view,
                true,
            ),
        };
        let color_lut_view = color_lut
            .and_then(|color_lut| self.color_lut_textures.get(&color_lut.table.fingerprint()))
            .map_or(&self.placeholder_color_lut.view, |texture| &texture.view);
        let backdrop_view = &self.output_targets.as_ref()?.backdrop.view;
        let bind_group = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Kadr layer bindings"),
                layout: &self.gpu.pipelines.layer_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: slot.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.picture_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(first),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(second),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(third),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(color_lut_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(backdrop_view),
                    },
                ],
            });
        Some(PreparedLayer {
            is_yuv,
            reads_backdrop: blend_mode != BlendMode::Normal,
            bind_group,
        })
    }

    /// Uploads the LUT's table, unless a layer already did.
    fn upload_color_lut(&mut self, color_lut: LayerColorLut<'_>) {
        let table = color_lut.table;
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        self.color_lut_textures
            .entry(table.fingerprint())
            .or_insert_with(|| {
                create_color_lut_texture(
                    device,
                    queue,
                    table.texture_extent(),
                    &table.texture_texels(),
                )
            });
    }

    /// Forgets the LUTs no layer of the current frame uses.
    fn keep_only_color_luts_of(&mut self, layers: &[VisualLayer<'_>]) {
        let in_use: HashSet<u64> = layers
            .iter()
            .filter_map(|layer| layer.color_lut)
            .map(|color_lut| color_lut.table.fingerprint())
            .collect();
        self.color_lut_textures
            .retain(|fingerprint, _| in_use.contains(fingerprint));
    }

    /// Prepares everything to draw, from the bottom.
    fn prepare_steps(
        &mut self,
        canvas: &CanvasDescription,
        layers: &[VisualLayer<'_>],
        transitions: &[LayerTransition],
    ) -> Vec<PreparedStep> {
        let mut steps = Vec::new();
        let mut transition_count = 0;
        for step in drawing_steps(layers, transitions) {
            match step {
                DrawingStep::Layer(index) => {
                    let layer = &layers[index];
                    steps.extend(
                        self.prepare_layer(index, canvas, layer, layer.placement.blend_mode)
                            .map(PreparedStep::Layer),
                    );
                }
                DrawingStep::Transition(transition) => {
                    let mut prepare_side = |side_layers: std::ops::Range<usize>| {
                        side_layers
                            .filter_map(|index| {
                                self.prepare_layer(index, canvas, &layers[index], BlendMode::Normal)
                            })
                            .collect::<Vec<PreparedLayer>>()
                    };
                    let leaving_layers = prepare_side(transition.leaving_layers.clone());
                    let arriving_layers = prepare_side(transition.arriving_layers.clone());
                    let Some(targets) = self.output_targets.as_ref() else {
                        continue;
                    };
                    let prepared = self.transition_drawing.prepare(
                        &self.gpu,
                        canvas,
                        targets,
                        (transition_count, transition),
                        (leaving_layers, arriving_layers),
                    );
                    transition_count += 1;
                    steps.push(PreparedStep::Transition(prepared));
                }
            }
        }
        steps
    }

    /// Draws layers in an open pass.
    fn draw_layers(&self, pass: &mut wgpu::RenderPass<'_>, prepared_layers: &[PreparedLayer]) {
        for prepared_layer in prepared_layers {
            pass.set_pipeline(self.pipeline_of(prepared_layer));
            pass.set_bind_group(0, &prepared_layer.bind_group, &[]);
            pass.draw(0..4, 0..1);
        }
    }

    /// Records the drawing of every step and the conversion to YUV planes.
    fn record_frame(
        &self,
        canvas: &CanvasDescription,
        steps: &[PreparedStep],
        targets: &OutputTargets,
    ) -> wgpu::CommandBuffer {
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Kadr frame"),
            });
        let background = canvas.background;
        let clear_color = wgpu::Color {
            r: f64::from(background.red) / 255.0,
            g: f64::from(background.green) / 255.0,
            b: f64::from(background.blue) / 255.0,
            a: 1.0,
        };
        // A step reading the backdrop starts a new pass, after the canvas is
        // copied, and so does a transition, after its sides are drawn; the first
        // pass clears the canvas, even when it draws nothing.
        let mut pass_starts = vec![0];
        pass_starts.extend(
            steps
                .iter()
                .enumerate()
                .filter(|(_, step)| step.starts_a_pass())
                .map(|(index, _)| index),
        );
        pass_starts.push(steps.len());
        for (pass_index, bounds) in pass_starts.windows(2).enumerate() {
            let load = if pass_index == 0 {
                wgpu::LoadOp::Clear(clear_color)
            } else {
                if let Some(PreparedStep::Transition(transition)) = steps.get(bounds[0]) {
                    self.transition_drawing.record_sides(
                        self.gpu.transition_programs(),
                        &mut encoder,
                        transition,
                        |pass, side_layers| {
                            self.draw_layers(pass, side_layers);
                        },
                    );
                }
                if steps
                    .get(bounds[0])
                    .is_some_and(PreparedStep::reads_backdrop)
                {
                    copy_canvas_to_backdrop(&mut encoder, targets);
                }
                wgpu::LoadOp::Load
            };
            let mut canvas_pass =
                begin_pass(&mut encoder, "Kadr layers", &[&targets.canvas.view], load);
            for step in &steps[bounds[0]..bounds[1]] {
                match step {
                    PreparedStep::Layer(prepared_layer) => {
                        self.draw_layers(&mut canvas_pass, std::slice::from_ref(prepared_layer));
                    }
                    PreparedStep::Transition(transition) => {
                        self.gpu
                            .transition_programs()
                            .draw_combined(&mut canvas_pass, transition);
                    }
                }
            }
        }
        {
            let mut luma_pass = begin_pass(
                &mut encoder,
                "Kadr Y plane",
                &[&targets.luma.target.view],
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
            luma_pass.set_pipeline(&self.gpu.pipelines.luma_output);
            luma_pass.set_bind_group(0, &targets.output_bind_group, &[]);
            luma_pass.draw(0..3, 0..1);
        }
        {
            let chroma_views = [&targets.chroma_u.target.view, &targets.chroma_v.target.view];
            let mut chroma_pass = begin_pass(
                &mut encoder,
                "Kadr U and V planes",
                &chroma_views,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
            chroma_pass.set_pipeline(&self.gpu.pipelines.chroma_output);
            chroma_pass.set_bind_group(0, &targets.output_bind_group, &[]);
            chroma_pass.draw(0..3, 0..1);
        }
        for plane in [&targets.luma, &targets.chroma_u, &targets.chroma_v] {
            plane.record_copy_to_readback(&mut encoder);
        }
        encoder.finish()
    }

    /// Draws a frame and reads it back.
    fn draw_frame(
        &mut self,
        canvas: &CanvasDescription,
        layers: &[VisualLayer<'_>],
        transitions: &[LayerTransition],
    ) -> Result<VideoFrame, RenderError> {
        let error_scope = self
            .gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let canvas_size = (canvas.size.width_in_pixels, canvas.size.height_in_pixels);
        self.output_targets_for(canvas_size);

        self.keep_only_color_luts_of(layers);
        for unused_slot in self.layer_slots.iter_mut().skip(layers.len()) {
            unused_slot.forget_picture();
        }
        let steps = self.prepare_steps(canvas, layers, transitions);
        let targets = self
            .output_targets
            .as_ref()
            .ok_or_else(|| RenderError::GpuFailure {
                reason: "the output targets were not created".to_string(),
            })?;
        let commands = self.record_frame(canvas, &steps, targets);
        let submission = self.gpu.queue.submit([commands]);
        let [y_plane, u_plane, v_plane] =
            read_output_planes(&self.gpu.device, submission, targets)?;

        if let Some(error) = pollster::block_on(error_scope.pop()) {
            // Whatever failed may be the loading of a picture.
            self.layer_slots.clear();
            return Err(RenderError::GpuFailure {
                reason: error.to_string(),
            });
        }
        YuvPicture::from_planes(
            canvas_size.0,
            canvas_size.1,
            y_plane,
            u_plane,
            v_plane,
            YuvColorSpace::BT709_LIMITED,
        )
        .map(VideoFrame::Yuv420)
        .map_err(|error| RenderError::GpuFailure {
            reason: error.to_string(),
        })
    }

    /// The program drawing `prepared_layer`.
    fn pipeline_of(&self, prepared_layer: &PreparedLayer) -> &wgpu::RenderPipeline {
        match (prepared_layer.is_yuv, prepared_layer.reads_backdrop) {
            (false, false) => &self.gpu.pipelines.rgba_layer,
            (true, false) => &self.gpu.pipelines.yuv_layer,
            (false, true) => &self.gpu.pipelines.rgba_blended_layer,
            (true, true) => &self.gpu.pipelines.yuv_blended_layer,
        }
    }
}

/// Copies the canvas, as drawn so far, into the backdrop texture.
fn copy_canvas_to_backdrop(encoder: &mut wgpu::CommandEncoder, targets: &OutputTargets) {
    let (width, height) = targets.canvas_size;
    encoder.copy_texture_to_texture(
        targets.canvas.texture.as_image_copy(),
        targets.backdrop.texture.as_image_copy(),
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// Starts a render pass drawing into `views`.
fn begin_pass<'encoder>(
    encoder: &'encoder mut wgpu::CommandEncoder,
    label: &str,
    views: &[&wgpu::TextureView],
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'encoder> {
    let color_attachments: Vec<Option<wgpu::RenderPassColorAttachment<'_>>> = views
        .iter()
        .map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        })
        .collect();
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &color_attachments,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// The uniforms of one layer, in the order of `LayerUniforms` in `layers.wgsl`.
fn layer_uniforms(
    canvas: &CanvasDescription,
    geometry: &LayerGeometry,
    layer: &VisualLayer<'_>,
    (opacity, blend_mode): (f32, BlendMode),
    color_lut: Option<LayerColorLut<'_>>,
) -> Vec<f32> {
    let picture = layer.picture;
    let color_adjustments = layer.color_adjustments;
    let (canvas_width, canvas_height) = (
        canvas.size.width_in_pixels as f32,
        canvas.size.height_in_pixels as f32,
    );
    let mut uniforms = Vec::with_capacity(64);
    let texture_corners = geometry.texture_corners();
    for ((canvas_x, canvas_y), (texture_x, texture_y)) in
        geometry.canvas_corners().into_iter().zip(texture_corners)
    {
        // Canvas pixels to clip space: x from −1 (left) to 1, y from 1 (top) to −1.
        uniforms.extend([
            canvas_x / canvas_width * 2.0 - 1.0,
            1.0 - canvas_y / canvas_height * 2.0,
            texture_x,
            texture_y,
        ]);
    }
    let yuv_to_rgb_rows = match picture.as_ref() {
        VideoFrame::Yuv420(yuv_picture) => yuv_picture.color_space().yuv_to_rgb().rows,
        VideoFrame::Rgba(_) => [[0.0; 4]; 3],
    };
    uniforms.extend(yuv_to_rgb_rows.as_flattened());
    uniforms.extend([opacity, shader_index(blend_mode), 0.0, 0.0]);
    let adjustment_count = color_adjustments
        .len()
        .min(MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER);
    for slot in 0..MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER {
        let values = color_adjustments
            .get(slot)
            .filter(|_| slot < adjustment_count)
            .map_or([[0.0; 4]; 3], shader_values);
        uniforms.extend(values.as_flattened());
    }
    uniforms.extend([adjustment_count as f32, 0.0, 0.0, 0.0]);
    let color_lut_rows = color_lut.map_or(NO_LUT_SHADER_ROWS, |color_lut| {
        color_lut.table.shader_rows(color_lut.strength_fraction)
    });
    uniforms.extend(color_lut_rows.as_flattened());
    let mut effect_rows = layer.picture_effects.shader_rows();
    // Sharpening reads the neighbours one source pixel away.
    effect_rows[2][1] = 1.0 / picture.width().max(1) as f32;
    effect_rows[2][2] = 1.0 / picture.height().max(1) as f32;
    uniforms.extend(effect_rows.as_flattened());
    let covering_corners = layer
        .covered_by
        .and_then(|window| window.corners_around(canvas.size));
    match covering_corners {
        Some(corners) => {
            uniforms.extend(corners.iter().flat_map(|&(x, y)| [x, y]));
            uniforms.extend([1.0, COVERED_EDGE_MARGIN_IN_PIXELS, 0.0, 0.0]);
        }
        None => uniforms.extend([0.0; 12]),
    }
    uniforms
}

/// Waits until the three output planes, drawn by the commands of `submission`,
/// are readable and copies them out.
fn read_output_planes(
    device: &wgpu::Device,
    submission: wgpu::SubmissionIndex,
    targets: &OutputTargets,
) -> Result<[Vec<u8>; 3], RenderError> {
    let planes = [&targets.luma, &targets.chroma_u, &targets.chroma_v];
    let (sender, receiver) = mpsc::channel();
    for plane in planes {
        plane.request_mapping(sender.clone());
    }
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        })
        .map_err(|error| RenderError::GpuFailure {
            reason: format!("waiting for the frame: {error}"),
        })?;
    for _ in planes {
        receiver
            .recv()
            .map_err(|error| RenderError::GpuFailure {
                reason: format!("reading the frame back: {error}"),
            })?
            .map_err(|error| RenderError::GpuFailure {
                reason: format!("reading the frame back: {error}"),
            })?;
    }
    let [luma, chroma_u, chroma_v] = planes.map(OutputPlane::take_mapped_rows);
    let reading_failure = |error: wgpu::MapRangeError| RenderError::GpuFailure {
        reason: format!("reading the frame back: {error}"),
    };
    Ok([
        luma.map_err(reading_failure)?,
        chroma_u.map_err(reading_failure)?,
        chroma_v.map_err(reading_failure)?,
    ])
}

impl FrameRenderer for GpuRenderer {
    fn description(&self) -> String {
        self.gpu.adapter_description.clone()
    }

    fn render_frame_with_transitions(
        &mut self,
        canvas: &CanvasDescription,
        layers: &[VisualLayer<'_>],
        transitions: &[LayerTransition],
    ) -> Result<VideoFrame, RenderError> {
        if let Some(frame) = pass_through_frame(canvas, layers, transitions) {
            return Ok(frame);
        }
        if self.gpu.is_lost() {
            *self = Self::new()?;
        }
        self.draw_frame(canvas, layers, transitions)
            .or_else(|error| {
                // The device was lost, by this frame or by another renderer sharing it:
                // drawn again on a new one.
                if !self.gpu.is_lost() {
                    // What failed may be the upload of a picture: the next
                    // frame uploads its pictures again.
                    self.layer_slots.clear();
                    return Err(error);
                }
                *self = Self::new()?;
                self.draw_frame(canvas, layers, transitions)
            })
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};
    use kadr_core::color::Color;
    use kadr_core::media_asset::PictureSize;

    use super::*;
    use crate::layers::LayerPlacement;
    use crate::picture_effects::PictureEffects;

    /// The only test of this program that opens a GPU, on purpose: several at
    /// once crash the software adapters (see `tests/gpu_matches_cpu.rs`), which
    /// are spared the threads and the loss for the same reason.
    #[test]
    fn renderers_share_a_device_until_the_last_one_goes() {
        let Ok(mut first) = GpuRenderer::new() else {
            assert!(
                std::env::var("KADR_REQUIRE_GPU").is_err(),
                "a GPU is required"
            );
            return;
        };
        let mut second = GpuRenderer::new().unwrap();
        if !first.gpu.can_be_shared() {
            assert!(!Arc::ptr_eq(&first.gpu, &second.gpu));
            return;
        }
        assert!(Arc::ptr_eq(&first.gpu, &second.gpu));
        let [found, expected] = [
            device::find_adapter(),
            device::most_powerful_adapter_of(wgpu::Backends::all()),
        ]
        .map(|adapter| adapter.unwrap().get_info());
        assert_eq!(found, expected, "the quick search finds the same adapter");

        let pictures = [
            picture_drawn_by(&mut first, 40),
            picture_drawn_by(&mut second, 200),
        ];
        assert!(pictures[0] != pictures[1]);
        if !device::software_adapter_requested() {
            check_that_two_threads_can_draw(&mut first, &mut second, &pictures);
            check_that_a_lost_device_is_replaced(&mut first, &mut second, &pictures);
        }

        let shared = Arc::downgrade(&first.gpu);
        drop(first);
        assert!(shared.upgrade().is_some());
        drop(second);
        assert!(shared.upgrade().is_none(), "nothing keeps the device open");
    }

    /// Each renderer gets its own picture, never the other's.
    fn check_that_two_threads_can_draw(
        first: &mut GpuRenderer,
        second: &mut GpuRenderer,
        pictures: &[VideoFrame; 2],
    ) {
        std::thread::scope(|scope| {
            for (renderer, brightness, expected) in
                [(first, 40, &pictures[0]), (second, 200, &pictures[1])]
            {
                scope.spawn(move || {
                    for _ in 0..20 {
                        assert!(picture_drawn_by(renderer, brightness) == *expected);
                    }
                });
            }
        });
    }

    /// The renderers that used the device open one together at their next frame.
    fn check_that_a_lost_device_is_replaced(
        first: &mut GpuRenderer,
        second: &mut GpuRenderer,
        pictures: &[VideoFrame; 2],
    ) {
        let lost = Arc::downgrade(&first.gpu);
        first.gpu.device.destroy();
        let _ = first.gpu.device.poll(wgpu::PollType::Poll);
        assert!(picture_drawn_by(first, 40) == pictures[0]);
        assert!(picture_drawn_by(second, 200) == pictures[1]);
        assert!(Arc::ptr_eq(&first.gpu, &second.gpu));
        assert!(lost.upgrade().is_none(), "the lost device is closed");
    }

    fn picture_drawn_by(renderer: &mut GpuRenderer, brightness: u8) -> VideoFrame {
        let picture = Arc::new(VideoFrame::Rgba(RgbaImage::from_fn(32, 32, |x, _| {
            Rgba([brightness, (x * 4) as u8, 90, 255])
        })));
        let canvas = CanvasDescription {
            size: PictureSize {
                width_in_pixels: 64,
                height_in_pixels: 64,
            },
            background: Color::BLACK,
        };
        let layer = VisualLayer {
            picture: &picture,
            placement: LayerPlacement::FITTED,
            color_adjustments: &[],
            color_lut: None,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
        };
        renderer.render_frame(&canvas, &[layer]).unwrap()
    }
}

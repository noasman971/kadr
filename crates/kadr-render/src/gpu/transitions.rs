//! Transitions that combine two pictures, on the GPU (decision record 0154).
//!
//! Each side of the cut is drawn into its own transparent texture of the
//! canvas's size; for the styles that blur or shrink pictures, its reduced
//! copies are then made, level by level; `transitions.wgsl` combines the two
//! over the canvas.
//!
//! The textures are shared by every transition of a frame: the commands draw
//! and combine one transition after the other. Each has its own uniforms.

use super::pipelines::{
    CANVAS_FORMAT, create_pipeline, sampler_entry, texture_entry, uniform_entry,
};
use super::resources::{OutputTargets, floats_as_bytes};
use super::{PreparedLayer, begin_pass};
use crate::blend_modes::shader_index;
use crate::layers::CanvasDescription;
use crate::transition_combining::{CombineSettings, LayerTransition, side_level_count};
use kadr_core::compositing::BlendMode;

/// Size of the uniforms: 2 rows of 4 floats.
const COMBINE_UNIFORM_SIZE_IN_BYTES: u64 = 2 * 16;

/// A transition ready to draw.
pub(crate) struct PreparedTransition {
    leaving_layers: Vec<PreparedLayer>,
    arriving_layers: Vec<PreparedLayer>,
    reads_reduced_sides: bool,
    /// Whether its blend mode reads the canvas below.
    pub(crate) reads_backdrop: bool,
    bind_group: wgpu::BindGroup,
}

/// One side's texture: its levels, and the bindings that make each level after
/// the first from the one before.
struct SideTexture {
    whole_view: wgpu::TextureView,
    level_views: Vec<wgpu::TextureView>,
    reduction_bind_groups: Vec<wgpu::BindGroup>,
}

/// The textures of the two sides, for one canvas size.
struct SideTextures {
    canvas_size: (u32, u32),
    leaving: SideTexture,
    arriving: SideTexture,
}

/// The programs and textures of transitions, made the first time one is drawn.
pub(crate) struct TransitionDrawing {
    side_sampler: wgpu::Sampler,
    programs: Option<TransitionPrograms>,
    side_textures: Option<SideTextures>,
    /// One uniform buffer per transition of a frame.
    uniform_buffers: Vec<wgpu::Buffer>,
}

struct TransitionPrograms {
    combine_layout: wgpu::BindGroupLayout,
    combined: wgpu::RenderPipeline,
    /// The same, for blend modes other than normal: it writes the finished
    /// pixel.
    combined_blended: wgpu::RenderPipeline,
    reduction_layout: wgpu::BindGroupLayout,
    reduction: wgpu::RenderPipeline,
}

impl TransitionPrograms {
    fn create(device: &wgpu::Device) -> Self {
        let combine_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kadr transitions"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("blend_modes.wgsl"),
                    include_str!("transitions.wgsl")
                )
                .into(),
            ),
        });
        let reduction_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kadr reduced sides"),
            source: wgpu::ShaderSource::Wgsl(include_str!("reduced_sides.wgsl").into()),
        });
        let layout_of = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            });
            let pipeline = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&bindings)],
                immediate_size: 0,
            });
            (bindings, pipeline)
        };
        let (combine_layout, combine_pipeline_layout) = layout_of(
            "Kadr transition bindings",
            &[
                uniform_entry(0),
                sampler_entry(1),
                texture_entry(2, true),
                texture_entry(3, true),
                texture_entry(4, false),
            ],
        );
        let (reduction_layout, reduction_pipeline_layout) = layout_of(
            "Kadr reduced side bindings",
            &[sampler_entry(0), texture_entry(1, true)],
        );
        let target_with = |blend| {
            [Some(wgpu::ColorTargetState {
                format: CANVAS_FORMAT,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })]
        };
        let triangles = wgpu::PrimitiveTopology::TriangleList;
        let combined = create_pipeline(
            device,
            "Kadr transition",
            &combine_pipeline_layout,
            &combine_module,
            ("whole_canvas_vertex", "combined_fragment"),
            triangles,
            &target_with(Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)),
        );
        let combined_blended = create_pipeline(
            device,
            "Kadr transition in a blend mode",
            &combine_pipeline_layout,
            &combine_module,
            ("whole_canvas_vertex", "combined_blended_fragment"),
            triangles,
            &target_with(None),
        );
        let reduction = create_pipeline(
            device,
            "Kadr reduced side",
            &reduction_pipeline_layout,
            &reduction_module,
            ("whole_level_vertex", "reduced_fragment"),
            triangles,
            &target_with(None),
        );
        Self {
            combine_layout,
            combined,
            combined_blended,
            reduction_layout,
            reduction,
        }
    }
}

impl SideTexture {
    fn new(
        device: &wgpu::Device,
        label: &str,
        canvas: &CanvasDescription,
        programs: &TransitionPrograms,
        side_sampler: &wgpu::Sampler,
    ) -> Self {
        let level_count = side_level_count(canvas);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: canvas.size.width_in_pixels.max(1),
                height: canvas.size.height_in_pixels.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: level_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CANVAS_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let level_views: Vec<wgpu::TextureView> = (0..level_count)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some(label),
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let larger_levels = level_views.iter().take(level_views.len().saturating_sub(1));
        let reduction_bind_groups = larger_levels
            .map(|larger_level| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Kadr reduced side bindings"),
                    layout: &programs.reduction_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Sampler(side_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(larger_level),
                        },
                    ],
                })
            })
            .collect();
        Self {
            whole_view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            level_views,
            reduction_bind_groups,
        }
    }
}

impl TransitionDrawing {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            side_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Kadr transition sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            programs: None,
            side_textures: None,
            uniform_buffers: Vec::new(),
        }
    }

    /// Prepares the transition of this index in the frame, with the layers of
    /// its two sides.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        canvas: &CanvasDescription,
        targets: &OutputTargets,
        (index, transition): (usize, &LayerTransition),
        (leaving_layers, arriving_layers): (Vec<PreparedLayer>, Vec<PreparedLayer>),
    ) -> PreparedTransition {
        let programs = self
            .programs
            .get_or_insert_with(|| TransitionPrograms::create(device));
        if self
            .side_textures
            .as_ref()
            .is_some_and(|textures| textures.canvas_size != targets.canvas_size)
        {
            self.side_textures = None;
        }
        let side_sampler = &self.side_sampler;
        let side_textures = self.side_textures.get_or_insert_with(|| {
            let side = |label| SideTexture::new(device, label, canvas, programs, side_sampler);
            SideTextures {
                canvas_size: targets.canvas_size,
                leaving: side("Kadr leaving side"),
                arriving: side("Kadr arriving side"),
            }
        });
        while self.uniform_buffers.len() <= index {
            self.uniform_buffers
                .push(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Kadr transition uniforms"),
                    size: COMBINE_UNIFORM_SIZE_IN_BYTES,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
        }
        let uniform_buffer = &self.uniform_buffers[index];
        let settings = transition.moment.settings(canvas.size);
        queue.write_buffer(
            uniform_buffer,
            0,
            &floats_as_bytes(&combine_uniforms(&settings, transition.blend_mode)),
        );
        let texture_binding = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Kadr transition bindings"),
            layout: &programs.combine_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(side_sampler),
                },
                texture_binding(2, &side_textures.leaving.whole_view),
                texture_binding(3, &side_textures.arriving.whole_view),
                texture_binding(4, &targets.backdrop.view),
            ],
        });
        PreparedTransition {
            leaving_layers,
            arriving_layers,
            reads_reduced_sides: settings.reads_reduced_sides,
            reads_backdrop: transition.blend_mode != BlendMode::Normal,
            bind_group,
        }
    }

    /// Draws the two sides, and their reduced copies when the style reads them.
    /// `draw_layers` draws a side's layers in an open pass.
    pub(crate) fn record_sides(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        transition: &PreparedTransition,
        draw_layers: impl Fn(&mut wgpu::RenderPass<'_>, &[PreparedLayer]),
    ) {
        let (Some(programs), Some(textures)) = (&self.programs, &self.side_textures) else {
            return;
        };
        for (side, side_layers) in [
            (&textures.leaving, &transition.leaving_layers),
            (&textures.arriving, &transition.arriving_layers),
        ] {
            let Some((side_view, reduced_views)) = side.level_views.split_first() else {
                continue;
            };
            {
                let mut pass = begin_pass(
                    encoder,
                    "Kadr transition side",
                    &[side_view],
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );
                draw_layers(&mut pass, side_layers);
            }
            if !transition.reads_reduced_sides {
                continue;
            }
            for (reduced_view, bind_group) in reduced_views.iter().zip(&side.reduction_bind_groups)
            {
                let mut pass = begin_pass(
                    encoder,
                    "Kadr reduced side",
                    &[reduced_view],
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );
                pass.set_pipeline(&programs.reduction);
                pass.set_bind_group(0, bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
    }

    /// Combines the two sides over the canvas, in its open pass.
    pub(crate) fn draw_combined(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        transition: &PreparedTransition,
    ) {
        let Some(programs) = &self.programs else {
            return;
        };
        pass.set_pipeline(if transition.reads_backdrop {
            &programs.combined_blended
        } else {
            &programs.combined
        });
        pass.set_bind_group(0, &transition.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// The uniforms, in the order of `CombineSettings` in `transitions.wgsl`.
fn combine_uniforms(settings: &CombineSettings, blend_mode: BlendMode) -> [f32; 8] {
    let (width, height) = settings.canvas_size;
    [
        settings.shader_index as f32,
        settings.progress,
        settings.step.0,
        settings.step.1,
        width,
        height,
        width.min(height),
        shader_index(blend_mode),
    ]
}

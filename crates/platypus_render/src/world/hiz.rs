// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Occlusion culling's depth pyramid (Hi-Z, `M11-GPU-07`). After a frame's world pass, the depth
//! of the views that ask for occlusion culling (`WorldView::occlusion_culling`) is made into a
//! pyramid: level 0 is half the target's size and each texel of every level is the farthest
//! depth under it. The next frame's GPU cull (`gpu_cull.wgsl`) projects each entry's box with that
//! frame's camera, picks the level where the box covers a texel or two, and drops the entry when
//! all of its box is behind the farthest depth there: something drawn last frame hides it.
//!
//! It is last frame's picture, so an entry that something stopped hiding shows a frame late; a
//! view whose camera moved, changed size or isn't the same camera skips the test that frame.

use bytemuck::{Pod, Zeroable};
use platypus_core::glam::Mat4;
use web_ui_render::Gpu;

/// The uniform of one level, at a 256-byte stride (dynamic offsets).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    size: [u32; 2],
    samples: u32,
    pad: u32,
}

const STRIDE: u64 = 256;
const MAX_LEVELS: u64 = 16;

/// What a pyramid was made from, per view: its camera key, its viewport (0 to 1 of the target)
/// and its view-projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Source {
    pub key: u32,
    pub viewport: [f32; 4],
    pub view_proj: Mat4,
}

struct Pyramid {
    _texture: wgpu::Texture,
    /// Every level, for the cull pass's loads.
    all: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
    sizes: Vec<(u32, u32)>,
    /// The target it is for.
    target: (u32, u32),
}

pub(super) struct HiZ {
    init_single: wgpu::ComputePipeline,
    init_multi: wgpu::ComputePipeline,
    down: wgpu::ComputePipeline,
    layout_single: wgpu::BindGroupLayout,
    layout_multi: wgpu::BindGroupLayout,
    layout_down: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    pyramid: Option<Pyramid>,
    /// A 1x1 level for frames without a pyramid (the cull pass always binds one).
    empty: wgpu::TextureView,
    /// The views last frame's pyramid was made from, by place (`None`: no occlusion culling).
    sources: Vec<Option<Source>>,
}

fn layout(gpu: &Gpu, label: &str, input: wgpu::BindingType) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    };
    gpu.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: None,
                    },
                ),
                entry(1, input),
                entry(
                    2,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
            ],
        })
}

fn r32(gpu: &Gpu, label: &str, size: (u32, u32), levels: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

impl HiZ {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let depth = |multisampled| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        };
        let layout_single = layout(gpu, "hi-z init", depth(false));
        let layout_multi = layout(gpu, "hi-z init (msaa)", depth(true));
        let layout_down = layout(
            gpu,
            "hi-z down",
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
        );
        let source = include_str!("hiz.wgsl");
        let pipeline = |label: &str, code: String, l: &wgpu::BindGroupLayout, entry: &str| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(code.into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &[Some(l)],
                        immediate_size: 0,
                    }),
                ),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: super::pipeline_cache::for_device(&gpu.device).as_ref(),
            })
        };
        let init_single = pipeline(
            "hi-z init",
            source
                .replace("DEPTH_TYPE", "texture_depth_2d")
                .replace("LOAD", "textureLoad(depth, p, 0)"),
            &layout_single,
            "init",
        );
        let init_multi = pipeline(
            "hi-z init (msaa)",
            source
                .replace("DEPTH_TYPE", "texture_depth_multisampled_2d")
                .replace("LOAD", "textureLoad(depth, p, i32(s))"),
            &layout_multi,
            "init",
        );
        let down = pipeline(
            "hi-z down",
            include_str!("hiz_down.wgsl").to_string(),
            &layout_down,
            "down",
        );
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hi-z params"),
            size: STRIDE * MAX_LEVELS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let empty = r32(gpu, "hi-z empty", (1, 1), 1).create_view(&Default::default());
        Self {
            init_single,
            init_multi,
            down,
            layout_single,
            layout_multi,
            layout_down,
            params,
            pyramid: None,
            empty,
            sources: Vec::new(),
        }
    }

    /// The pyramid's levels for the cull pass (a 1x1 of nothing without one: every box is in
    /// front of depth 0, so nothing is dropped).
    pub fn view(&self) -> &wgpu::TextureView {
        self.pyramid.as_ref().map_or(&self.empty, |p| &p.all)
    }

    /// The source of view `index` when last frame's pyramid can cull for `now` (the same camera
    /// and viewport, the target the same size).
    pub fn source_for(&self, index: usize, now: &Source, target: (u32, u32)) -> Option<Source> {
        let p = self.pyramid.as_ref()?;
        let s = (*self.sources.get(index)?)?;
        (p.target == target && s.key == now.key && s.viewport == now.viewport).then_some(s)
    }

    /// Makes the pyramid from the world pass's `depth` (`samples` per pixel) of a target `size`
    /// big, remembering which views it is for.
    pub fn build(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        samples: u32,
        size: (u32, u32),
        sources: Vec<Option<Source>>,
    ) {
        let base = (size.0.div_ceil(2).max(1), size.1.div_ceil(2).max(1));
        if self.pyramid.as_ref().is_none_or(|p| p.target != size) {
            let levels = (32 - base.0.max(base.1).leading_zeros()).min(MAX_LEVELS as u32);
            let texture = r32(gpu, "hi-z", base, levels);
            let level_views = (0..levels)
                .map(|l| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: l,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();
            let sizes = (0..levels)
                .map(|l| ((base.0 >> l).max(1), (base.1 >> l).max(1)))
                .collect();
            self.pyramid = Some(Pyramid {
                all: texture.create_view(&Default::default()),
                _texture: texture,
                levels: level_views,
                sizes,
                target: size,
            });
        }
        let Some(p) = &self.pyramid else {
            return;
        };
        for (l, &(w, h)) in p.sizes.iter().enumerate() {
            let params = Params {
                size: [w, h],
                samples: if l == 0 { samples } else { 1 },
                pad: 0,
            };
            gpu.queue
                .write_buffer(&self.params, l as u64 * STRIDE, bytemuck::bytes_of(&params));
        }
        let uniform = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.params,
            offset: 0,
            size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
        });
        let group =
            |layout: &wgpu::BindGroupLayout, input: &wgpu::TextureView, out: &wgpu::TextureView| {
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("hi-z"),
                    layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform.clone(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(input),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(out),
                        },
                    ],
                })
            };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("hi-z"),
            timestamp_writes: None,
        });
        let (init, init_layout) = if samples > 1 {
            (&self.init_multi, &self.layout_multi)
        } else {
            (&self.init_single, &self.layout_single)
        };
        pass.set_pipeline(init);
        pass.set_bind_group(0, &group(init_layout, depth, &p.levels[0]), &[0]);
        pass.dispatch_workgroups(base.0.div_ceil(8), base.1.div_ceil(8), 1);
        pass.set_pipeline(&self.down);
        for l in 1..p.levels.len() {
            let (w, h) = p.sizes[l];
            let g = group(&self.layout_down, &p.levels[l - 1], &p.levels[l]);
            pass.set_bind_group(0, &g, &[(l as u64 * STRIDE) as u32]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        drop(pass);
        self.sources = sources;
    }
}

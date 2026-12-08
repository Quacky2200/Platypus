// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The scene behind see-through surfaces (`M11-WAT-02`): when a see-through material's custom
//! shader names one of its textures `scene` (`builtin:water` does), the world pass stops after the
//! opaque things, and this pass copies what is drawn so far into a texture of its own: the colour
//! (rgb, HDR) and each pixel's distance from its view's camera (a, metres; 0 where nothing was
//! drawn). The see-through things then draw in a second pass, their shaders reading it through
//! that texture: water refracts the scene behind it, colours it by how deep it is, and foams where
//! it is shallow. Without such a material the world pass is one pass, as before.

use bytemuck::{Pod, Zeroable};
use platypus_core::glam::{Mat4, Vec3};

use crate::Gpu;

/// The grab's format: HDR colour and a distance in metres.
pub(crate) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const SHADER: &str = r#"
struct View {
    inv_view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    // The view's rectangle on the target, in pixels.
    viewport: vec4<f32>,
};
@group(0) @binding(0) var color: texture_2d<f32>;
@group(0) @binding(1) var<uniform> view: View;
#ifdef MSAA
@group(0) @binding(2) var depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(2) var depth: texture_depth_2d;
#endif

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let c = textureLoad(color, p, 0);
    let d = textureLoad(depth, p, 0);
    if (d >= 1.0) {
        // Nothing drawn: the sky, as far as can be.
        return vec4<f32>(c.rgb, 0.0);
    }
    let uv = (pos.xy - view.viewport.xy) / view.viewport.zw;
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let w = view.inv_view_proj * ndc;
    return vec4<f32>(c.rgb, length(w.xyz / w.w - view.camera.xyz));
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuView {
    inv_view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    viewport: [f32; 4],
}

/// Uniform offsets: views are this far apart in the buffer.
const STRIDE: u64 = 256;

/// The grab's pipelines (one per depth kind), its texture and a view's worth of uniforms.
pub(crate) struct SceneGrab {
    layouts: [wgpu::BindGroupLayout; 2],
    pipelines: [wgpu::RenderPipeline; 2],
    target: Option<((u32, u32), wgpu::TextureView)>,
    /// A 1 x 1 grab of nothing (distance 0), bound where no grab was made this frame.
    pub empty: wgpu::TextureView,
    views: wgpu::Buffer,
}

/// What one grab reads and writes: the grab texture, the picture drawn so far (resolved) and its
/// depth (multisampled when `samples` > 1), and the views.
#[derive(Clone, Copy)]
pub(crate) struct GrabFrame<'a> {
    pub into: &'a wgpu::TextureView,
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub samples: u32,
    pub views: &'a [GrabView],
}

/// What the grab needs of a view.
pub(crate) struct GrabView {
    pub view_proj: Mat4,
    pub camera: Vec3,
    pub viewport: [u32; 4],
}

impl SceneGrab {
    pub fn new(gpu: &Gpu) -> SceneGrab {
        let device = &gpu.device;
        let make = |msaa: bool| {
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("scene grab"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<GpuView>() as u64
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: msaa,
                        },
                        count: None,
                    },
                ],
            });
            let source = if msaa {
                SHADER.replace("#ifdef MSAA\n", "").replace(
                    "#else\n@group(0) @binding(2) var depth: texture_depth_2d;\n#endif\n",
                    "",
                )
            } else {
                SHADER
                    .replace(
                        "#ifdef MSAA\n@group(0) @binding(2) var depth: texture_depth_multisampled_2d;\n#else\n",
                        "",
                    )
                    .replace("#endif\n", "")
            };
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("scene grab"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("scene grab"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("scene grab"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: super::pipeline_cache::for_device(&gpu.device).as_ref(),
            });
            (layout, pipeline)
        };
        let (plain_layout, plain) = make(false);
        let (msaa_layout, msaa) = make(true);
        let empty = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("no scene grab"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let views = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene grab views"),
            size: STRIDE * 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        SceneGrab {
            layouts: [plain_layout, msaa_layout],
            pipelines: [plain, msaa],
            target: None,
            empty,
            views,
        }
    }

    /// The grab texture at `size` (made again when the size changes).
    pub fn target(&mut self, gpu: &Gpu, size: (u32, u32)) -> wgpu::TextureView {
        if let Some((s, view)) = &self.target
            && *s == size
        {
            return view.clone();
        }
        let view = gpu
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("scene grab"),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        self.target = Some((size, view.clone()));
        view
    }

    /// Copies the picture drawn so far into the grab texture, view by view (at most 16).
    pub fn encode(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, frame: &GrabFrame<'_>) {
        let GrabFrame {
            into,
            color,
            depth,
            samples,
            views,
        } = *frame;
        for (i, v) in views.iter().take(16).enumerate() {
            let data = GpuView {
                inv_view_proj: v.view_proj.inverse().to_cols_array_2d(),
                camera: [v.camera.x, v.camera.y, v.camera.z, 1.0],
                viewport: v.viewport.map(|x| x as f32),
            };
            gpu.queue
                .write_buffer(&self.views, STRIDE * i as u64, bytemuck::bytes_of(&data));
        }
        let k = usize::from(samples > 1);
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene grab"),
            layout: &self.layouts[k],
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.views,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<GpuView>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene grab"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: into,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipelines[k]);
        for (i, v) in views.iter().take(16).enumerate() {
            let [x, y, w, h] = v.viewport;
            if w == 0 || h == 0 {
                continue;
            }
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(0, &group, &[(STRIDE * i as u64) as u32]);
            pass.draw(0..3, 0..1);
        }
    }
}

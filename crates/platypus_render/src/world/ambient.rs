// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Ambient occlusion that darkens only the ambient light (`M11-AO-02`): with the built-in
//! `ambientOcclusion` effect's `ambientOnly` on (the default), the world pass draws the depth
//! first (the depth pre-pass, as its own pass), this works out how open each point is at half the
//! target's resolution, and the mesh shader multiplies its ambient light and reflections by it
//! (binding 10 of group 0), leaving the direct light alone: a sunlit wall's foot stays sunlit.
//!
//! Two passes per view: twelve samples in a disc `radius` metres wide around each point (its
//! world position from the depth, its normal from the neighbours'), each counting by how far
//! above the surface it lies and fading with distance (as the screen effect does); then a
//! depth-aware 5 x 5 blur. Views without it read white.

use bytemuck::{Pod, Zeroable};
use platypus_core::glam::{Mat4, Vec3};

use crate::Gpu;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

const SHADER: &str = r#"
struct View {
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    // xyz: the camera; w: unused.
    camera: vec4<f32>,
    // xyz: the camera's right (world, unit).
    right: vec4<f32>,
    // The view's rectangle on the full-resolution target, in pixels.
    viewport: vec4<f32>,
    // radius (metres), intensity, bias, power.
    params: vec4<f32>,
    // The full target's size in pixels.
    size: vec4<f32>,
};
@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(2) var raw: texture_2d<f32>;
DEPTH_BINDING

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn depth_at(px: vec2<f32>) -> f32 {
    let p = clamp(vec2<i32>(px), vec2<i32>(0), vec2<i32>(view.size.xy) - 1);
    return textureLoad(depth, p, 0);
}

// The world point under full-resolution pixel `px` (w 0: nothing there).
fn world_at(px: vec2<f32>) -> vec4<f32> {
    let d = depth_at(px);
    if (d >= 1.0) {
        return vec4<f32>(0.0);
    }
    let uv = (px - view.viewport.xy) / view.viewport.zw;
    let w = view.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    return vec4<f32>(w.xyz / w.w, 1.0);
}

fn hash21(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(12.9898, 78.233))) * 43758.5453);
}

@fragment
fn fs_ao(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let full = floor(pos.xy) * 2.0 + vec2<f32>(1.0);
    let c = world_at(full);
    if (c.w < 0.5) {
        return vec4<f32>(1.0);
    }
    let p = c.xyz;
    let eye = view.camera.xyz;
    // The normal from the neighbours on the nearer side of each axis, facing the camera.
    let r0 = world_at(full + vec2<f32>(2.0, 0.0));
    let l0 = world_at(full - vec2<f32>(2.0, 0.0));
    let u0 = world_at(full - vec2<f32>(0.0, 2.0));
    let d0 = world_at(full + vec2<f32>(0.0, 2.0));
    let dx = select(r0.xyz - p, p - l0.xyz, l0.w > 0.5 && (r0.w < 0.5 || abs(distance(l0.xyz, eye) - distance(p, eye)) < abs(distance(r0.xyz, eye) - distance(p, eye))));
    let dy = select(u0.xyz - p, p - d0.xyz, d0.w > 0.5 && (u0.w < 0.5 || abs(distance(d0.xyz, eye) - distance(p, eye)) < abs(distance(u0.xyz, eye) - distance(p, eye))));
    var n = normalize(cross(dx, dy));
    if (dot(n, eye - p) < 0.0) {
        n = -n;
    }
    let r = max(view.params.x, 0.01);
    // The disc's radius in pixels: `r` metres across the view at this point's distance.
    let a0 = view.view_proj * vec4<f32>(p, 1.0);
    let a1 = view.view_proj * vec4<f32>(p + view.right.xyz * r, 1.0);
    let disc = max(abs(a1.x / a1.w - a0.x / a0.w) * 0.5 * view.viewport.z, 2.0);
    let turn = hash21(floor(pos.xy)) * 6.2831853;
    var hidden = 0.0;
    for (var i = 0; i < 12; i++) {
        let t = (f32(i) + 0.5) / 12.0;
        let a = turn + f32(i) * 2.3999632;
        let s = world_at(full + vec2<f32>(cos(a), sin(a)) * t * disc);
        if (s.w < 0.5) {
            continue;
        }
        let v = s.xyz - p;
        let vv = dot(v, v);
        let near = clamp(1.0 - vv / (r * r), 0.0, 1.0);
        hidden += max(dot(v * inverseSqrt(vv + 1e-8), n) - view.params.z, 0.0) * near;
    }
    let open = clamp(1.0 - view.params.y * hidden / 12.0 * 2.0, 0.0, 1.0);
    return vec4<f32>(pow(open, max(view.params.w, 0.01)));
}

// The raw openness blurred over 5 x 5 half-resolution pixels, weighted down across depth edges.
@fragment
fn fs_blur(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let h = vec2<i32>(pos.xy);
    let dims = vec2<i32>(textureDimensions(raw));
    let d0 = distance(world_at(floor(pos.xy) * 2.0 + vec2<f32>(1.0)).xyz, view.camera.xyz);
    var sum = 0.0;
    var total = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let q = clamp(h + vec2<i32>(x, y), vec2<i32>(0), dims - 1);
            let wq = world_at(vec2<f32>(q) * 2.0 + vec2<f32>(1.0));
            let d = distance(wq.xyz, view.camera.xyz);
            let w = exp(-f32(x * x + y * y) / 6.0) * exp(-abs(d - d0) / (0.02 * d0 + 0.05));
            sum += textureLoad(raw, q, 0).r * w;
            total += w;
        }
    }
    return vec4<f32>(sum / max(total, 1e-6));
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuView {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    right: [f32; 4],
    viewport: [f32; 4],
    params: [f32; 4],
    size: [f32; 4],
}

const STRIDE: u64 = 256;
const MAX_VIEWS: usize = 16;

/// What the occlusion needs of a view: its matrices, camera and right, rectangle (full-resolution
/// pixels) and the effect's radius, intensity, bias and power (none: it has none).
pub(crate) struct AmbientView {
    pub view_proj: Mat4,
    pub camera: Vec3,
    pub viewport: [u32; 4],
    pub params: Option<[f32; 4]>,
}

/// The two passes' pipelines per depth kind, the half-resolution targets and the views' uniforms.
pub(crate) struct Ambient {
    layouts: [wgpu::BindGroupLayout; 2],
    ao: [wgpu::RenderPipeline; 2],
    blur: [wgpu::RenderPipeline; 2],
    targets: Option<((u32, u32), wgpu::TextureView, wgpu::TextureView)>,
    views: wgpu::Buffer,
}

impl Ambient {
    pub fn new(gpu: &Gpu) -> Ambient {
        let device = &gpu.device;
        let make = |msaa: bool| {
            let depth = if msaa {
                "@group(0) @binding(1) var depth: texture_depth_multisampled_2d;"
            } else {
                "@group(0) @binding(1) var depth: texture_depth_2d;"
            };
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("ambient occlusion"),
                source: wgpu::ShaderSource::Wgsl(SHADER.replace("DEPTH_BINDING", depth).into()),
            });
            let texture = |binding: u32, sample_type, multisampled| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled,
                },
                count: None,
            };
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ambient occlusion"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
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
                    texture(1, wgpu::TextureSampleType::Depth, msaa),
                    texture(
                        2,
                        wgpu::TextureSampleType::Float { filterable: false },
                        false,
                    ),
                ],
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ambient occlusion"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = |entry: &str| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("ambient occlusion"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(entry),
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
                })
            };
            (layout, pipeline("fs_ao"), pipeline("fs_blur"))
        };
        let (plain_layout, plain_ao, plain_blur) = make(false);
        let (msaa_layout, msaa_ao, msaa_blur) = make(true);
        let views = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ambient occlusion views"),
            size: STRIDE * MAX_VIEWS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ambient {
            layouts: [plain_layout, msaa_layout],
            ao: [plain_ao, msaa_ao],
            blur: [plain_blur, msaa_blur],
            targets: None,
            views,
        }
    }

    /// The finished occlusion's texture for a target of `size` (half its resolution), made again
    /// when the size changes.
    pub fn target(&mut self, gpu: &Gpu, size: (u32, u32)) -> wgpu::TextureView {
        let half = (size.0.div_ceil(2).max(1), size.1.div_ceil(2).max(1));
        if let Some((s, _, out)) = &self.targets
            && *s == half
        {
            return out.clone();
        }
        let make = || {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("ambient occlusion"),
                    size: wgpu::Extent3d {
                        width: half.0,
                        height: half.1,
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
                .create_view(&Default::default())
        };
        let (raw, out) = (make(), make());
        self.targets = Some((half, raw, out.clone()));
        out
    }

    /// Works out the views' occlusion from `depth` (multisampled when `samples` > 1) into the
    /// target; views without it are white.
    pub fn encode(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        samples: u32,
        size: (u32, u32),
        views: &[AmbientView],
    ) {
        let Some((half, raw, out)) = &self.targets else {
            return;
        };
        for (i, v) in views.iter().take(MAX_VIEWS).enumerate() {
            let inv = v.view_proj.inverse();
            // The camera's right: two points across the middle of the view, back through the
            // projection (with its divide).
            let right = (inv.project_point3(Vec3::new(1.0, 0.0, 0.5))
                - inv.project_point3(Vec3::new(0.0, 0.0, 0.5)))
            .normalize_or(Vec3::X);
            let data = GpuView {
                inv_view_proj: inv.to_cols_array_2d(),
                view_proj: v.view_proj.to_cols_array_2d(),
                camera: [v.camera.x, v.camera.y, v.camera.z, 1.0],
                right: [right.x, right.y, right.z, 0.0],
                viewport: v.viewport.map(|x| x as f32),
                params: v.params.unwrap_or_default(),
                size: [size.0 as f32, size.1 as f32, 0.0, 0.0],
            };
            gpu.queue
                .write_buffer(&self.views, STRIDE * i as u64, bytemuck::bytes_of(&data));
        }
        let k = usize::from(samples > 1);
        let group = |source: &wgpu::TextureView| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ambient occlusion"),
                layout: &self.layouts[k],
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.views,
                            offset: 0,
                            size: wgpu::BufferSize::new(std::mem::size_of::<GpuView>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                ],
            })
        };
        // The raw pass reads the finished target as its unused source; the blur reads the raw.
        let steps = [
            (raw, group(out), &self.ao[k]),
            (out, group(raw), &self.blur[k]),
        ];
        for (into, g, pipeline) in &steps {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ambient occlusion"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: into,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            for (i, v) in views.iter().take(MAX_VIEWS).enumerate() {
                let [x, y, w, h] = v.viewport;
                if v.params.is_none() || w == 0 || h == 0 {
                    continue;
                }
                // The view's rectangle at half resolution.
                let (hx, hy) = ((x / 2).min(half.0 - 1), (y / 2).min(half.1 - 1));
                let hw = w.div_ceil(2).clamp(1, half.0 - hx);
                let hh = h.div_ceil(2).clamp(1, half.1 - hy);
                pass.set_viewport(hx as f32, hy as f32, hw as f32, hh as f32, 0.0, 1.0);
                pass.set_scissor_rect(hx, hy, hw, hh);
                pass.set_bind_group(0, g, &[(STRIDE * i as u64) as u32]);
                pass.draw(0..3, 0..1);
            }
        }
    }
}

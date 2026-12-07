// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Decals (`M11-DCL-*`): images projected onto the meshes inside a box (bullet holes, blood,
//! graffiti, puddles, road markings). They are forward decals: the mesh shader (`with_decals` in
//! `world.wgsl`) loops over the frame's decals, and where a pixel falls inside one's box it mixes
//! the decal into the surface's base colour before lighting, so a decal is lit and shadowed like
//! the surface it lies on. No extra pass, and MSAA needs nothing special.
//!
//! The decals' images share an atlas: each is drawn into a 256 x 256 slot (from the mip nearest
//! that size) the first time a decal uses it, and a slot no decal uses is given to the next new
//! image when the atlas is full. Up to [`MAX_DECALS`] decals a frame, shared by every camera.

use bytemuck::{Pod, Zeroable};
use platypus_core::glam::{Mat4, Vec3};

use crate::Gpu;

/// The most decals a frame (the uniform buffer's size; later ones are left out).
pub const MAX_DECALS: usize = 64;
const SLOT: u32 = 256;
const ATLAS: u32 = 2048;
const PER_ROW: u32 = ATLAS / SLOT;
const SLOTS: usize = (PER_ROW * PER_ROW) as usize;
/// The atlas's format: decal images are colour (sRGB).
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// One decal: a box in the world and what it puts on the surfaces inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Decal {
    /// The box: a unit cube (-0.5 to 0.5 on each axis) through this matrix (the object's, with the
    /// decal's size in it). It projects along its -z (the engine's forward); the image's x and y
    /// follow the box's.
    pub model: Mat4,
    /// Multiplies the image (linear, alpha the opacity).
    pub color: [f32; 4],
    /// The image (a texture id of [`crate::WorldRenderer::set_texture`]); none paints the colour.
    pub texture: Option<u32>,
    /// How far a surface may turn from facing the decal (degrees) before it fades out.
    pub angle_fade: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuDecal {
    to_box: [[f32; 4]; 4],
    color: [f32; 4],
    /// The image's place in the atlas (uv: x, y, width, height); width 0: no image.
    rect: [f32; 4],
    /// xyz: the way it projects (world, unit); w: the cosine where the angle fade ends.
    dir: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuDecals {
    count: [u32; 4],
    items: [GpuDecal; MAX_DECALS],
}

const BLIT: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> Out {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var o: Out;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    // The mip nearest the slot's size, so a big image doesn't sparkle when shrunk.
    let dims = vec2<f32>(textureDimensions(src, 0));
    let lod = max(log2(max(dims.x, dims.y) / 256.0), 0.0);
    return textureSampleLevel(src, samp, in.uv, lod);
}
"#;

/// The atlas of decal images and the frame's decals as the mesh shader reads them.
pub(crate) struct DecalAtlas {
    pub view: wgpu::TextureView,
    pub buffer: wgpu::Buffer,
    texture: wgpu::Texture,
    /// The texture id in each slot.
    slots: [Option<u32>; SLOTS],
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// How many decals the buffer holds (0 skips the loop in the shader).
    pub count: usize,
}

impl DecalAtlas {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("decal atlas"),
            size: wgpu::Extent3d {
                width: ATLAS,
                height: ATLAS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("decals"),
            size: std::mem::size_of::<GpuDecals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("decal blit"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("decal blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("decal blit"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("decal blit"),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("decal blit"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            view,
            buffer,
            texture,
            slots: [None; SLOTS],
            pipeline,
            layout,
            sampler,
            count: 0,
        }
    }

    /// The slot holding texture `id`, drawing it in first when it isn't there (a slot no decal of
    /// `in_use` needs makes room); none when its image isn't loaded or the atlas is full of images
    /// in use.
    fn slot_for(
        &mut self,
        gpu: &Gpu,
        id: u32,
        in_use: &[u32],
        source: &dyn Fn(u32) -> Option<wgpu::TextureView>,
    ) -> Option<usize> {
        if let Some(i) = self.slots.iter().position(|s| *s == Some(id)) {
            return Some(i);
        }
        let src = source(id)?;
        let free = self.slots.iter().position(Option::is_none).or_else(|| {
            self.slots
                .iter()
                .position(|s| s.is_some_and(|t| !in_use.contains(&t)))
        })?;
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("decal blit"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let target = self.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("decal blit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let (x, y) = slot_origin(free);
            pass.set_viewport(x as f32, y as f32, SLOT as f32, SLOT as f32, 0.0, 1.0);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        self.slots[free] = Some(id);
        Some(free)
    }

    /// Writes the frame's decals for the mesh shader, drawing new images into the atlas first,
    /// the lights' cookies (`cookies`, texture ids) too. `source` gives a texture id's view (none
    /// while it is loading: that decal or cookie waits).
    pub fn update(
        &mut self,
        gpu: &Gpu,
        decals: &[Decal],
        cookies: &[u32],
        source: &dyn Fn(u32) -> Option<wgpu::TextureView>,
    ) {
        let in_use: Vec<u32> = decals
            .iter()
            .filter_map(|d| d.texture)
            .chain(cookies.iter().copied())
            .collect();
        for &id in cookies {
            self.slot_for(gpu, id, &in_use, source);
        }
        let mut out = GpuDecals::zeroed();
        let mut n = 0;
        for d in decals.iter().take(MAX_DECALS) {
            let rect = match d.texture {
                None => [0.0; 4],
                Some(id) => match self.slot_for(gpu, id, &in_use, source) {
                    Some(slot) => slot_rect(slot),
                    // Its image isn't there yet: shown once it is.
                    None => continue,
                },
            };
            let dir = d.model.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
            out.items[n] = GpuDecal {
                to_box: d.model.inverse().to_cols_array_2d(),
                color: d.color,
                rect,
                dir: [
                    dir.x,
                    dir.y,
                    dir.z,
                    d.angle_fade.clamp(0.0, 180.0).to_radians().cos(),
                ],
            };
            n += 1;
        }
        out.count = [n as u32, 0, 0, 0];
        self.count = n;
        gpu.queue
            .write_buffer(&self.buffer, 0, bytemuck::bytes_of(&out));
    }
}

impl DecalAtlas {
    /// Where texture `id` is in the atlas (uv rectangle), if it has been drawn in.
    pub fn rect_of(&self, id: u32) -> Option<[f32; 4]> {
        self.slots
            .iter()
            .position(|s| *s == Some(id))
            .map(slot_rect)
    }
}

fn slot_origin(slot: usize) -> (u32, u32) {
    let slot = slot as u32;
    ((slot % PER_ROW) * SLOT, (slot / PER_ROW) * SLOT)
}

/// A slot's rectangle in atlas uv, half a texel in from its edges (no bleeding from the next).
fn slot_rect(slot: usize) -> [f32; 4] {
    let (x, y) = slot_origin(slot);
    let texel = 1.0 / ATLAS as f32;
    let size = SLOT as f32 / ATLAS as f32;
    [
        x as f32 * texel + texel * 0.5,
        y as f32 * texel + texel * 0.5,
        size - texel,
        size - texel,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-DCL-01
    #[test]
    fn slots_tile_the_atlas_without_overlapping() {
        assert_eq!(slot_origin(0), (0, 0));
        assert_eq!(slot_origin(1), (SLOT, 0));
        assert_eq!(slot_origin(PER_ROW as usize), (0, SLOT));
        assert_eq!(slot_origin(SLOTS - 1), (ATLAS - SLOT, ATLAS - SLOT));
        let a = slot_rect(0);
        let b = slot_rect(1);
        assert!(a[0] + a[2] < b[0], "a gap of a texel between neighbours");
        assert_eq!(std::mem::size_of::<GpuDecals>(), 16 + MAX_DECALS * 112);
    }
}

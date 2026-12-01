// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Baked vertex animation for crowds (`M11-VAT-*`): a skinned mesh's clip baked into every
//! vertex's position and normal at a fixed frame rate ([`VertexAnimationData`]), kept in one float
//! texture all bakes share (group 0, binding 7). A mesh drawn with a bake
//! ([`super::MeshInstance::vertex_animation`]) is a rigid mesh to the renderer: its vertex shaders
//! read the two frames around the time (game time times its speed, plus its offset) and blend
//! them, so a crowd has no bones, no animators and nothing to do per frame on the CPU, and stays
//! in the shared instance list and the GPU cull.
//!
//! The texture is 4096 texels wide. Its first row holds one header per bake (texel `id`: where its
//! frames start, its vertex count, frame count and frame rate); from the second row on come the
//! frames, two texels a vertex (position, normal) in vertex order, frame after frame.

use std::collections::HashMap;

use platypus_core::glam::Vec3;
use web_ui_render::Gpu;

/// Texels across the atlas (and the most bakes it holds, less one: ids start at 1).
pub const ATLAS_WIDTH: u32 = 4096;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// A clip baked for a mesh: `frames` frames of every vertex, `fps` of them a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VertexAnimationData {
    pub vertex_count: u32,
    pub frames: u32,
    pub fps: f32,
    /// `frames * vertex_count` each, frame after frame, in the mesh's own space.
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

impl VertexAnimationData {
    /// Whether the lists hold every frame of every vertex.
    pub fn is_valid(&self) -> bool {
        let n = self.vertex_count as usize * self.frames as usize;
        n > 0 && self.positions.len() == n && self.normals.len() == n && self.fps > 0.0
    }

    /// The box holding the mesh in every frame.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        super::cull::bounds(&self.positions)
    }
}

/// How a mesh plays a bake: which, at what speed and from where (seconds into the clip).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VertexAnimationPlay {
    pub id: u32,
    pub speed: f32,
    pub offset: f32,
}

pub(super) struct VertexAtlas {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    rows: u32,
    /// The next free texel past the header row.
    next: u32,
    /// Each bake's first texel and size, by id.
    placed: HashMap<u32, (u32, u32)>,
}

fn texture(gpu: &Gpu, rows: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vertex animation atlas"),
        size: wgpu::Extent3d {
            width: ATLAS_WIDTH,
            height: rows,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

impl VertexAtlas {
    pub fn new(gpu: &Gpu) -> Self {
        let texture = texture(gpu, 2);
        let view = texture.create_view(&Default::default());
        Self {
            texture,
            view,
            rows: 2,
            next: ATLAS_WIDTH,
            placed: HashMap::new(),
        }
    }

    /// Sets bake `id` (1 to 4095), replacing one with that id (a new one takes new texels; the old
    /// ones are left). False when it doesn't fit (too many texels for the device's largest
    /// texture) or isn't valid.
    pub fn set(&mut self, gpu: &Gpu, id: u32, data: &VertexAnimationData) -> bool {
        if id == 0 || id >= ATLAS_WIDTH || !data.is_valid() {
            return false;
        }
        let texels = data.vertex_count * data.frames * 2;
        let first = self.next;
        let end = first + texels;
        let rows = end.div_ceil(ATLAS_WIDTH);
        let max_rows = gpu.device.limits().max_texture_dimension_2d;
        if rows > max_rows {
            return false;
        }
        if rows > self.rows {
            // Bigger: what was there is carried over.
            let rows = rows.next_power_of_two().min(max_rows);
            let grown = texture(gpu, rows);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_texture(
                self.texture.as_image_copy(),
                grown.as_image_copy(),
                wgpu::Extent3d {
                    width: ATLAS_WIDTH,
                    height: self.rows,
                    depth_or_array_layers: 1,
                },
            );
            gpu.queue.submit([encoder.finish()]);
            self.view = grown.create_view(&Default::default());
            self.texture = grown;
            self.rows = rows;
        }
        let mut texel_data: Vec<[f32; 4]> = Vec::with_capacity(texels as usize);
        for (p, n) in data.positions.iter().zip(&data.normals) {
            texel_data.push([p[0], p[1], p[2], 1.0]);
            texel_data.push([n[0], n[1], n[2], 0.0]);
        }
        self.write(gpu, first, &texel_data);
        let header = [
            first as f32,
            data.vertex_count as f32,
            data.frames as f32,
            data.fps,
        ];
        self.write(gpu, id, &[header]);
        self.placed.insert(id, (first, texels));
        self.next = end;
        true
    }

    /// Writes texels from `at` on, row by row.
    fn write(&self, gpu: &Gpu, at: u32, texels: &[[f32; 4]]) {
        let mut done = 0usize;
        while done < texels.len() {
            let pos = at + done as u32;
            let (x, y) = (pos % ATLAS_WIDTH, pos / ATLAS_WIDTH);
            let n = ((ATLAS_WIDTH - x) as usize).min(texels.len() - done);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&texels[done..done + n]),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(n as u32 * 16),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: n as u32,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            done += n;
        }
    }

    /// Whether bake `id` is set.
    pub fn has(&self, id: u32) -> bool {
        self.placed.contains_key(&id)
    }
}

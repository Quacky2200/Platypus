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
    /// The tangents (xyz, side in w), for normal maps; empty: the mesh's own are used
    /// (`M11-VAT-02`).
    pub tangents: Vec<[f32; 4]>,
}

impl VertexAnimationData {
    /// Whether the lists hold every frame of every vertex.
    pub fn is_valid(&self) -> bool {
        let n = self.vertex_count as usize * self.frames as usize;
        n > 0
            && self.positions.len() == n
            && self.normals.len() == n
            && (self.tangents.is_empty() || self.tangents.len() == n)
            && self.fps > 0.0
    }

    /// The box holding the mesh in every frame.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        super::cull::bounds(&self.positions)
    }

    /// The bake as a `.vat` file (`M11-VAT-03`): `PVAT`, version 1, vertex count, frame count,
    /// frame rate, whether it has tangents, then the positions, normals and tangents as
    /// little-endian floats.
    pub fn to_bytes(&self) -> Vec<u8> {
        let floats = self.positions.len() * 6 + self.tangents.len() * 4;
        let mut out = Vec::with_capacity(24 + floats * 4);
        out.extend_from_slice(VAT_MAGIC);
        for n in [1, self.vertex_count, self.frames] {
            out.extend_from_slice(&n.to_le_bytes());
        }
        out.extend_from_slice(&self.fps.to_le_bytes());
        out.extend_from_slice(&u32::from(!self.tangents.is_empty()).to_le_bytes());
        let all = self.positions.iter().chain(&self.normals).flatten();
        for v in all.chain(self.tangents.iter().flatten()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// A bake read back from [`Self::to_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let (head, body) = bytes
            .split_first_chunk::<24>()
            .filter(|(h, _)| h.starts_with(VAT_MAGIC))
            .ok_or("not a .vat file")?;
        let word = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        if word(4) != 1 {
            return Err(format!(".vat version {} is not known", word(4)));
        }
        let n = word(8) as usize * word(12) as usize;
        let has_tangents = word(20) != 0;
        let want = n * if has_tangents { 10 } else { 6 };
        let (floats, rest) = body.as_chunks::<4>();
        if floats.len() != want || !rest.is_empty() {
            return Err(format!(".vat holds {} floats, not {want}", floats.len()));
        }
        let mut f = floats.iter().map(|b| f32::from_le_bytes(*b));
        let mut take3 = || [0; 3].map(|_| f.next().unwrap_or_default());
        let positions = (0..n).map(|_| take3()).collect();
        let normals = (0..n).map(|_| take3()).collect();
        let tangents = if has_tangents {
            (0..n)
                .map(|_| [0; 4].map(|_| f.next().unwrap_or_default()))
                .collect()
        } else {
            Vec::new()
        };
        let data = Self {
            vertex_count: word(8),
            frames: word(12),
            fps: f32::from_le_bytes([head[16], head[17], head[18], head[19]]),
            positions,
            normals,
            tangents,
        };
        if !data.is_valid() {
            return Err(".vat is empty or has no frame rate".into());
        }
        Ok(data)
    }
}

const VAT_MAGIC: &[u8; 4] = b"PVAT";

/// A bake's box over every frame (once set) and the meshes that play it.
#[derive(Default)]
pub(super) struct VatMeshes {
    pub bounds: Option<(Vec3, Vec3)>,
    pub meshes: Vec<u32>,
}

/// How a mesh plays a bake: which, at what speed and from where (seconds into the clip), and a
/// second bake blended in by `blend` (0: none) at the same time (`M11-VAT-02`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VertexAnimationPlay {
    pub id: u32,
    pub speed: f32,
    pub offset: f32,
    pub next: u32,
    pub blend: f32,
}

/// A tangent's direction as one float a texel holds exactly: its octahedral coordinates in 12
/// bits each, as a whole number under 2^24 (`world.wgsl` `vat_tangent`).
pub(super) fn tangent_code(t: [f32; 4]) -> f32 {
    let v = Vec3::new(t[0], t[1], t[2]);
    let v = v / (v.x.abs() + v.y.abs() + v.z.abs()).max(1e-8);
    let (mut x, mut y) = (v.x, v.y);
    if v.z < 0.0 {
        let (ox, oy) = (x, y);
        x = (1.0 - oy.abs()) * ox.signum();
        y = (1.0 - ox.abs()) * oy.signum();
    }
    let q = |c: f32| ((c * 0.5 + 0.5).clamp(0.0, 1.0) * 4095.0).round() as u32;
    (q(x) * 4096 + q(y)) as f32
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
        // The position's w is the tangent's side, the normal's w its direction (`tangent_code`),
        // -1 when the bake has none.
        let mut texel_data: Vec<[f32; 4]> = Vec::with_capacity(texels as usize);
        for (i, (p, n)) in data.positions.iter().zip(&data.normals).enumerate() {
            let (side, code) = match data.tangents.get(i) {
                Some(t) => (if t[3] < 0.0 { -1.0 } else { 1.0 }, tangent_code(*t)),
                None => (1.0, -1.0),
            };
            texel_data.push([p[0], p[1], p[2], side]);
            texel_data.push([n[0], n[1], n[2], code]);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `world.wgsl` `vat_tangent`, in Rust.
    fn decode(code: f32) -> Vec3 {
        let q = code as u32;
        let o = Vec3::new((q / 4096) as f32, (q % 4096) as f32, 0.0) / 4095.0 * 2.0 - 1.0;
        let mut v = Vec3::new(o.x, o.y, 1.0 - o.x.abs() - o.y.abs());
        if v.z < 0.0 {
            v = Vec3::new(
                (1.0 - o.y.abs()) * o.x.signum(),
                (1.0 - o.x.abs()) * o.y.signum(),
                v.z,
            );
        }
        v.normalize()
    }

    // M11-VAT-03
    #[test]
    fn a_bake_saved_as_a_vat_file_reads_back_the_same() {
        let mut bake = VertexAnimationData {
            vertex_count: 2,
            frames: 2,
            fps: 24.0,
            positions: vec![
                [1.0, 2.0, 3.0],
                [4.0, 5.0, 6.0],
                [-1.0, 0.5, 0.0],
                [7.0, 8.0, 9.0],
            ],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            tangents: vec![[1.0, 0.0, 0.0, -1.0]; 4],
        };
        let bytes = bake.to_bytes();
        assert_eq!(VertexAnimationData::from_bytes(&bytes), Ok(bake.clone()));
        bake.tangents.clear();
        assert_eq!(
            VertexAnimationData::from_bytes(&bake.to_bytes()),
            Ok(bake.clone())
        );
        assert!(VertexAnimationData::from_bytes(&bytes[..bytes.len() - 4]).is_err());
        assert!(VertexAnimationData::from_bytes(b"PNG not a bake at all.....").is_err());
    }

    // M11-VAT-02
    #[test]
    fn a_baked_tangent_comes_back_within_a_fraction_of_a_degree() {
        for t in [
            Vec3::X,
            Vec3::Y,
            Vec3::NEG_Z,
            Vec3::new(0.3, -0.8, 0.5).normalize(),
            Vec3::new(-0.6, 0.2, -0.77).normalize(),
            Vec3::new(0.1, 0.9, -0.4).normalize(),
        ] {
            let code = tangent_code([t.x, t.y, t.z, 1.0]);
            assert!(
                code < (1 << 24) as f32 && code.fract() == 0.0,
                "exact in a float"
            );
            let angle = decode(code).dot(t).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(angle < 0.1, "{t} came back {angle} degrees off");
        }
    }
}

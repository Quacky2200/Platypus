// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Baked lighting on the GPU: the probe grid of `platypus_bake` as one 3D texture, the six
//! faces of each ambient cube in blocks along x (`baked_ambient` in `world.wgsl`).

use std::sync::Arc;

use crate::Gpu;
use platypus_core::glam::Vec3;

pub use platypus_bake::Baked;

/// Baked lighting for the renderer, named so it is uploaded once however often it is set.
#[derive(Clone, Debug)]
pub struct BakedLighting {
    /// Changes whenever the data does.
    pub id: u64,
    pub data: Arc<Baked>,
}

/// The widest 3D texture every GPU gives us.
const MAX_TEXTURE: u32 = 2048;

/// Whether a grid fits one texture (six blocks of `dims.x` along x).
pub fn fits(b: &Baked) -> bool {
    b.dims[0] * 6 <= MAX_TEXTURE && b.dims[1] <= MAX_TEXTURE && b.dims[2] <= MAX_TEXTURE
}

pub(super) struct BakedGpu {
    pub id: u64,
    /// Kept alive for the view.
    _texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub min: Vec3,
    pub spacing: f32,
    pub dims: [u32; 3],
}

/// A 1 x 1 x 1 stand-in bound while nothing is baked.
pub(super) fn placeholder(gpu: &Gpu) -> wgpu::TextureView {
    let b = Baked {
        min: Vec3::ZERO,
        spacing: 1.0,
        dims: [1, 1, 1],
        faces: vec![[0.0; 3]; 6],
    };
    upload(gpu, 0, &b, true).view
}

/// Uploads a grid (which must [`fits`]; the placeholder is 6 texels wide too).
pub(super) fn upload(gpu: &Gpu, id: u64, b: &Baked, placeholder: bool) -> BakedGpu {
    let [nx, ny, nz] = b.dims;
    let width = nx * 6;
    let mut texels: Vec<u16> = Vec::with_capacity((width * ny * nz * 4) as usize);
    for z in 0..nz {
        for y in 0..ny {
            for face in 0..6 {
                for x in 0..nx {
                    let probe = (((z * ny + y) * nx + x) * 6 + face) as usize;
                    let [r, g, bl] = b.faces[probe];
                    texels.extend([f16(r), f16(g), f16(bl), f16(1.0)]);
                }
            }
        }
    }
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(if placeholder {
            "baked placeholder"
        } else {
            "baked lighting"
        }),
        size: wgpu::Extent3d {
            width,
            height: ny,
            depth_or_array_layers: nz,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 8),
            rows_per_image: Some(ny),
        },
        wgpu::Extent3d {
            width,
            height: ny,
            depth_or_array_layers: nz,
        },
    );
    BakedGpu {
        id,
        view: texture.create_view(&Default::default()),
        _texture: texture,
        min: b.min,
        spacing: b.spacing,
        dims: b.dims,
    }
}

/// An f32 as IEEE half-precision bits (round to nearest, saturating past 65504; tiny values
/// flush towards zero, which light never needs).
pub(super) fn f16(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 0xff {
        // Infinity stays; NaN becomes a quiet NaN.
        return sign | 0x7c00 | if mant != 0 { 0x0200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7bff;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        // A subnormal half.
        let m = (mant | 0x0080_0000) >> (1 - e);
        return sign | ((m + 0x0fff + ((m >> 13) & 1)) >> 13) as u16;
    }
    let half = ((e as u32) << 10) | (mant >> 13);
    // Round to nearest even; a carry out of the mantissa bumps the exponent, which is right.
    let rounded = half + (((mant & 0x1fff) + 0x0fff + ((mant >> 13) & 1)) >> 13);
    sign | (rounded.min(0x7bff) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    // M7-BAKE-07
    #[test]
    fn half_floats_round_trip_the_values_light_needs() {
        let decode = |h: u16| {
            let (s, e, m) = ((h >> 15) & 1, (h >> 10) & 0x1f, u32::from(h & 0x3ff));
            let v = if e == 0 {
                m as f32 * 2f32.powi(-24)
            } else {
                (1.0 + m as f32 / 1024.0) * 2f32.powi(i32::from(e) - 15)
            };
            if s == 1 { -v } else { v }
        };
        for v in [0.0, 1.0, 0.5, 2.0, 0.123, 10.0, 100.5, 1000.0, 65000.0] {
            let back = decode(f16(v));
            assert!((back - v).abs() <= v.abs() * 1e-3 + 1e-6, "{v} -> {back}");
        }
        assert_eq!(f16(1.0e9), 0x7bff, "saturates");
        assert_eq!(f16(1.0), 0x3c00);
    }
}

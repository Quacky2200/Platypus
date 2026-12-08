// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Light lists per screen cluster: the view is cut into square tiles and, for large views, into
//! depth slices (exponential, along the camera's forward axis); each cluster keeps the lights
//! that can reach it (a point or spot light's range sphere: its projected rectangle and its
//! depth span). A pixel loops over its cluster's lights instead of every light in the view.
//! Directional lights are in every cluster.
//!
//! Small views use one slice (plain 2D tiles of 32 px): the slices' extra entries cost more CPU
//! than they save there. Past 1.5 megapixels a view gets [`SLICES`] slices and 128 px tiles, so a
//! light in front of or behind a surface is not tried on it; each light is listed in every
//! cluster it reaches, so smaller tiles and more slices cost more than they save.
//!
//! Compressed rows: `offsets[c]..offsets[c + 1]` indexes `indices` for cluster `c`
//! (`(slice * tiles_y + tile_y) * tiles_x + tile_x`), each entry a light's index in the view's
//! light list. The shader (`fs_mesh`) reads both, from one buffer: offsets, then indices.

use platypus_core::glam::{Mat4, Vec3, Vec4};

/// Depth slices of a large view (`world.wgsl` `CLUSTER_SLICES`).
pub const SLICES: u32 = 16;
/// The depth the first slice ends at, in metres, and how many slices make a doubling of depth
/// (`world.wgsl` `CLUSTER_Z0`, `CLUSTER_PER_DOUBLING`). 16 slices of 2 per doubling reach
/// 0.5 m * 2^7.5.
const Z0: f32 = 0.5;
const PER_DOUBLING: f32 = 2.0;
/// Views with more pixels than this are sliced in depth.
const LARGE_VIEW: f32 = 1.5e6;

/// The slice a depth along the camera's forward axis falls in (what the shader computes).
pub fn slice_of(depth: f32) -> u32 {
    if depth < Z0 {
        return 0;
    }
    (1.0 + (depth / Z0).log2() * PER_DOUBLING)
        .floor()
        .clamp(0.0, (SLICES - 1) as f32) as u32
}

/// A view's light lists.
#[derive(Debug, Default, PartialEq)]
pub struct Tiles {
    pub tile_px: u32,
    pub tiles_x: u32,
    pub tiles_y: u32,
    /// Depth slices (1: plain 2D tiles).
    pub slices: u32,
    pub offsets: Vec<u32>,
    pub indices: Vec<u32>,
    /// Two words per screen tile: which decals reach it (empty: none were added).
    pub decal_masks: Vec<u32>,
}

/// What the tiling needs of a light.
#[derive(Clone, Copy, Debug)]
pub struct TileLight {
    /// `None`: a directional light, which reaches everywhere.
    pub sphere: Option<(Vec3, f32)>,
}

/// The tile rectangle (inclusive) a sphere's projection covers, or `None` for the whole view
/// (the sphere reaches the camera's plane, where the projection is unbounded).
fn tile_rect(
    view_proj: Mat4,
    centre: Vec3,
    radius: f32,
    viewport: [f32; 4],
    tile_px: u32,
    tiles: (u32, u32),
) -> Option<(u32, u32, u32, u32)> {
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    let (mut lo_y, mut hi_y) = (f32::MAX, f32::MIN);
    for corner in 0..8 {
        let off = Vec3::new(
            if corner & 1 == 0 { -radius } else { radius },
            if corner & 2 == 0 { -radius } else { radius },
            if corner & 4 == 0 { -radius } else { radius },
        );
        let clip: Vec4 = view_proj * (centre + off).extend(1.0);
        if clip.w <= 1e-4 {
            return None;
        }
        let (x, y) = (clip.x / clip.w, clip.y / clip.w);
        lo = lo.min(x);
        hi = hi.max(x);
        lo_y = lo_y.min(y);
        hi_y = hi_y.max(y);
    }
    // NDC to pixels within the viewport (y runs down), then to tiles.
    let px = |ndc: f32, size: f32| (ndc * 0.5 + 0.5) * size;
    let x0 = px(lo, viewport[2]);
    let x1 = px(hi, viewport[2]);
    let y0 = viewport[3] - px(hi_y, viewport[3]);
    let y1 = viewport[3] - px(lo_y, viewport[3]);
    let t = tile_px as f32;
    if x1 < 0.0 || y1 < 0.0 || x0 >= viewport[2] || y0 >= viewport[3] {
        // Off screen: no tile.
        return Some((1, 1, 0, 0));
    }
    let clamp = |v: f32, n: u32| (v / t).floor().clamp(0.0, (n - 1) as f32) as u32;
    Some((
        clamp(x0, tiles.0),
        clamp(y0, tiles.1),
        clamp(x1, tiles.0),
        clamp(y1, tiles.1),
    ))
}

/// The tile edge and slice count for a viewport.
pub fn grid_for(viewport: [f32; 4]) -> (u32, u32) {
    if viewport[2] * viewport[3] > LARGE_VIEW {
        (128, SLICES)
    } else {
        (32, 1)
    }
}

/// Builds the lists for a viewport `[x, y, width, height]` in pixels (only its size matters),
/// seen from `eye` looking along `forward`.
pub fn build(
    lights: &[TileLight],
    view_proj: Mat4,
    eye: Vec3,
    forward: Vec3,
    viewport: [f32; 4],
) -> Tiles {
    let (tile_px, slices) = grid_for(viewport);
    let tiles_x = (viewport[2] / tile_px as f32).ceil().max(1.0) as u32;
    let tiles_y = (viewport[3] / tile_px as f32).ceil().max(1.0) as u32;
    let clusters = (tiles_x * tiles_y * slices) as usize;
    // Each light's clusters: a tile rectangle and a slice range, inclusive, inverted when it
    // covers nothing.
    type Reach = ((u32, u32, u32, u32), (u32, u32));
    let reaches: Vec<Reach> = lights
        .iter()
        .map(|l| match l.sphere {
            None => ((0, 0, tiles_x - 1, tiles_y - 1), (0, slices - 1)),
            Some((c, r)) => {
                let rect = tile_rect(view_proj, c, r, viewport, tile_px, (tiles_x, tiles_y))
                    .unwrap_or((0, 0, tiles_x - 1, tiles_y - 1));
                if slices == 1 {
                    return (rect, (0, 0));
                }
                // Depth along the view, one slice of slack each side for the shader's own
                // rounding.
                let d = (c - eye).dot(forward);
                let (a, b) = (slice_of(d - r), slice_of(d + r));
                (rect, (a.saturating_sub(1), (b + 1).min(slices - 1)))
            }
        })
        .collect();
    let index = |x: u32, y: u32, z: u32| ((z * tiles_y + y) * tiles_x + x) as usize;
    let mut offsets = vec![0u32; clusters + 1];
    for &((x0, y0, x1, y1), (z0, z1)) in &reaches {
        if x0 > x1 || y0 > y1 {
            continue;
        }
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    offsets[index(x, y, z) + 1] += 1;
                }
            }
        }
    }
    for c in 0..clusters {
        offsets[c + 1] += offsets[c];
    }
    let mut fill = offsets.clone();
    let mut indices = vec![0u32; offsets[clusters] as usize];
    for (i, &((x0, y0, x1, y1), (z0, z1))) in reaches.iter().enumerate() {
        if x0 > x1 || y0 > y1 {
            continue;
        }
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let c = index(x, y, z);
                    indices[fill[c] as usize] = i as u32;
                    fill[c] += 1;
                }
            }
        }
    }
    Tiles {
        tile_px,
        tiles_x,
        tiles_y,
        slices,
        offsets,
        indices,
        decal_masks: Vec::new(),
    }
}

impl Tiles {
    /// Adds the decals' masks (`M11-DCL-06`): two words per screen tile (row by row), bit `i` set
    /// when decal `i`'s bounding sphere reaches the tile. The shader finds them after the light
    /// indices.
    pub fn add_decals(&mut self, spheres: &[(Vec3, f32)], view_proj: Mat4, viewport: [f32; 4]) {
        let (tx, ty) = (self.tiles_x, self.tiles_y);
        let mut masks = vec![0u32; (tx * ty * 2) as usize];
        for (i, &(c, r)) in spheres.iter().enumerate().take(64) {
            let (x0, y0, x1, y1) = tile_rect(view_proj, c, r, viewport, self.tile_px, (tx, ty))
                .unwrap_or((0, 0, tx - 1, ty - 1));
            if x0 > x1 || y0 > y1 {
                continue;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    masks[((y * tx + x) * 2 + (i as u32 / 32)) as usize] |= 1 << (i % 32);
                }
            }
        }
        self.decal_masks = masks;
    }

    /// The words the view's tile buffer holds: offsets, light indices, then decal masks.
    pub fn words(&self) -> Vec<u32> {
        self.offsets
            .iter()
            .chain(&self.indices)
            .chain(&self.decal_masks)
            .copied()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> (Mat4, Vec3, Vec3) {
        let eye = Vec3::new(0.0, 0.0, 10.0);
        let view = platypus_core::glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
        let proj = platypus_core::glam::camera::rh::proj::directx::perspective(
            60f32.to_radians(),
            1.0,
            0.1,
            100.0,
        );
        (proj * view, eye, Vec3::NEG_Z)
    }

    fn lights_of(t: &Tiles, x: u32, y: u32, slice: u32) -> &[u32] {
        let c = ((slice * t.tiles_y + y) * t.tiles_x + x) as usize;
        &t.indices[t.offsets[c] as usize..t.offsets[c + 1] as usize]
    }

    fn build_at(lights: &[TileLight], viewport: [f32; 4]) -> Tiles {
        let (vp, eye, forward) = camera();
        build(lights, vp, eye, forward, viewport)
    }

    fn lamp(x: f32, y: f32, z: f32, r: f32) -> TileLight {
        TileLight {
            sphere: Some((Vec3::new(x, y, z), r)),
        }
    }

    // M7-TILE-01
    #[test]
    fn each_tile_of_a_small_view_lists_the_lights_that_reach_it() {
        let viewport = [0.0, 0.0, 320.0, 320.0];
        let sun = TileLight { sphere: None };
        // A small light at the left of the view (x = -4 at distance 10: left of centre), one far
        // off to the right (out of view), and one round the camera (every tile).
        let t = build_at(
            &[
                sun,
                lamp(-4.0, 0.0, 0.0, 1.0),
                lamp(80.0, 0.0, 0.0, 2.0),
                lamp(0.0, 0.0, 10.0, 3.0),
            ],
            viewport,
        );
        assert_eq!((t.tiles_x, t.tiles_y, t.tile_px, t.slices), (10, 10, 32, 1));
        for (x, y) in [(0, 0), (9, 9), (5, 5)] {
            let l = lights_of(&t, x, y, 0);
            assert!(l.contains(&0) && l.contains(&3), "tile {x},{y}: {l:?}");
            assert!(!l.contains(&2), "the light out of view is in no tile");
        }
        assert!(lights_of(&t, 2, 5, 0).contains(&1));
        assert!(!lights_of(&t, 9, 5, 0).contains(&1));
        assert!(
            !lights_of(&t, 2, 0, 0).contains(&1),
            "and not in the top row"
        );
        assert!(t.offsets.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(*t.offsets.last().unwrap() as usize, t.indices.len());
    }

    // M7-TILE-02
    #[test]
    fn a_partial_tile_edge_and_a_tiny_viewport_still_tile() {
        let t = build_at(&[TileLight { sphere: None }], [0.0, 0.0, 40.0, 5.0]);
        assert_eq!((t.tiles_x, t.tiles_y), (2, 1));
        assert_eq!(t.offsets, vec![0, 1, 2]);
        assert_eq!(t.indices, vec![0, 0]);
        let empty = build_at(&[], [0.0, 0.0, 64.0, 64.0]);
        assert_eq!(empty.indices.len(), 0);
        assert_eq!(empty.offsets.len(), 5);
    }

    // M7-TILE-04
    #[test]
    fn large_views_are_cut_in_depth_too() {
        let viewport = [0.0, 0.0, 1920.0, 1080.0];
        let t = build_at(
            &[
                TileLight { sphere: None },
                // 10 m ahead and a little left of the view's centre.
                lamp(-1.0, 0.0, 0.0, 1.0),
                // Round the camera: near, not far.
                lamp(0.0, 0.0, 10.0, 3.0),
            ],
            viewport,
        );
        assert_eq!(
            (t.tile_px, t.slices, t.tiles_x, t.tiles_y),
            (128, SLICES, 15, 9)
        );
        let ahead = slice_of(10.0);
        // The sun is in every slice; the lamp is only near its own depth.
        assert!(lights_of(&t, 7, 4, 0).contains(&0));
        assert!(lights_of(&t, 7, 4, ahead).contains(&1));
        assert!(!lights_of(&t, 7, 4, 0).contains(&1), "not 0.5 m away");
        assert!(
            !lights_of(&t, 7, 4, SLICES - 1).contains(&1),
            "nor 100 m away"
        );
        assert!(
            lights_of(&t, 7, 4, 0).contains(&2),
            "the camera's light is near"
        );
        assert!(!lights_of(&t, 7, 4, slice_of(40.0)).contains(&2));
        assert_eq!(*t.offsets.last().unwrap() as usize, t.indices.len());
    }

    // M7-TILE-05
    #[test]
    fn slices_grow_with_depth() {
        assert_eq!(slice_of(0.0), 0);
        assert_eq!(slice_of(0.49), 0);
        assert_eq!(slice_of(0.5), 1);
        assert!(slice_of(1.0) > slice_of(0.6));
        assert_eq!(slice_of(1.0e6), SLICES - 1);
        assert_eq!(slice_of(8.0) - slice_of(4.0), 2, "two slices per doubling");
        assert_eq!(grid_for([0.0, 0.0, 1280.0, 720.0]), (32, 1));
        assert_eq!(grid_for([0.0, 0.0, 3840.0, 2160.0]), (128, SLICES));
    }

    // M11-DCL-06
    #[test]
    fn decal_masks_mark_the_tiles_each_decal_reaches() {
        let viewport = [0.0, 0.0, 640.0, 320.0];
        let mut t = build_at(&[], viewport);
        let (view_proj, _, _) = camera();
        // A small decal at the centre, one far off to the left (off screen), and one as decal 40.
        let mut spheres = vec![(Vec3::ZERO, 0.2), (Vec3::new(-100.0, 0.0, 0.0), 0.5)];
        spheres.extend((2..41).map(|_| (Vec3::new(1e5, 0.0, 0.0), 0.1)));
        spheres[40] = (Vec3::ZERO, 0.2);
        t.add_decals(&spheres, view_proj, viewport);
        assert_eq!(t.decal_masks.len(), (t.tiles_x * t.tiles_y * 2) as usize);
        let mask = |x: u32, y: u32| {
            let i = ((y * t.tiles_x + x) * 2) as usize;
            (t.decal_masks[i], t.decal_masks[i + 1])
        };
        let (cx, cy) = (t.tiles_x / 2, t.tiles_y / 2);
        assert_eq!(
            mask(cx, cy).0 & 0b11,
            0b01,
            "the centre decal, not the far one"
        );
        assert_eq!(mask(cx, cy).1, 1 << 8, "decal 40 in the second word");
        assert_eq!(mask(0, 0), (0, 0), "nothing in the corner");
        assert_eq!(
            t.words().len(),
            t.offsets.len() + t.indices.len() + t.decal_masks.len()
        );
    }
}

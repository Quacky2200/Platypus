// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Tiled light lists: the screen is cut into square tiles, and each tile keeps the lights that
//! can reach it (a point or spot light's range sphere, projected), so a pixel loops over its
//! tile's lights instead of every light in the view. Directional lights are in every tile.
//!
//! Compressed rows: `offsets[t]..offsets[t + 1]` indexes `indices` for tile `t` (row-major), each
//! entry a light's index in the view's light list. The shader (`fs_mesh`) reads both.

use platypus_core::glam::{Mat4, Vec3, Vec4};

/// Tile edge in pixels.
pub const TILE: u32 = 32;

/// A view's light lists.
#[derive(Debug, Default, PartialEq)]
pub struct Tiles {
    pub tiles_x: u32,
    pub tiles_y: u32,
    pub offsets: Vec<u32>,
    pub indices: Vec<u32>,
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
    let px = |ndc: f32, origin: f32, size: f32| origin + (ndc * 0.5 + 0.5) * size;
    let x0 = px(lo, 0.0, viewport[2]);
    let x1 = px(hi, 0.0, viewport[2]);
    let y0 = viewport[3] - px(hi_y, 0.0, viewport[3]);
    let y1 = viewport[3] - px(lo_y, 0.0, viewport[3]);
    let t = TILE as f32;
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

/// Builds the lists for a viewport `[x, y, width, height]` in pixels (only its size matters).
pub fn build(lights: &[TileLight], view_proj: Mat4, viewport: [f32; 4]) -> Tiles {
    let tiles_x = (viewport[2] / TILE as f32).ceil().max(1.0) as u32;
    let tiles_y = (viewport[3] / TILE as f32).ceil().max(1.0) as u32;
    let count = (tiles_x * tiles_y) as usize;
    // Each light's rectangle: (x0, y0, x1, y1), inverted when it covers nothing.
    let rects: Vec<(u32, u32, u32, u32)> = lights
        .iter()
        .map(|l| {
            l.sphere
                .and_then(|(c, r)| tile_rect(view_proj, c, r, viewport, (tiles_x, tiles_y)))
                .unwrap_or((0, 0, tiles_x - 1, tiles_y - 1))
        })
        .collect();
    let mut offsets = vec![0u32; count + 1];
    for &(x0, y0, x1, y1) in &rects {
        if x0 > x1 || y0 > y1 {
            continue;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                offsets[(y * tiles_x + x) as usize + 1] += 1;
            }
        }
    }
    for t in 0..count {
        offsets[t + 1] += offsets[t];
    }
    let mut fill = offsets.clone();
    let mut indices = vec![0u32; offsets[count] as usize];
    for (i, &(x0, y0, x1, y1)) in rects.iter().enumerate() {
        if x0 > x1 || y0 > y1 {
            continue;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let t = (y * tiles_x + x) as usize;
                indices[fill[t] as usize] = i as u32;
                fill[t] += 1;
            }
        }
    }
    Tiles {
        tiles_x,
        tiles_y,
        offsets,
        indices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Mat4 {
        let view = platypus_core::glam::camera::rh::view::look_at_mat4(
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::ZERO,
            Vec3::Y,
        );
        let proj = platypus_core::glam::camera::rh::proj::directx::perspective(
            60f32.to_radians(),
            1.0,
            0.1,
            100.0,
        );
        proj * view
    }

    fn lights_of(t: &Tiles, x: u32, y: u32) -> &[u32] {
        let tile = (y * t.tiles_x + x) as usize;
        &t.indices[t.offsets[tile] as usize..t.offsets[tile + 1] as usize]
    }

    // M7-TILE-01
    #[test]
    fn each_tile_lists_the_lights_that_reach_it() {
        let viewport = [0.0, 0.0, 320.0, 320.0];
        let sun = TileLight { sphere: None };
        // A small light at the left of the view (x = -4 at distance 10: left of centre).
        let left = TileLight {
            sphere: Some((Vec3::new(-4.0, 0.0, 0.0), 1.0)),
        };
        // One far off to the right, out of view altogether.
        let gone = TileLight {
            sphere: Some((Vec3::new(80.0, 0.0, 0.0), 2.0)),
        };
        // One round the camera: it reaches every tile.
        let near = TileLight {
            sphere: Some((Vec3::new(0.0, 0.0, 10.0), 3.0)),
        };
        let t = build(&[sun, left, gone, near], camera(), viewport);
        assert_eq!((t.tiles_x, t.tiles_y), (10, 10));
        // The sun and the camera's light are everywhere.
        for (x, y) in [(0, 0), (9, 9), (5, 5)] {
            let l = lights_of(&t, x, y);
            assert!(l.contains(&0) && l.contains(&3), "tile {x},{y}: {l:?}");
            assert!(!l.contains(&2), "the light out of view is in no tile");
        }
        // The left light is in the middle row's left tiles and not the right ones.
        assert!(
            lights_of(&t, 2, 5).contains(&1),
            "{:?}",
            lights_of(&t, 2, 5)
        );
        assert!(!lights_of(&t, 9, 5).contains(&1));
        assert!(!lights_of(&t, 2, 0).contains(&1), "and not in the top row");
        // Every tile is listed in order, and the offsets are monotone.
        assert!(t.offsets.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(*t.offsets.last().unwrap() as usize, t.indices.len());
    }

    // M7-TILE-02
    #[test]
    fn a_partial_tile_edge_and_a_tiny_viewport_still_tile() {
        let t = build(
            &[TileLight { sphere: None }],
            camera(),
            [0.0, 0.0, 40.0, 5.0],
        );
        assert_eq!((t.tiles_x, t.tiles_y), (2, 1));
        assert_eq!(t.offsets, vec![0, 1, 2]);
        assert_eq!(t.indices, vec![0, 0]);
        let empty = build(&[], camera(), [0.0, 0.0, 64.0, 64.0]);
        assert_eq!(empty.indices.len(), 0);
        assert_eq!(empty.offsets.len(), 5);
    }
}

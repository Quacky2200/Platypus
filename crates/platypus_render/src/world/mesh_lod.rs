// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Picking a mesh's level of detail (its generated LODs, [`super::mesh::MeshLod`]) per view, as
//! Unity 6's Mesh LOD does without a `LODGroup`: the coarsest level whose error, projected on
//! screen, stays under the allowed error (about a pixel at 1080p, times the LOD bias).
//!
//! A level's error is kept relative to its mesh's local box, and an instance's world error is
//! that times its world box's diagonal: the CPU and the GPU cull (`gpu_cull.wgsl`, which has
//! only the boxes) work it out the same way, so both pick the same level.

use super::WorldCamera;
use platypus_core::glam::Vec3;

/// The error allowed on screen, as a part of its height: one pixel at 1080p.
pub const MESH_LOD_ERROR: f32 = 1.0 / 1080.0;

/// One level of a mesh in its index buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LodRange {
    pub first: u32,
    pub count: u32,
    /// Its error over the mesh's local box diagonal (0 for the full mesh).
    pub error: f32,
}

impl LodRange {
    pub fn indices(&self) -> std::ops::Range<u32> {
        self.first..self.first + self.count
    }
}

/// Whether generated LODs are used (`PLATYPUS_MESH_LODS=0` draws every mesh in full, to
/// compare).
pub fn mesh_lods_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PLATYPUS_MESH_LODS").map_or(true, |v| v != "0"))
}

/// A view's way of picking levels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodPick {
    pub eye: Vec3,
    pub orthographic: bool,
    /// Screen heights per world unit at 1 m (perspective) or anywhere (orthographic), over the
    /// error allowed; 0 draws every mesh in full.
    pub scale: f32,
}

impl LodPick {
    /// For `camera`, allowing `error` of the screen's height (`bias` above 1 keeps more detail).
    pub fn new(camera: &WorldCamera, error: f32, bias: f32) -> Self {
        // The projection's y scale: the view-projection's second row is it times the camera's
        // unit up axis.
        let y = camera.view_proj.row(1).truncate().length();
        let allowed = error / bias.max(1e-3);
        Self {
            eye: camera.position,
            orthographic: camera.orthographic,
            scale: if allowed > 0.0 && mesh_lods_enabled() {
                y * 0.5 / allowed
            } else {
                0.0
            },
        }
    }

    /// No levels: every mesh in full.
    pub const FULL: Self = Self {
        eye: Vec3::ZERO,
        orthographic: false,
        scale: 0.0,
    };

    /// The level to draw of a mesh with `levels` (the full mesh first) whose world box is
    /// `(lo, hi)`, for a renderer without a bias or forced level.
    pub fn level(&self, levels: &[LodRange], b: (Vec3, Vec3)) -> u8 {
        self.pick(levels, b, flag_bits(1.0, -1), false).0
    }

    /// The level to draw, for a renderer whose LOD bias and forced level are in `flags`
    /// ([`flag_bits`]), and with `fades`, the cross-fade into the next level when it is within
    /// [`FADE_BAND`] of its switch: (that level, how much of this one shows, 1 to 255). Kept in
    /// step with `gpu_cull.wgsl`'s `cull` (`M11-LOD-06`).
    pub fn pick(
        &self,
        levels: &[LodRange],
        (lo, hi): (Vec3, Vec3),
        flags: u32,
        fades: bool,
    ) -> (u8, Option<(u8, u32)>) {
        if levels.len() < 2 {
            return (0, None);
        }
        let forced = (flags >> 9) & 7;
        if forced > 0 {
            return ((forced as usize - 1).min(levels.len() - 1) as u8, None);
        }
        if self.scale <= 0.0 {
            return (0, None);
        }
        let bias = (((flags >> 12) & 255) as f32 - 128.0) / 16.0;
        let scale = self.scale * bias.exp2();
        let diag = (hi - lo).length();
        let size = if self.orthographic {
            diag * scale
        } else {
            let d = (self.eye.clamp(lo, hi) - self.eye).length();
            diag * scale / d.max(1e-6)
        };
        let mut level = 0;
        for (l, r) in levels.iter().enumerate().skip(1) {
            let x = r.error * size;
            if x > 1.0 {
                let fade = (fades && x < 1.0 + FADE_BAND).then(|| {
                    let f = ((x - 1.0) / FADE_BAND).clamp(0.0, 1.0);
                    (l as u8, ((f * 255.0).round() as u32).max(1))
                });
                return (level as u8, fade);
            }
            level = l;
        }
        (level as u8, None)
    }
}

/// How far past a level's switch (its error over the allowed one) the level before still fades
/// out, dithered against the next: `gpu_cull.wgsl`'s `FADE_BAND`.
pub const FADE_BAND: f32 = 0.25;

/// A renderer's LOD bias (above 1 keeps detail longer, `MeshRenderer.lodBias`) and forced level
/// (`forceLodLevel`, -1: none) as bits 9 to 19 of its cull flags: 3 bits of level plus one, then
/// the bias's log2 in sixteenths, offset by 128.
pub fn flag_bits(bias: f32, level: i8) -> u32 {
    let forced = if level >= 0 {
        u32::from(level.min(6) as u8) + 1
    } else {
        0
    };
    let q = ((bias.max(1e-3).log2() * 16.0).round() + 128.0).clamp(0.0, 255.0) as u32;
    (forced << 9) | (q << 12)
}

/// A `mesh_index` entry: the record `index` with a cross-fade (`fade`: how much shows, 1 to
/// 255, 0 for none; `coming`: the level coming in) in its top 9 bits (`world.wgsl` `index_at`).
pub fn faded_index(index: u32, fade: u32, coming: bool) -> u32 {
    if fade == 0 {
        return index;
    }
    index | ((fade.min(255) | (u32::from(coming) << 8)) << 23)
}

/// A mesh's levels in one index buffer: the full mesh first, then each simpler level kept
/// (fewer triangles and no smaller an error than the one before), with errors relative to
/// the local box's `diagonal`. Gives the indices and the ranges.
pub fn pack_levels(
    indices: &[u32],
    lods: &[super::mesh::MeshLod],
    diagonal: f32,
) -> (Vec<u32>, Vec<LodRange>) {
    let mut all = indices.to_vec();
    let mut ranges = vec![LodRange {
        first: 0,
        count: indices.len() as u32,
        error: 0.0,
    }];
    for lod in lods {
        let last = ranges[ranges.len() - 1];
        let error = if diagonal > 0.0 {
            lod.error / diagonal
        } else {
            0.0
        };
        if lod.indices.is_empty()
            || lod.indices.len() as u32 >= last.count
            || error < last.error
            || ranges.len() > u8::MAX as usize
        {
            continue;
        }
        ranges.push(LodRange {
            first: all.len() as u32,
            count: lod.indices.len() as u32,
            error,
        });
        all.extend_from_slice(&lod.indices);
    }
    (all, ranges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::mesh::MeshLod;

    fn levels() -> Vec<LodRange> {
        pack_levels(
            &[0; 300],
            &[
                MeshLod {
                    indices: vec![0; 150],
                    error: 0.01,
                },
                MeshLod {
                    indices: vec![0; 60],
                    error: 0.04,
                },
            ],
            1.0,
        )
        .1
    }

    // M11-LOD-06
    #[test]
    fn a_renderers_bias_and_forced_level_and_the_cross_fade_band() {
        let pick = LodPick {
            eye: Vec3::ZERO,
            orthographic: false,
            scale: 100.0 / 3f32.sqrt(),
        };
        let at = |d: f32| (Vec3::new(-0.5, -0.5, d - 1.0), Vec3::new(0.5, 0.5, d));
        let levels = levels();
        let plain = flag_bits(1.0, -1);
        // Level 1's switch is where its error on screen is the allowed one: 1 m from the box.
        assert_eq!(pick.pick(&levels, at(2.5), plain, false), (1, None));
        // A bias of 4 keeps the full mesh four times as far; a forced level is drawn anywhere.
        assert_eq!(pick.pick(&levels, at(2.5), flag_bits(4.0, -1), false).0, 0);
        assert_eq!(
            pick.pick(&levels, at(1.5), flag_bits(1.0, 2), false),
            (2, None)
        );
        assert_eq!(
            pick.pick(&levels, at(50.0), flag_bits(1.0, 0), false),
            (0, None)
        );
        // Just short of level 1's switch, the full mesh fades into it; far short, it doesn't.
        let x_at = |d: f32| {
            let (lo, hi) = at(d);
            let diag = (hi - lo).length();
            let dist = lo.max(Vec3::ZERO).min(hi).length().max(d - 1.0);
            levels[1].error * diag * pick.scale / dist
        };
        let d = (1..400)
            .map(|k| 1.0 + k as f32 * 0.005)
            .find(|&d| x_at(d) < 1.0 + FADE_BAND * 0.5)
            .unwrap();
        let (level, fade) = pick.pick(&levels, at(d), plain, true);
        assert_eq!(level, 0);
        let (next, f) = fade.expect("in the band");
        assert_eq!(next, 1);
        assert!((1..255).contains(&f), "{f}");
        assert_eq!(pick.pick(&levels, at(1.01), plain, true).1, None);
        assert_eq!(pick.pick(&levels, at(d), plain, false).1, None, "fades off");
        // Index entries carry the fade in their top bits.
        assert_eq!(faded_index(7, 0, true), 7);
        assert_eq!(faded_index(7, 128, true) & 0x7f_ffff, 7);
        assert_eq!(faded_index(7, 128, true) >> 23, 128 | 256);
    }

    // M11-LOD-02
    #[test]
    fn farther_meshes_draw_coarser_levels() {
        let pick = LodPick {
            eye: Vec3::ZERO,
            orthographic: false,
            // A 1 m box's error of 0.01 is allowed from 1 m away.
            scale: 100.0 / 3f32.sqrt(),
        };
        let at = |d: f32| (Vec3::new(-0.5, -0.5, d - 1.0), Vec3::new(0.5, 0.5, d));
        let levels = levels();
        assert_eq!(pick.level(&levels, at(1.5)), 0);
        assert_eq!(pick.level(&levels, at(2.5)), 1);
        assert_eq!(pick.level(&levels, at(10.0)), 2);
        // Inside the box: always the full mesh.
        assert_eq!(pick.level(&levels, at(0.5)), 0);
        assert_eq!(LodPick::FULL.level(&levels, at(100.0)), 0);
    }

    // M11-LOD-02
    #[test]
    fn levels_that_save_nothing_or_go_back_are_dropped() {
        let (indices, ranges) = pack_levels(
            &[0; 30],
            &[
                MeshLod {
                    indices: vec![0; 30],
                    error: 0.1,
                },
                MeshLod {
                    indices: vec![0; 12],
                    error: 0.2,
                },
                MeshLod {
                    indices: vec![0; 6],
                    error: 0.1,
                },
            ],
            2.0,
        );
        assert_eq!(indices.len(), 42);
        assert_eq!(
            ranges,
            [
                LodRange {
                    first: 0,
                    count: 30,
                    error: 0.0
                },
                LodRange {
                    first: 30,
                    count: 12,
                    error: 0.1
                },
            ]
        );
    }
}

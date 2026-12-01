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
    /// `(lo, hi)`. Kept in step with `gpu_cull.wgsl`'s `cull`.
    pub fn level(&self, levels: &[LodRange], (lo, hi): (Vec3, Vec3)) -> u8 {
        if levels.len() < 2 || self.scale <= 0.0 {
            return 0;
        }
        let diag = (hi - lo).length();
        let size = if self.orthographic {
            diag * self.scale
        } else {
            let d = (self.eye.clamp(lo, hi) - self.eye).length();
            diag * self.scale / d.max(1e-6)
        };
        let mut level = 0;
        for (l, r) in levels.iter().enumerate().skip(1) {
            if r.error * size > 1.0 {
                break;
            }
            level = l;
        }
        level as u8
    }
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

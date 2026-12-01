// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Imported meshes made ready for drawing (`M11-LOD-*`): simpler levels of detail generated with
//! meshoptimizer's simplifier (the renderer picks one per view, `platypus_render`'s `mesh_lod`),
//! triangles reordered for the vertex cache and overdraw, and vertices for fetching.
//!
//! Models get this when they load (on the loading workers) and when they are cooked (then it is
//! written with the cooked model). A model's `.meta` importer can turn it off:
//! `"generateLods": false`, `"lodLevels": n` (at most 6), `"optimizeMesh": false`.

use std::path::Path;

use meshopt::SimplifyOptions;
use platypus_render::{MeshData, MeshLod};
use serde_json::Value;

/// Meshes with fewer triangles get no levels (an extra draw saves little).
const MIN_TRIANGLES: usize = 256;
/// Each level aims for this part of the one before's triangles.
const LEVEL_RATIO: f32 = 0.5;
/// Levels stop when they save less than this part of the one before's triangles.
const MIN_SAVING: f32 = 0.2;
/// The most a level may stray, relative to the mesh's size.
const MAX_ERROR: f32 = 0.1;

/// How a model's meshes are imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshImport {
    /// Reorder triangles and vertices for the GPU.
    pub optimize: bool,
    /// How many simpler levels to make at most (0: none).
    pub lods: usize,
}

impl Default for MeshImport {
    fn default() -> Self {
        Self {
            optimize: true,
            lods: 3,
        }
    }
}

impl MeshImport {
    /// From a `.meta` importer (`{}` or nothing: the defaults).
    pub fn from_importer(importer: &Value) -> Self {
        let d = Self::default();
        let lods = if importer.get("generateLods").and_then(Value::as_bool) == Some(false) {
            0
        } else {
            importer
                .get("lodLevels")
                .and_then(Value::as_u64)
                .map_or(d.lods, |n| n.min(6) as usize)
        };
        Self {
            optimize: importer
                .get("optimizeMesh")
                .and_then(Value::as_bool)
                .unwrap_or(d.optimize),
            lods,
        }
    }

    /// From the model's `.meta` file, when it has one.
    pub fn for_model(root: &Path, src: &str) -> Self {
        platypus_core::read_asset(root, &format!("{src}.meta"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map_or_else(Self::default, |meta| {
                Self::from_importer(meta.get("importer").unwrap_or(&Value::Null))
            })
    }
}

/// Makes `mesh`'s levels and reorders it, as `import` says. Leaves a mesh with levels already
/// (a cooked one) as it is.
pub fn process(mesh: &mut MeshData, import: MeshImport) {
    if !mesh.lods.is_empty() || mesh.indices.is_empty() || !mesh.is_valid() {
        return;
    }
    let vertices = mesh.positions.len();
    if import.optimize {
        meshopt::optimize_vertex_cache_in_place(&mut mesh.indices, vertices);
        meshopt::optimize_overdraw_in_place_decoder(&mut mesh.indices, &mesh.positions, 1.05);
    }
    mesh.lods = levels(mesh, import.lods);
    if import.optimize {
        for lod in &mut mesh.lods {
            meshopt::optimize_vertex_cache_in_place(&mut lod.indices, vertices);
        }
        reorder_vertices(mesh);
    }
}

/// Up to `count` simpler levels of `mesh`, each from the full mesh, with its error in the mesh's
/// units. Borders stay where they are, so the meshes of one model don't open gaps between them.
fn levels(mesh: &MeshData, count: usize) -> Vec<MeshLod> {
    let triangles = mesh.indices.len() / 3;
    if count == 0 || triangles < MIN_TRIANGLES {
        return Vec::new();
    }
    let scale = meshopt::simplify_scale_decoder(&mesh.positions);
    let mut out: Vec<MeshLod> = Vec::new();
    let mut last = mesh.indices.len();
    let mut target = mesh.indices.len() as f32;
    for _ in 0..count {
        target *= LEVEL_RATIO;
        let mut error = 0.0f32;
        let indices = meshopt::simplify_decoder(
            &mesh.indices,
            &mesh.positions,
            (target as usize / 3 * 3).max(3),
            MAX_ERROR,
            SimplifyOptions::LockBorder,
            Some(&mut error),
        );
        if indices.len() < 3 || indices.len() as f32 > last as f32 * (1.0 - MIN_SAVING) {
            break;
        }
        last = indices.len();
        let error = (error * scale).max(out.last().map_or(0.0, |l| l.error));
        out.push(MeshLod { indices, error });
    }
    out
}

/// Vertices in the order the triangles (every level's) first use them, so the GPU fetches them
/// in order; vertices no triangle uses are dropped.
fn reorder_vertices(mesh: &mut MeshData) {
    const UNUSED: u32 = u32::MAX;
    let mut remap = vec![UNUSED; mesh.positions.len()];
    let mut next = 0u32;
    let all = mesh
        .indices
        .iter_mut()
        .chain(mesh.lods.iter_mut().flat_map(|l| l.indices.iter_mut()));
    for i in all {
        let slot = &mut remap[*i as usize];
        if *slot == UNUSED {
            *slot = next;
            next += 1;
        }
        *i = *slot;
    }
    fn apply<T: Copy + Default>(v: &mut Vec<T>, remap: &[u32], len: u32) {
        if v.len() != remap.len() {
            return;
        }
        let mut out = vec![T::default(); len as usize];
        for (old, &new) in remap.iter().enumerate() {
            if new != UNUSED {
                out[new as usize] = v[old];
            }
        }
        *v = out;
    }
    apply(&mut mesh.positions, &remap, next);
    apply(&mut mesh.normals, &remap, next);
    apply(&mut mesh.uvs, &remap, next);
    apply(&mut mesh.tangents, &remap, next);
    apply(&mut mesh.joints, &remap, next);
    apply(&mut mesh.weights, &remap, next);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit sphere of `rings` x `segments` quads (shared vertices, a seam at u = 1).
    fn sphere(rings: u32, segments: u32) -> MeshData {
        let mut m = MeshData::default();
        for r in 0..=rings {
            let v = r as f32 / rings as f32;
            let (sin, cos) = (v * std::f32::consts::PI).sin_cos();
            for s in 0..=segments {
                let u = s as f32 / segments as f32;
                let (y, x) = (u * std::f32::consts::TAU).sin_cos();
                let p = [x * sin, cos, y * sin];
                m.positions.push(p);
                m.normals.push(p);
                m.uvs.push([u, v]);
                m.tangents.push([1.0, 0.0, 0.0, 1.0]);
            }
        }
        let row = segments + 1;
        for r in 0..rings {
            for s in 0..segments {
                let a = r * row + s;
                let (b, c, d) = (a + 1, a + row, a + row + 1);
                m.indices.extend([a, c, b, b, c, d]);
            }
        }
        m
    }

    // M11-LOD-01
    #[test]
    fn a_dense_mesh_gets_coarser_levels_with_growing_errors() {
        let mut m = sphere(32, 64);
        let full = m.indices.len();
        process(&mut m, MeshImport::default());
        assert!(m.is_valid());
        assert_eq!(m.indices.len(), full, "the full mesh keeps every triangle");
        assert_eq!(m.lods.len(), 3);
        let mut last = (full, 0.0f32);
        for l in &m.lods {
            assert!(
                l.indices.len() < last.0 * 4 / 5,
                "{} after {}",
                l.indices.len(),
                last.0
            );
            assert!(l.error >= last.1 && l.error > 0.0 && l.error < 0.2);
            last = (l.indices.len(), l.error);
        }
    }

    // M11-LOD-01
    #[test]
    fn small_meshes_and_switched_off_imports_get_no_levels() {
        let mut small = sphere(8, 8);
        process(&mut small, MeshImport::default());
        assert!(small.lods.is_empty());
        let mut off = sphere(32, 64);
        let import = MeshImport::from_importer(&serde_json::json!({ "generateLods": false }));
        assert_eq!(import.lods, 0);
        process(&mut off, import);
        assert!(off.lods.is_empty());
        assert_eq!(
            MeshImport::from_importer(
                &serde_json::json!({ "lodLevels": 9, "optimizeMesh": false })
            ),
            MeshImport {
                optimize: false,
                lods: 6
            }
        );
    }

    // M11-LOD-04
    #[test]
    fn reordering_keeps_every_triangle_and_drops_unused_vertices() {
        let mut m = sphere(16, 24);
        // A vertex no triangle uses.
        m.positions.push([9.0, 9.0, 9.0]);
        m.normals.push([0.0, 1.0, 0.0]);
        m.uvs.push([0.0, 0.0]);
        m.tangents.push([1.0, 0.0, 0.0, 1.0]);
        let triangle = |m: &MeshData, t: &[u32]| {
            t.iter()
                .map(|&i| m.positions[i as usize])
                .collect::<Vec<_>>()
        };
        let mut before: Vec<Vec<[f32; 3]>> = m.indices.chunks(3).map(|t| triangle(&m, t)).collect();
        let vertices = m.positions.len();
        process(&mut m, MeshImport::default());
        assert!(m.is_valid());
        assert_eq!(m.positions.len(), vertices - 1);
        let mut after: Vec<Vec<[f32; 3]>> = m.indices.chunks(3).map(|t| triangle(&m, t)).collect();
        // The same triangles (each may start at another corner), in another order.
        let canon = |t: &mut Vec<[f32; 3]>| {
            let k = (0..3)
                .min_by(|&a, &b| t[a].partial_cmp(&t[b]).unwrap())
                .unwrap();
            t.rotate_left(k);
        };
        before.iter_mut().for_each(canon);
        after.iter_mut().for_each(canon);
        let key = |a: &Vec<[f32; 3]>, b: &Vec<[f32; 3]>| a.partial_cmp(b).unwrap();
        before.sort_by(key);
        after.sort_by(key);
        assert_eq!(before, after);
        // Vertices come in the order the full mesh first uses them.
        let mut seen = 0;
        for &i in &m.indices {
            assert!(i <= seen);
            seen = seen.max(i + 1);
        }
    }
}

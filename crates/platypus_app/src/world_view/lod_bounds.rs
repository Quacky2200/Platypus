// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A LOD group's size and reference point from its renderers' bounds (`autoSize`), as Unity's
//! `RecalculateBounds`: the box round every level's meshes in the world, its largest side
//! as the size and its centre as the point distance is measured to.

use platypus_core::glam::{Mat4, Vec3};
use platypus_render::{PRIMITIVE_BASE, PRIMITIVES, primitive};
use platypus_scene::ScriptScene;

use super::{LodGroup, WorldViews};

/// A mesh's local box, with the vertex count it was made from (a changed mesh is measured
/// again).
pub(super) type MeshBox = (usize, Vec3, Vec3);

impl WorldViews {
    /// A mesh's box in its own space.
    pub(super) fn mesh_box(&self, mesh: u32) -> Option<(Vec3, Vec3)> {
        let data = (mesh < PRIMITIVE_BASE)
            .then(|| self.mesh_data.get(&mesh))
            .flatten();
        let count = data.map_or(0, |d| d.positions.len());
        if let Some(&(n, lo, hi)) = self.mesh_boxes.borrow().get(&mesh)
            && n == count
        {
            return Some((lo, hi));
        }
        let owned;
        let positions = match data {
            Some(d) => &d.positions,
            None => {
                owned = primitive(PRIMITIVES.get(mesh.checked_sub(PRIMITIVE_BASE)? as usize)?)?;
                &owned.positions
            }
        };
        let (lo, hi) = positions.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(lo, hi), p| (lo.min(Vec3::from(*p)), hi.max(Vec3::from(*p))),
        );
        if lo.x > hi.x {
            return None;
        }
        self.mesh_boxes.borrow_mut().insert(mesh, (count, lo, hi));
        Some((lo, hi))
    }

    /// The centre and largest side of the world-space box round every renderer of `group`.
    pub(super) fn group_box(&self, scene: &ScriptScene, group: &LodGroup) -> Option<(Vec3, f32)> {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for id in group.renderers.iter().flatten() {
            let Some(r) = self.renderers.get(id) else {
                continue;
            };
            let Some((mlo, mhi)) = self.mesh_box(r.mesh) else {
                continue;
            };
            let Some(model) = scene
                .object(r.object)
                .map(|o| Mat4::from(scene.scene.world_matrix(o)))
            else {
                continue;
            };
            for corner in 0..8 {
                let pick = |bit: u32, a: f32, b: f32| if corner & bit == 0 { a } else { b };
                let p = model.transform_point3(Vec3::new(
                    pick(1, mlo.x, mhi.x),
                    pick(2, mlo.y, mhi.y),
                    pick(4, mlo.z, mhi.z),
                ));
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        (lo.x <= hi.x).then(|| ((lo + hi) * 0.5, (hi - lo).max_element().max(1e-4)))
    }
}

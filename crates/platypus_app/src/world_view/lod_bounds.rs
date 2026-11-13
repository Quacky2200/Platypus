// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A LOD group's size and reference point from its renderers' bounds (`autoSize`), as Unity's
//! `RecalculateBounds`: the box round every level's meshes in the world, its largest side
//! as the size and its centre as the point distance is measured to.

use platypus_core::glam::{Affine3A, Mat4, Vec3};
use platypus_render::world::cull::transform_aabb;
use platypus_render::{PRIMITIVE_BASE, PRIMITIVES, primitive};
use platypus_scene::ScriptScene;

use super::{LodGroup, WorldViews};

/// A mesh's local box, with the vertex count it was made from (a changed mesh is measured
/// again).
pub(super) type MeshBox = (usize, Vec3, Vec3);

/// What a group's last measurement was made from, and what it gave: while no renderer's mesh or
/// world matrix has changed the box is the same (statues stand still).
#[derive(Default)]
pub(super) struct GroupBox {
    inputs: Vec<(u32, Affine3A)>,
    result: Option<(Vec3, f32)>,
}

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

    /// The centre and largest side of the world-space box round every renderer of `group`
    /// (`id` is its key, for the cache).
    pub(super) fn group_box(
        &self,
        scene: &ScriptScene,
        id: u32,
        group: &LodGroup,
    ) -> Option<(Vec3, f32)> {
        let mut cache = self.group_boxes.borrow_mut();
        let entry = cache.entry(id).or_default();
        // A renderer's mesh and world matrix now (a missing renderer gives one that never
        // matches).
        let current = |rid: &u32| {
            self.renderers
                .get(rid)
                .and_then(|r| {
                    let object = scene.object(r.object)?;
                    Some((r.mesh, scene.scene.world_matrix(object)))
                })
                .unwrap_or((u32::MAX, Affine3A::NAN))
        };
        // Against what the box was measured from: nothing allocated while nothing has moved.
        let count = group.renderers.iter().map(Vec::len).sum::<usize>();
        let same = entry.result.is_some()
            && entry.inputs.len() == count
            && group
                .renderers
                .iter()
                .flatten()
                .zip(&entry.inputs)
                .all(|(rid, was)| current(rid) == *was);
        if same {
            return entry.result;
        }
        let now: Vec<(u32, Affine3A)> = group.renderers.iter().flatten().map(current).collect();
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &(mesh, model) in &now {
            let Some((mlo, mhi)) = self.mesh_box(mesh) else {
                continue;
            };
            let (a, b) = transform_aabb(mlo, mhi, Mat4::from(model));
            lo = lo.min(a);
            hi = hi.max(b);
        }
        entry.result = (lo.x <= hi.x).then(|| ((lo + hi) * 0.5, (hi - lo).max_element().max(1e-4)));
        entry.inputs = now;
        entry.result
    }
}

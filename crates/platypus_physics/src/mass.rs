// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A body's centre of mass and concave colliders on moving bodies (`M11-PHY-01..02`).
//!
//! A triangle mesh can't give a falling body its weight or collide well with other meshes, so a
//! mesh collider on a dynamic body is a convex decomposition instead (V-HACD: a few convex pieces
//! that follow the mesh's hollows), made once per mesh and shared. A body turned dynamic later has
//! its mesh colliders decomposed then.
//!
//! The centre of mass a script sets (a low one keeps a tall vehicle on its wheels) moves every
//! collider's own centre by the same amount, so their sum lands there; their masses and how they
//! turn stay theirs. Each collider's unshifted mass is kept so the shift can be redone when masses
//! or colliders change, and undone.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use rapier3d::prelude::*;

use crate::{Physics, ScriptId};

#[derive(Default)]
pub(crate) struct MassState {
    /// Bodies whose centre of mass the script set, in body space.
    com: HashMap<RigidBodyHandle, Vector>,
    /// A shifted collider's mass before the shift, and after it (to tell whether something else
    /// has set its mass since).
    shifted: HashMap<ColliderHandle, (MassProperties, MassProperties)>,
    /// Convex decompositions by the mesh they came from.
    decompositions: HashMap<u64, SharedShape>,
}

fn mesh_key(points: &[Vector], indices: &[[u32; 3]]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in points {
        p.to_array().map(f32::to_bits).hash(&mut h);
    }
    indices.hash(&mut h);
    h.finish()
}

impl Physics {
    /// A mesh's convex decomposition, made once per mesh.
    pub(crate) fn decomposed(&mut self, points: &[Vector], indices: &[[u32; 3]]) -> SharedShape {
        let key = mesh_key(points, indices);
        self.mass
            .decompositions
            .entry(key)
            .or_insert_with(|| SharedShape::convex_decomposition(points, indices))
            .clone()
    }

    /// Whether body `body` (rapier's) moves under forces.
    pub(crate) fn is_dynamic(&self, body: Option<RigidBodyHandle>) -> bool {
        body.and_then(|h| self.world.bodies.get(h))
            .is_some_and(RigidBody::is_dynamic)
    }

    /// Replaces the triangle-mesh colliders of a body that has just become dynamic with their
    /// convex decompositions.
    pub(crate) fn decompose_meshes(&mut self, id: ScriptId) {
        let Some(&handle) = self.bodies.get(&id) else {
            return;
        };
        let colliders: Vec<ColliderHandle> = self.world.bodies[handle].colliders().to_vec();
        for c in colliders {
            let mesh = self.world.colliders.get(c).and_then(|col| {
                let m = col.shape().as_trimesh()?;
                Some((m.vertices().to_vec(), m.indices().to_vec()))
            });
            if let Some((points, indices)) = mesh {
                let shape = self.decomposed(&points, &indices);
                if let Some(col) = self.world.colliders.get_mut(c) {
                    col.set_shape(shape);
                }
            }
        }
        self.dirty = true;
        self.refresh_center_of_mass(handle);
    }

    /// Sets (`Some`, body space) or clears (`None`: from the colliders again) body `id`'s centre
    /// of mass.
    pub fn set_center_of_mass(&mut self, id: ScriptId, com: Option<Vector>) -> Result<(), String> {
        let handle = *self
            .bodies
            .get(&id)
            .ok_or_else(|| format!("no body {id}"))?;
        match com {
            Some(c) => {
                self.mass.com.insert(handle, c);
            }
            None => {
                self.mass.com.remove(&handle);
            }
        }
        self.refresh_center_of_mass(handle);
        Ok(())
    }

    /// Body `id`'s centre of mass in its own space.
    pub fn center_of_mass(&self, id: ScriptId) -> Option<Vector> {
        let handle = self.bodies.get(&id)?;
        Some(self.world.bodies.get(*handle)?.local_center_of_mass())
    }

    /// Puts body `handle`'s centre of mass where the script set it (or back where its colliders
    /// put it), after its colliders or masses changed.
    pub(crate) fn refresh_center_of_mass(&mut self, handle: RigidBodyHandle) {
        let Some(body) = self.world.bodies.get(handle) else {
            return;
        };
        let colliders: Vec<ColliderHandle> = body.colliders().to_vec();
        let target = self.mass.com.get(&handle).copied();
        // Each collider's own mass, unshifted, and where it sits on the body. Colliders never
        // shifted keep their mass as rapier works it out (from their shape) unless one is wanted.
        let mut parts = Vec::new();
        for &c in &colliders {
            let Some(col) = self.world.colliders.get_mut(c) else {
                continue;
            };
            let now = col.mass_properties();
            let base = match self.mass.shifted.remove(&c) {
                Some((base, shifted)) if shifted == now => {
                    col.set_mass_properties(base);
                    base
                }
                _ => now,
            };
            let pose = col.position_wrt_parent().copied().unwrap_or(Pose::IDENTITY);
            parts.push((c, base, pose));
        }
        if let Some(target) = target {
            let total: f32 = parts.iter().map(|p| p.1.mass()).sum();
            if total > 0.0 {
                let current = parts.iter().fold(Vector::ZERO, |acc, (_, mp, pose)| {
                    acc + pose.transform_point(mp.local_com) * mp.mass()
                }) / total;
                let delta = target - current;
                for (c, base, pose) in &parts {
                    let shifted = MassProperties {
                        local_com: base.local_com + pose.rotation.inverse() * delta,
                        ..*base
                    };
                    if let Some(col) = self.world.colliders.get_mut(*c) {
                        col.set_mass_properties(shifted);
                    }
                    self.mass.shifted.insert(*c, (*base, shifted));
                }
            } else if let Some(body) = self.world.bodies.get_mut(handle) {
                // No colliders: the extra mass carries the centre.
                let mp = body.mass_properties().local_mprops;
                body.set_additional_mass_properties(
                    MassProperties {
                        local_com: target,
                        ..mp
                    },
                    true,
                );
            }
        }
        if let Some(body) = self.world.bodies.get_mut(handle) {
            body.recompute_mass_properties_from_colliders(&self.world.colliders);
            body.wake_up(true);
        }
    }

    /// After body `id`'s colliders or masses changed: keeps a centre of mass the script set.
    pub(crate) fn keep_center_of_mass(&mut self, body: Option<RigidBodyHandle>) {
        if let Some(h) = body
            && self.mass.com.contains_key(&h)
        {
            self.refresh_center_of_mass(h);
        }
    }
}
